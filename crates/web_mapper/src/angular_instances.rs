//! What a test does with the instances of a class that it has in place of a real one. The language service was not asked
//! about that class, and what a fixture finds by a selector has the type `any`, so this reads the syntax only.

use rustc_hash::{FxHashMap, FxHashSet};
use tsrs_ast::{self as ast, Kind as SyntaxKind, Node as SyntaxNode, NodeFlags, SourceFile};
use tsrs_core::P;
use tsrs_scanner::get_token_pos_of_node;

/// Whose member an expression has.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Owner {
    Own,
    Other,
    Unknown,
}

/// The one that all are. Unknown without any.
fn all_of(owners: impl IntoIterator<Item = Owner>) -> Owner {
    let mut owners = owners.into_iter();
    let first = owners.next().unwrap_or(Owner::Unknown);
    if owners.all(|own| own == first) { first } else { Owner::Unknown }
}

fn start(file: P<SourceFile>, node: P<SyntaxNode>) -> usize {
    get_token_pos_of_node(node, file, false) as usize
}

fn is_identifier(node: P<SyntaxNode>) -> bool {
    node.kind() == SyntaxKind::Identifier
}

/// The function or method that is called.
pub fn callee(call: P<SyntaxNode>) -> Option<&'static str> {
    let callee = call.expression()?;
    match callee.kind() {
        SyntaxKind::Identifier => Some(callee.text()),
        SyntaxKind::PropertyAccessExpression => callee.name().map(|name| name.text()),
        _ => None,
    }
}

/// Where a declaration can be used.
fn scope_of(declaration: P<SyntaxNode>) -> Option<P<SyntaxNode>> {
    let mut scope = ast::get_enclosing_block_scope_container(declaration)?;
    let is_var =
        matches!(declaration.kind(), SyntaxKind::VariableDeclaration | SyntaxKind::BindingElement)
            && !ast::get_combined_node_flags(declaration).intersects(NodeFlags::BlockScoped)
            && ast::get_root_declaration(declaration).kind() == SyntaxKind::VariableDeclaration;
    while is_var && !ast::is_function_like(scope) && !ast::is_source_file(scope) {
        scope = ast::get_enclosing_block_scope_container(scope)?;
    }
    Some(scope)
}

/// The list whose elements a function gets as its first parameter.
fn list_of(parameter: P<SyntaxNode>) -> Option<P<SyntaxNode>> {
    let function = parameter.parent()?;
    let call = function.parent().filter(|own| own.kind() == SyntaxKind::CallExpression)?;
    let is_first = function.parameters().first() == Some(&parameter)
        && call.arguments().first() == Some(&function);
    let is_each = matches!(
        callee(call),
        Some("every" | "filter" | "find" | "findIndex" | "flatMap" | "forEach" | "map" | "some")
    );
    let callee = call.expression().filter(|_| is_first && is_each)?;
    (callee.kind() == SyntaxKind::PropertyAccessExpression).then(|| callee.expression())?
}

/// The list in `it.each([...])('...', parameter => ...)`.
fn table_of(parameter: P<SyntaxNode>) -> Option<P<SyntaxNode>> {
    let call = parameter.parent()?.parent();
    let call = call.filter(|own| own.kind() == SyntaxKind::CallExpression)?;
    let each = call.expression().filter(|own| own.kind() == SyntaxKind::CallExpression)?;
    (callee(each) == Some("each")).then(|| each.arguments().first().copied())?
}

/// A place where it is not known whether it has the member.
#[derive(Default)]
struct Unknown {
    at: Option<usize>,
    /// Whether one of them has it, but in a form that a new name alone does not fit.
    is_certain: bool,
}

struct Script<'a> {
    file: P<SourceFile>,
    /// The class and those that extend it.
    classes: Vec<&'a str>,
    /// Whether the element that a selector finds is one of the class. None if the selector does not say it.
    is_found: &'a dyn Fn(&str) -> Option<bool>,
    /// The classes of the script that extend one of them and have no decorator.
    extended: Vec<P<SyntaxNode>>,
    /// What declares a name, in any scope.
    declarations: FxHashMap<&'static str, Vec<P<SyntaxNode>>>,
    /// The values of properties in objects.
    properties: FxHashMap<&'static str, Vec<P<SyntaxNode>>>,
    /// The assignments to a variable.
    assigned: FxHashMap<&'static str, Vec<P<SyntaxNode>>>,
}

impl Script<'_> {
    fn read(&mut self, node: P<SyntaxNode>) {
        match node.kind() {
            SyntaxKind::VariableDeclaration
            | SyntaxKind::Parameter
            | SyntaxKind::BindingElement
            | SyntaxKind::FunctionDeclaration
            | SyntaxKind::ClassDeclaration
            | SyntaxKind::EnumDeclaration
            | SyntaxKind::TypeAliasDeclaration
            | SyntaxKind::ImportClause
            | SyntaxKind::ImportSpecifier
            | SyntaxKind::NamespaceImport
            | SyntaxKind::PropertyDeclaration => {
                // Also a class without a decorator.
                let base = ast::get_class_extends_heritage_element(node)
                    .filter(|_| node.kind() == SyntaxKind::ClassDeclaration)
                    .and_then(|own| own.expression())
                    .filter(|&own| is_identifier(own) && self.is_class(own.text()));
                if base.is_some()
                    && let Some(name) = node.name().filter(|name| !self.is_class(name.text()))
                {
                    self.classes.push(name.text());
                    self.extended.push(node);
                }
                if let Some(name) = node.name().filter(|&name| is_identifier(name)) {
                    self.declarations.entry(name.text()).or_default().push(node);
                }
            }
            SyntaxKind::PropertyAssignment | SyntaxKind::ShorthandPropertyAssignment => {
                let value = match node.kind() {
                    SyntaxKind::PropertyAssignment => node.initializer(),
                    _ => node.name(),
                };
                if let (Some(name), Some(value)) = (node.name(), value)
                    && is_identifier(name)
                {
                    self.properties.entry(name.text()).or_default().push(value);
                }
            }
            SyntaxKind::BinaryExpression if ast::is_assignment_expression(node, true) => {
                let variable = node.as_binary_expression().left();
                if is_identifier(variable) {
                    self.assigned.entry(variable.text()).or_default().push(node);
                }
            }
            _ => {}
        }
        node.for_each_child(&mut |child| {
            self.read(child);
            false
        });
    }

    fn is_class(&self, name: &str) -> bool {
        self.classes.contains(&name)
    }

    /// Whether the script declares several classes of the name, each in its own scope, or of one that it extends.
    fn is_shadowed(&self, name: &str) -> bool {
        let base = |class: &P<SyntaxNode>| {
            ast::get_class_extends_heritage_element(*class)?.expression().map(|own| own.text())
        };
        let is_named = |class: &&P<SyntaxNode>| class.name().is_some_and(|own| own.text() == name);
        self.declarations.get(name).is_some_and(|all| all.len() > 1)
            || self
                .extended
                .iter()
                .find(is_named)
                .and_then(base)
                .is_some_and(|base| base != name && self.is_shadowed(base))
    }

    fn class(&self, node: P<SyntaxNode>) -> Owner {
        // `MockComponent(Real)` is another one.
        if !self.mentions(node) || node.kind() == SyntaxKind::CallExpression {
            return Owner::Other;
        }
        if is_identifier(node) && !self.is_shadowed(node.text()) {
            Owner::Own
        } else {
            Owner::Unknown
        }
    }

    /// Whether the code of a node has the name of the class.
    fn mentions(&self, node: P<SyntaxNode>) -> bool {
        let mut found = is_identifier(node) && self.is_class(node.text());
        node.for_each_child(&mut |child| {
            found = found || self.mentions(child);
            found
        });
        found
    }

    fn of_type(&self, node: P<SyntaxNode>) -> Owner {
        match node.kind() {
            SyntaxKind::AnyKeyword | SyntaxKind::UnknownKeyword => Owner::Unknown,
            SyntaxKind::UnionType => {
                let is_nothing = |own: P<SyntaxNode>| {
                    matches!(own.kind(), SyntaxKind::UndefinedKeyword | SyntaxKind::LiteralType)
                };
                let types = node.as_union_type_node().types().nodes().iter().copied();
                all_of(types.filter(|&own| !is_nothing(own)).map(|own| self.of_type(own)))
            }
            SyntaxKind::TypeReference => {
                let name = node.as_type_reference_node().type_name;
                let is_alias = |own: &P<SyntaxNode>| own.kind() == SyntaxKind::TypeAliasDeclaration;
                if is_identifier(name) && self.is_class(name.text()) {
                    self.class(name)
                } else if self.mentions(node)
                    || is_identifier(name)
                        && self
                            .declarations
                            .get(name.text())
                            .is_some_and(|own| own.iter().any(is_alias))
                {
                    Owner::Unknown
                } else {
                    Owner::Other
                }
            }
            _ if self.mentions(node) => Owner::Unknown,
            _ => Owner::Other,
        }
    }

    /// What an identifier means: the declarations in the innermost scope around it. None if that is not known.
    fn declared(&self, node: P<SyntaxNode>) -> Option<Vec<P<SyntaxNode>>> {
        // A property is `this.name`.
        let is_variable = |own: &&P<SyntaxNode>| own.kind() != SyntaxKind::PropertyDeclaration;
        let all = self.declarations.get(node.text()).into_iter().flatten().filter(is_variable);
        let mut found: Vec<(_, P<SyntaxNode>)> = Vec::new();
        let mut is_any = false;
        for &own in all {
            is_any = true;
            let Some(scope) = scope_of(own) else {
                continue;
            };
            if scope.pos() <= node.pos() && node.end() <= scope.end() {
                found.push((scope.pos(), own));
            }
        }
        let innermost = found.iter().map(|&(at, _)| at).max();
        found.retain(|&(at, _)| Some(at) == innermost);
        (!is_any || !found.is_empty()).then(|| found.into_iter().map(|(_, own)| own).collect())
    }

    /// What a call of a function of the script returns.
    fn returned(&self, declaration: P<SyntaxNode>, seen: &mut FxHashSet<&'static str>) -> Owner {
        let function = match declaration.kind() {
            SyntaxKind::VariableDeclaration => declaration.initializer(),
            SyntaxKind::FunctionDeclaration => Some(declaration),
            _ => None,
        };
        let Some(function) = function.filter(|&own| ast::is_function_like_declaration(own)) else {
            return Owner::Unknown;
        };
        if let Some(own) = function.type_node() {
            return self.of_type(own);
        }
        let Some(body) = function.body() else {
            return Owner::Unknown;
        };
        if body.kind() != SyntaxKind::Block {
            return self.of(body, seen);
        }
        let mut owners = Vec::new();
        ast::for_each_return_statement(body, |own| {
            owners.push(own.expression().map_or(Owner::Unknown, |own| self.of(own, seen)));
            false
        });
        all_of(owners)
    }

    /// A parameter that gets the elements of a list, if they are known to be something else.
    fn of_element(&self, parameter: P<SyntaxNode>, seen: &mut FxHashSet<&'static str>) -> Owner {
        let list = list_of(parameter).or_else(|| table_of(parameter));
        match list.map(|own| self.of(own, seen)) {
            Some(Owner::Other) => Owner::Other,
            _ => Owner::Unknown,
        }
    }

    /// The values that a variable has in the script.
    fn values(&self, declaration: P<SyntaxNode>, name: &str) -> Vec<P<SyntaxNode>> {
        let is_variable =
            matches!(declaration.kind(), SyntaxKind::VariableDeclaration | SyntaxKind::Parameter);
        let own = is_variable.then(|| declaration.initializer()).flatten().into_iter();
        let assigned = self.assigned.get(name).into_iter().flatten();
        let assigned = assigned
            .map(|own| own.as_binary_expression())
            .filter(|own| self.declared(own.left()).is_none_or(|all| all.contains(&declaration)));
        own.chain(assigned.map(ast::BinaryExpression::right)).collect()
    }

    fn of(&self, node: P<SyntaxNode>, seen: &mut FxHashSet<&'static str>) -> Owner {
        match node.kind() {
            SyntaxKind::ParenthesizedExpression
            | SyntaxKind::NonNullExpression
            | SyntaxKind::SatisfiesExpression
            | SyntaxKind::AwaitExpression => {
                node.expression().map_or(Owner::Unknown, |own| self.of(own, seen))
            }
            SyntaxKind::AsExpression | SyntaxKind::TypeAssertionExpression => {
                node.type_node().map_or(Owner::Unknown, |own| self.of_type(own))
            }
            SyntaxKind::ThisKeyword => {
                let member = ast::get_this_container(node, false, false);
                // There it is the class itself.
                if ast::is_static(member)
                    || member.kind() == SyntaxKind::ClassStaticBlockDeclaration
                {
                    return Owner::Other;
                }
                let class = member.parent().filter(|&own| ast::is_class_like(own));
                class.map_or(Owner::Unknown, |class| match class.name() {
                    Some(name) => self.class(name),
                    None => Owner::Other,
                })
            }
            SyntaxKind::NewExpression => {
                node.expression().map_or(Owner::Unknown, |own| self.class(own))
            }
            SyntaxKind::ArrayLiteralExpression => {
                let elements = node.as_array_literal_expression().elements.nodes();
                let is_other = |own: &P<SyntaxNode>| self.of(*own, seen) == Owner::Other;
                if elements.iter().all(is_other) { Owner::Other } else { Owner::Unknown }
            }
            SyntaxKind::ObjectLiteralExpression
            | SyntaxKind::StringLiteral
            | SyntaxKind::NoSubstitutionTemplateLiteral
            | SyntaxKind::TemplateExpression
            | SyntaxKind::NumericLiteral => Owner::Other,
            SyntaxKind::Identifier => {
                let name = node.text();
                let Some(declarations) = self.declared(node) else {
                    return Owner::Unknown;
                };
                if declarations.is_empty() {
                    // It is global.
                    return Owner::Other;
                }
                if !seen.insert(name) {
                    return Owner::Unknown;
                }
                let found = all_of(declarations.iter().map(|&own| match own.kind() {
                    SyntaxKind::VariableDeclaration | SyntaxKind::Parameter => {
                        if let Some(own) = own.type_node() {
                            return self.of_type(own);
                        }
                        let values = self.values(own, name);
                        if values.is_empty() && own.kind() == SyntaxKind::Parameter {
                            self.of_element(own, seen)
                        } else {
                            all_of(values.iter().map(|&own| self.of(own, seen)))
                        }
                    }
                    SyntaxKind::BindingElement => Owner::Unknown,
                    _ => Owner::Other,
                }));
                seen.remove(name);
                found
            }
            SyntaxKind::PropertyAccessExpression => {
                let (Some(object), Some(name)) = (node.expression(), node.name()) else {
                    return Owner::Unknown;
                };
                if matches!(name.text(), "componentInstance" | "instance") {
                    return self.found(object, seen);
                }
                // A class of the script can have an instance as a member. Others do not know the class.
                let is_property =
                    |own: &&P<SyntaxNode>| own.kind() == SyntaxKind::PropertyDeclaration;
                let declared = self.declarations.get(name.text()).into_iter().flatten();
                let is_open = |own: P<SyntaxNode>| {
                    self.mentions(own)
                        || own.type_node().is_some_and(|own| own.kind() == SyntaxKind::AnyKeyword)
                };
                if declared.filter(is_property).any(|&own| is_open(own)) {
                    return Owner::Unknown;
                }
                // `const setup = { child: new Fake() }`
                let values = self.properties.get(name.text()).into_iter().flatten();
                let mut names = FxHashSet::default();
                if values.into_iter().any(|&own| self.of(own, &mut names) == Owner::Own) {
                    return Owner::Unknown;
                }
                match self.of(object, seen) {
                    Owner::Other => Owner::Other,
                    _ => Owner::Unknown,
                }
            }
            SyntaxKind::ElementAccessExpression => {
                match node.expression().map(|own| self.of(own, seen)) {
                    Some(Owner::Other) => Owner::Other,
                    _ => Owner::Unknown,
                }
            }
            SyntaxKind::CallExpression if matches!(callee(node), Some("inject" | "get")) => {
                // `get` can also be the one of a map.
                let object = node.expression().and_then(|own| match own.kind() {
                    SyntaxKind::PropertyAccessExpression => own.expression(),
                    _ => None,
                });
                let object = object.and_then(|own| match own.kind() {
                    SyntaxKind::Identifier => Some(own.text()),
                    SyntaxKind::PropertyAccessExpression => own.name().map(|name| name.text()),
                    _ => None,
                });
                let is_injector = callee(node) == Some("inject")
                    || object.is_some_and(|own| {
                        own == "TestBed" || own.to_ascii_lowercase().ends_with("injector")
                    });
                let class = node.arguments().first().filter(|_| is_injector);
                class.map_or(Owner::Unknown, |&own| self.class(own))
            }
            SyntaxKind::CallExpression => {
                let Some(function) = node.expression().filter(|&own| is_identifier(own)) else {
                    return Owner::Unknown;
                };
                let name = function.text();
                if !seen.insert(name) {
                    return Owner::Unknown;
                }
                let declarations = self.declared(function).unwrap_or_default();
                let found = all_of(declarations.iter().map(|&own| self.returned(own, seen)));
                seen.remove(name);
                found
            }
            _ => Owner::Unknown,
        }
    }

    /// Whose element a fixture or what it finds is.
    fn found(&self, node: P<SyntaxNode>, seen: &mut FxHashSet<&'static str>) -> Owner {
        match node.kind() {
            SyntaxKind::ParenthesizedExpression
            | SyntaxKind::NonNullExpression
            | SyntaxKind::AwaitExpression
            | SyntaxKind::AsExpression
            | SyntaxKind::ElementAccessExpression => {
                node.expression().map_or(Owner::Unknown, |own| self.found(own, seen))
            }
            SyntaxKind::PropertyAccessExpression => match node.name().map(|name| name.text()) {
                Some("debugElement" | "componentRef") => {
                    node.expression().map_or(Owner::Unknown, |own| self.found(own, seen))
                }
                _ => Owner::Unknown,
            },
            SyntaxKind::CallExpression => {
                let argument = node.arguments().first().copied();
                match callee(node) {
                    Some("createComponent") => {
                        argument.map_or(Owner::Unknown, |own| self.class(own))
                    }
                    Some("query" | "queryAll") => {
                        argument.map_or(Owner::Unknown, |own| self.searched(own))
                    }
                    Some("at" | "filter" | "find" | "pop" | "shift" | "slice") => {
                        let list = node.expression().and_then(|own| own.expression());
                        list.map_or(Owner::Unknown, |own| self.found(own, seen))
                    }
                    Some(name) if node.expression().is_some_and(is_identifier) => {
                        let declared = self.declarations.get(name).into_iter().flatten();
                        all_of(declared.map(|&own| self.searched(own)))
                    }
                    _ => Owner::Unknown,
                }
            }
            SyntaxKind::Identifier => {
                let name = node.text();
                if !seen.insert(name) {
                    return Owner::Unknown;
                }
                let declarations = self.declared(node).unwrap_or_default();
                let found = all_of(declarations.iter().map(|&own| {
                    // `icon => ...` of `all.find()`
                    if own.kind() == SyntaxKind::Parameter
                        && own.type_node().is_none()
                        && let Some(list) = list_of(own)
                    {
                        return self.found(list, seen);
                    }
                    let fixture = own.type_node().filter(|own| {
                        own.kind() == SyntaxKind::TypeReference && {
                            let name = own.as_type_reference_node().type_name;
                            is_identifier(name) && name.text() == "ComponentFixture"
                        }
                    });
                    match fixture.and_then(|own| own.type_arguments().first().copied()) {
                        Some(own) => self.of_type(own),
                        None => {
                            all_of(self.values(own, name).iter().map(|&own| self.found(own, seen)))
                        }
                    }
                }));
                seen.remove(name);
                found
            }
            _ => Owner::Unknown,
        }
    }

    /// What `By.css('...')` and `By.directive(...)` in the code look for.
    fn searched(&self, node: P<SyntaxNode>) -> Owner {
        fn read(script: &Script, node: P<SyntaxNode>, found: &mut Vec<Owner>) {
            if node.kind() == SyntaxKind::CallExpression
                && let Some(&argument) = node.arguments().first()
            {
                match callee(node) {
                    Some("css") if ast::is_string_literal_like(argument) => {
                        found.push(match (script.is_found)(argument.text()) {
                            Some(true) => Owner::Own,
                            Some(false) => Owner::Other,
                            None => Owner::Unknown,
                        });
                    }
                    Some("css") => found.push(Owner::Unknown),
                    Some("directive") => found.push(script.class(argument)),
                    _ => {}
                }
            }
            node.for_each_child(&mut |child| {
                read(script, child, found);
                false
            });
        }
        let mut found = Vec::new();
        read(self, node, &mut found);
        all_of(found)
    }

    /// Whether the script can have an instance of the class in a variable that does not say so.
    fn has_instances(&self, node: P<SyntaxNode>) -> bool {
        let is_listed = |node: P<SyntaxNode>| {
            node.parent().is_some_and(|parent| {
                matches!(
                    parent.kind(),
                    SyntaxKind::ArrayLiteralExpression
                        | SyntaxKind::ClassDeclaration
                        | SyntaxKind::ImportSpecifier
                        | SyntaxKind::ExportSpecifier
                )
            })
        };
        let is_instance = match node.kind() {
            SyntaxKind::Identifier => self.is_class(node.text()) && !is_listed(node),
            SyntaxKind::PropertyAccessExpression => {
                node.name().is_some_and(|name| name.text() == "componentInstance")
                    && self.of(node, &mut FxHashSet::default()) != Owner::Other
            }
            _ => false,
        };
        let mut found = is_instance;
        node.for_each_child(&mut |child| {
            found = found || self.has_instances(child);
            found
        });
        found
    }

    /// Finds the places that have the member. An error is one where it is not known.
    fn uses(&self, node: P<SyntaxNode>, name: &str, found: &mut Vec<usize>, unknown: &mut Unknown) {
        let is_name = |own: P<SyntaxNode>| {
            (is_identifier(own) || ast::is_string_literal_like(own)) && own.text() == name
        };
        let place = match node.kind() {
            SyntaxKind::PropertyAccessExpression => node
                .name()
                .filter(|&own| is_name(own))
                .map(|own| (start(self.file, own), node.expression())),
            SyntaxKind::ElementAccessExpression => {
                let argument = node.as_element_access_expression().argument_expression;
                (ast::is_string_literal_like(argument) && is_name(argument))
                    .then(|| (start(self.file, argument) + 1, node.expression()))
            }
            _ => None,
        };
        if let Some((at, object)) = place {
            match object.map(|own| self.of(own, &mut FxHashSet::default())) {
                Some(Owner::Own) => found.push(at),
                Some(Owner::Other) => {}
                _ => {
                    unknown.at = unknown.at.or(Some(at));
                    // That is in one of several classes with the name.
                    unknown.is_certain |=
                        object.is_some_and(|own| own.kind() == SyntaxKind::ThisKeyword);
                }
            }
        }
        // `{ name }` of an instance, and `{ name: 1 } as Fake`, have more than the name to change.
        let mut holder = match node.kind() {
            SyntaxKind::BindingElement => {
                let key = node.as_binding_element().property_name().or(node.name());
                key.filter(|&own| is_identifier(own) && is_name(own))
                    .and_then(|_| node.parent()?.parent())
            }
            SyntaxKind::PropertyAssignment | SyntaxKind::ShorthandPropertyAssignment => {
                node.name().filter(|&own| is_name(own)).and_then(|_| node.parent()?.parent())
            }
            _ => None,
        };
        // `{ componentInstance: { name } }`
        let mut is_nested = false;
        while let Some(own) = holder.filter(|own| own.kind() == SyntaxKind::BindingElement) {
            is_nested = true;
            holder = own.parent().and_then(|own| own.parent());
        }
        if let Some(holder) = holder {
            let is_value = matches!(
                holder.kind(),
                SyntaxKind::VariableDeclaration | SyntaxKind::Parameter | SyntaxKind::AsExpression
            );
            let is_typed = is_value && holder.type_node().is_some_and(|own| self.mentions(own));
            let is_read = node.kind() == SyntaxKind::BindingElement
                && is_value
                && holder.type_node().is_none();
            let owner = is_read.then(|| match holder.initializer() {
                Some(own) => self.of(own, &mut FxHashSet::default()),
                None => self.of_element(holder, &mut FxHashSet::default()),
            });
            if is_typed || owner.is_some_and(|own| own != Owner::Other) {
                let at = start(self.file, node);
                unknown.at = unknown.at.or(Some(at));
                unknown.is_certain |= is_typed || !is_nested && owner == Some(Owner::Own);
            }
        }
        node.for_each_child(&mut |child| {
            self.uses(child, name, found, unknown);
            false
        });
    }
}

/// Where a script has the member `name` of an instance of the classes. An error is a place where it is not known
/// whether it is one.
pub fn uses(
    file: P<SourceFile>,
    classes: &[&str],
    is_found: &dyn Fn(&str) -> Option<bool>,
    name: &str,
) -> Result<Vec<usize>, usize> {
    let mut script = Script {
        file,
        classes: classes.to_vec(),
        is_found,
        extended: Vec::new(),
        declarations: FxHashMap::default(),
        properties: FxHashMap::default(),
        assigned: FxHashMap::default(),
    };
    let statements = file.statements().nodes();
    for &statement in statements {
        script.read(statement);
    }
    let (mut found, mut unknown) = (Vec::new(), Unknown::default());
    // A member that such a class has itself would have to change, too.
    for class in &script.extended {
        let members = class.members().iter().filter_map(|own| own.name());
        if let Some(own) = members.filter(|own| is_identifier(*own)).find(|own| own.text() == name)
        {
            unknown = Unknown { at: Some(start(file, own)), is_certain: true };
        }
    }
    for &statement in statements {
        script.uses(statement, name, &mut found, &mut unknown);
    }
    match unknown.at {
        Some(at)
            if unknown.is_certain || statements.iter().any(|&own| script.has_instances(own)) =>
        {
            Err(at)
        }
        _ => Ok(found),
    }
}
