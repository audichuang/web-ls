//! What a file declares for Angular and what it says about it, for features that follow the names from file to file:
//! which classes a template can use, and completion.

use tsrs_ast::{self as ast, Kind as SyntaxKind, Node as SyntaxNode, SourceFile};
use tsrs_core::P;

use crate::angular_selector::{Selector, parse};
use crate::angular_types::{
    bare, classes, compiled_arguments, compiled_exports, compiled_members, constant, decorator,
    export_names, list_members, members, name_text, option, property, string_option, string_type,
    templates_of, text_of, value,
};

/// Lists of lists beyond this are not read: one can have itself.
const MAX_DEPTH: usize = 16;

#[derive(Default, PartialEq, Eq)]
pub struct AngularFacts {
    pub classes: Vec<AngularClass>,
    /// `NgModule`s, and lists of classes.
    pub groups: Vec<AngularGroup>,
    /// The names that other modules can import.
    pub exports: Vec<(String, AngularItem)>,
    /// The modules of `export * from`.
    pub reexported: Vec<String>,
    /// Those of them from which it has only types: `export type * from`.
    pub type_modules: Vec<String>,
    /// The names of exports that are only types. The types of packages can lead to classes through these.
    pub types: Vec<String>,
    /// The constants that are strings.
    pub texts: Vec<(String, String)>,
    /// The classes that are none of Angular's.
    pub others: Vec<String>,
}

/// A component, a directive or a pipe.
#[derive(Default, PartialEq, Eq)]
pub struct AngularClass {
    pub name: String,
    pub selectors: Vec<Selector>,
    /// The names in templates, and those of the members.
    pub inputs: Vec<(String, String)>,
    /// The same for outputs.
    pub outputs: Vec<(String, String)>,
    /// Whether it can have outputs that are not known here.
    pub has_open_outputs: bool,
    /// Those of the inputs that every element needs.
    pub required: Vec<String>,
    pub is_pipe: bool,
    /// The name of a pipe.
    pub pipe: Option<String>,
    pub is_component: bool,
    /// Whether it renders the element it is on as a template: `*name`.
    pub is_structural: bool,
    /// None if the version of Angular decides.
    pub is_standalone: Option<bool>,
    /// What a component imports.
    pub imports: Vec<AngularItem>,
    pub schemas: AngularSchemas,
    /// The file that a component names in `templateUrl`.
    pub template: Option<String>,
    /// What it extends.
    pub parent: Option<AngularItem>,
    /// The directives that it brings to its elements.
    pub hosts: Vec<AngularHost>,
    /// Whether it can have inputs that are not known here.
    pub is_open: bool,
    /// The names in `exportAs`. None if they are not known here.
    pub exported: Option<Vec<String>>,
    /// The constant with its selector or the name of the pipe.
    pub constant: Option<AngularItem>,
}

/// A host directive with the names that elements have for its inputs and outputs, and its own.
#[derive(PartialEq, Eq)]
pub struct AngularHost {
    pub class: AngularItem,
    pub inputs: Vec<(String, String)>,
    pub outputs: Vec<(String, String)>,
}

/// The names that are allowed although nothing declares them.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct AngularSchemas {
    /// `NO_ERRORS_SCHEMA`, or one that is not known.
    pub is_any: bool,
    /// `CUSTOM_ELEMENTS_SCHEMA`
    pub is_custom: bool,
}

#[derive(Default, PartialEq, Eq)]
pub struct AngularGroup {
    pub name: String,
    pub is_module: bool,
    pub declarations: Vec<AngularItem>,
    pub imports: Vec<AngularItem>,
    /// What a module exports, or a list has.
    pub exports: Vec<AngularItem>,
    pub schemas: AngularSchemas,
    /// The modules that methods such as `forRoot` return.
    pub methods: Vec<(String, AngularItem)>,
}

/// What an expression or a type names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AngularItem {
    /// A class, a list or a constant of the same file.
    Own(String),
    Imported {
        module: String,
        /// The one in that module.
        name: String,
        local: String,
    },
    /// The module that a method of another one returns: `RouterModule.forChild(routes)`.
    Call(Box<AngularItem>, String),
    /// Nothing that can be followed.
    Unknown,
}

impl AngularItem {
    /// The name that it has where it is declared, as far as that is known here.
    pub fn name(&self) -> Option<&str> {
        match self {
            // What a module exports by default has its name only there.
            AngularItem::Imported { name, local, .. } if name == "default" => Some(local),
            AngularItem::Own(name) | AngularItem::Imported { name, .. } => Some(name),
            AngularItem::Call(module, _) => module.name(),
            AngularItem::Unknown => None,
        }
    }
}

pub fn facts(file: P<SourceFile>) -> AngularFacts {
    let mut facts = AngularFacts::default();
    let has = |text: &str| memchr::memmem::find(file.text().as_bytes(), text.as_bytes()).is_some();
    if file.is_declaration_file() && has("ɵɵ") {
        classes(file).for_each(|class| add_compiled(file, class, &mut facts));
    } else if !file.is_declaration_file() && has("@angular/") {
        classes(file).for_each(|class| add_decorated(file, class, &mut facts));
    }
    let names = classes(file).filter_map(|class| Some(class.name()?.text().to_string()));
    let is_other = |name: &String| {
        !facts.classes.iter().any(|class| class.name == *name)
            && !facts.groups.iter().any(|group| group.name == *name)
    };
    facts.others = names.filter(is_other).collect();
    // Then a class that looks like none of Angular's can be one, and any can have more inputs.
    if !file.is_declaration_file() && has_other_names(file) {
        facts.others.clear();
        facts.classes.iter_mut().for_each(|class| class.is_open = true);
    }
    for variable in variables(file) {
        let Some(name) = variable.name().filter(|name| name.kind() == SyntaxKind::Identifier)
        else {
            continue;
        };
        let Some(value) = variable.initializer().or_else(|| variable.type_node()).map(bare) else {
            continue;
        };
        let name = name.text().to_string();
        if let Some(text) = text_of_literal(value) {
            facts.texts.push((name, text.to_string()));
        } else if is_list(value) {
            facts.groups.push(AngularGroup {
                name,
                exports: items(file, Some(value)),
                ..Default::default()
            });
        }
    }
    file.statements().nodes().iter().for_each(|&node| add_exports(file, node, &mut facts));
    facts
}

/// The object in the `@Component` or `@NgModule` of a class and, if it has `imports`, the list. None if another item
/// cannot be added to them there, as some of it is written elsewhere.
pub fn imports_of(
    file: P<SourceFile>,
    class: &str,
) -> Option<(P<SyntaxNode>, Option<P<SyntaxNode>>)> {
    let mut classes = classes(file);
    let class = classes.find(|own| own.name().is_some_and(|name| name.text() == class))?;
    let mut decorators = class.modifier_nodes().iter().filter_map(|&node| decorator(node));
    let (_, call) = decorators.find(|(name, _)| matches!(*name, "Component" | "NgModule"))?;
    let options = bare(*call.arguments().first()?);
    if !is_plain(options) {
        return None;
    }
    if property(options, "imports").is_none() {
        return Some((options, None));
    }
    let list = bare(option(options, "imports")?);
    (list.kind() == SyntaxKind::ArrayLiteralExpression).then_some((options, Some(list)))
}

/// Whether a file has names of its own for what declares classes and inputs: `Input as Prop`, `ng.Input`.
fn has_other_names(file: P<SourceFile>) -> bool {
    file.statements().nodes().iter().any(|statement| {
        let is_core = statement.kind() == SyntaxKind::ImportDeclaration
            && statement.module_specifier().is_some_and(|module| {
                ast::is_string_literal_like(module) && module.text() == "@angular/core"
            });
        let clause = if is_core { statement.import_clause() } else { None };
        clause.and_then(|clause| clause.as_import_clause().named_bindings).is_some_and(|bindings| {
            bindings.kind() == SyntaxKind::NamespaceImport
                || bindings.elements().iter().any(|own| {
                    let name = own.property_name().and_then(name_text);
                    name.is_some_and(|name| {
                        matches!(name, "Component" | "Directive" | "Input" | "input" | "model")
                    })
                })
        })
    })
}

/// The text of a string, or of the type of one.
fn text_of_literal(value: P<SyntaxNode>) -> Option<&'static str> {
    if ast::is_string_literal_like(value) { Some(value.text()) } else { string_type(value) }
}

fn is_list(value: P<SyntaxNode>) -> bool {
    let value = match value.kind() {
        SyntaxKind::TypeOperator => value.as_type_operator_node().type_(),
        _ => value,
    };
    matches!(value.kind(), SyntaxKind::ArrayLiteralExpression | SyntaxKind::TupleType)
}

fn add_exports(file: P<SourceFile>, statement: P<SyntaxNode>, facts: &mut AngularFacts) {
    match statement.kind() {
        SyntaxKind::ExportDeclaration => {
            let module = statement
                .module_specifier()
                .filter(|&module| ast::is_string_literal_like(module))
                .map(|module| module.text().to_string());
            let is_type = statement.is_type_only();
            let Some(clause) = statement.as_export_declaration().export_clause else {
                facts.type_modules.extend(module.clone().filter(|_| is_type));
                facts.reexported.extend(module);
                return;
            };
            if clause.kind() != SyntaxKind::NamedExports {
                return;
            }
            for specifier in clause.elements() {
                let Some(name) = specifier.name() else {
                    continue;
                };
                let source = specifier.property_name().unwrap_or(name).text();
                let item = match &module {
                    Some(module) => AngularItem::Imported {
                        module: module.clone(),
                        name: source.to_string(),
                        local: name.text().to_string(),
                    },
                    None => named(file, source, None),
                };
                if is_type
                    || specifier.is_type_only()
                    || module.is_none() && is_type_import(file, source)
                {
                    facts.types.push(name.text().to_string());
                }
                facts.exports.push((name.text().to_string(), item));
            }
        }
        SyntaxKind::ExportAssignment => {
            if let Some(value) = statement.expression() {
                let item = match value.kind() {
                    SyntaxKind::Identifier => named(file, value.text(), None),
                    _ => AngularItem::Unknown,
                };
                facts.exports.push(("default".to_string(), item));
            }
        }
        SyntaxKind::ClassDeclaration | SyntaxKind::VariableStatement => {
            let has = |kind| statement.modifier_nodes().iter().any(|m| m.kind() == kind);
            if !has(SyntaxKind::ExportKeyword) {
                return;
            }
            let is_default = has(SyntaxKind::DefaultKeyword);
            let names = if statement.kind() == SyntaxKind::ClassDeclaration {
                statement.name().into_iter().collect()
            } else {
                let list = statement.as_variable_statement().declaration_list();
                let list = list.as_variable_declaration_list().declarations().nodes();
                list.iter().filter_map(|own| own.name()).collect::<Vec<_>>()
            };
            for name in names.into_iter().filter_map(name_text) {
                let exported = if is_default { "default" } else { name };
                facts.exports.push((exported.to_string(), AngularItem::Own(name.to_string())));
            }
        }
        _ => {}
    }
}

/// Whether a name of the file is imported as a type.
fn is_type_import(file: P<SourceFile>, local: &str) -> bool {
    file.statements().nodes().iter().any(|statement| {
        let clause = match statement.kind() {
            SyntaxKind::ImportDeclaration => statement.import_clause(),
            _ => None,
        };
        let is_local = |own: &P<SyntaxNode>| own.name().is_some_and(|name| name.text() == local);
        clause.is_some_and(|clause| {
            let bindings = clause.as_import_clause().named_bindings;
            let named = bindings.filter(|own| own.kind() == SyntaxKind::NamedImports);
            let mut named = named.map_or(&[][..], |own| own.elements()).iter();
            named.any(|own| is_local(own) && (clause.is_type_only() || own.is_type_only()))
                || clause.is_type_only() && is_local(&clause)
        })
    })
}

/// The variables at the top of a file.
pub fn variables(file: P<SourceFile>) -> impl Iterator<Item = P<SyntaxNode>> {
    let statements = file.statements().nodes().iter();
    statements.filter(|statement| statement.kind() == SyntaxKind::VariableStatement).flat_map(
        |statement| {
            let list = statement.as_variable_statement().declaration_list();
            list.as_variable_declaration_list().declarations().nodes().iter().copied()
        },
    )
}

/// What a name of the file, or the `member` of the namespace with that name, stands for.
fn named(file: P<SourceFile>, local: &str, member: Option<&str>) -> AngularItem {
    let imported = file.statements().nodes().iter().find_map(|statement| {
        if statement.kind() != SyntaxKind::ImportDeclaration {
            return None;
        }
        let clause = statement.import_clause()?.as_import_clause();
        let name = match (clause.named_bindings, member) {
            (Some(bindings), Some(member)) if bindings.kind() == SyntaxKind::NamespaceImport => {
                bindings.name().filter(|name| name.text() == local).map(|_| member)
            }
            (Some(bindings), None) if bindings.kind() == SyntaxKind::NamedImports => {
                bindings.elements().iter().find_map(|specifier| {
                    let name = specifier.name().filter(|name| name.text() == local)?;
                    Some(specifier.property_name().unwrap_or(name).text())
                })
            }
            _ => None,
        };
        let is_default =
            || clause.name.is_some_and(|name| member.is_none() && name.text() == local);
        let name = name.or_else(|| is_default().then_some("default"))?;
        // It can still be being written.
        let module =
            statement.module_specifier().filter(|&module| ast::is_string_literal_like(module))?;
        Some(AngularItem::Imported {
            module: module.text().to_string(),
            name: name.to_string(),
            local: local.to_string(),
        })
    });
    match imported {
        Some(imported) => imported,
        None if member.is_none() => AngularItem::Own(local.to_string()),
        None => AngularItem::Unknown,
    }
}

/// What the list `name` in the options of a decorator has.
fn listed(file: P<SourceFile>, options: Option<P<SyntaxNode>>, name: &str) -> Vec<AngularItem> {
    let Some(options) = options else {
        return Vec::new();
    };
    match property(options, name) {
        Some(own) if own.kind() == SyntaxKind::ShorthandPropertyAssignment => {
            items(file, own.name())
        }
        Some(_) => items(file, option(options, name)),
        None if is_plain(options) => Vec::new(),
        None => vec![AngularItem::Unknown],
    }
}

/// Whether all properties of an object are written there.
fn is_plain(options: P<SyntaxNode>) -> bool {
    options.kind() == SyntaxKind::ObjectLiteralExpression
        && options.properties().iter().all(|own| own.name().and_then(name_text).is_some())
}

/// What an expression or a type stands for.
fn items(file: P<SourceFile>, node: Option<P<SyntaxNode>>) -> Vec<AngularItem> {
    let mut result = Vec::new();
    match node {
        Some(node) => add(file, node, &mut result, 0),
        None => result.push(AngularItem::Unknown),
    }
    result
}

/// One that is not known says as much as many, which a long list of data would have.
fn push(result: &mut Vec<AngularItem>, item: AngularItem) {
    if item != AngularItem::Unknown || result.last() != Some(&item) {
        result.push(item);
    }
}

/// Adds what an expression or a type in a list stands for.
fn add(file: P<SourceFile>, node: P<SyntaxNode>, result: &mut Vec<AngularItem>, depth: usize) {
    if depth > MAX_DEPTH {
        push(result, AngularItem::Unknown);
        return;
    }
    let node = bare(node);
    let inner = match node.kind() {
        SyntaxKind::ArrayLiteralExpression => {
            node.elements().iter().for_each(|&item| add(file, item, result, depth + 1));
            return;
        }
        SyntaxKind::TupleType => {
            let items = node.as_tuple_type_node().elements();
            items.nodes().iter().for_each(|&item| add(file, item, result, depth + 1));
            return;
        }
        SyntaxKind::NeverKeyword => return,
        SyntaxKind::SpreadElement => node.expression(),
        SyntaxKind::TypeOperator => Some(node.as_type_operator_node().type_()),
        SyntaxKind::TypeQuery => Some(node.as_type_query_node().expr_name()),
        SyntaxKind::TypeReference => Some(node.as_type_reference_node().type_name()),
        SyntaxKind::CallExpression => {
            let callee = node.expression();
            let is_forward = callee.is_some_and(|callee| {
                let is_core = |name| matches!(named(file, name, None), AngularItem::Imported { module, name, .. } if module == "@angular/core" && name == "forwardRef");
                callee.kind() == SyntaxKind::Identifier
                    && (callee.text() == "forwardRef" || is_core(callee.text()))
            });
            if !is_forward {
                push(result, callee.map_or(AngularItem::Unknown, |callee| method(file, callee)));
                return;
            }
            let function = node.arguments().first();
            function
                .filter(|function| function.kind() == SyntaxKind::ArrowFunction)
                .and_then(|function| function.body())
                .filter(|body| body.kind() != SyntaxKind::Block)
        }
        _ => {
            push(result, entity(file, node));
            return;
        }
    };
    match inner {
        Some(inner) => add(file, inner, result, depth + 1),
        None => push(result, AngularItem::Unknown),
    }
}

/// `name` or `namespace.name`
fn entity(file: P<SourceFile>, node: P<SyntaxNode>) -> AngularItem {
    let (object, member) = match node.kind() {
        SyntaxKind::Identifier => return named(file, node.text(), None),
        SyntaxKind::PropertyAccessExpression => (node.expression(), node.name()),
        SyntaxKind::QualifiedName => {
            let name = node.as_qualified_name();
            (Some(name.left()), Some(name.right()))
        }
        _ => return AngularItem::Unknown,
    };
    match (object, member) {
        (Some(object), Some(member)) if object.kind() == SyntaxKind::Identifier => {
            named(file, object.text(), Some(member.text()))
        }
        _ => AngularItem::Unknown,
    }
}

/// The call of `RouterModule.forChild`
fn method(file: P<SourceFile>, callee: P<SyntaxNode>) -> AngularItem {
    if callee.kind() != SyntaxKind::PropertyAccessExpression {
        return AngularItem::Unknown;
    }
    match (callee.expression(), callee.name()) {
        (Some(module), Some(name)) => {
            AngularItem::Call(Box::new(entity(file, module)), name.text().to_string())
        }
        _ => AngularItem::Unknown,
    }
}

/// The modules that the static methods of a class return: `static forRoot(): ModuleWithProviders<UiModule>`.
fn methods(file: P<SourceFile>, class: P<SyntaxNode>) -> Vec<(String, AngularItem)> {
    let methods = class.members().iter().filter_map(|member| {
        let is_static =
            member.modifier_nodes().iter().any(|m| m.kind() == SyntaxKind::StaticKeyword);
        let is_method = member.kind() == SyntaxKind::MethodDeclaration;
        let name = member.name().filter(|_| is_static && is_method)?;
        let module = match member.type_node() {
            Some(returned)
                if returned.kind() == SyntaxKind::TypeReference
                    && text_of(file, returned.as_type_reference_node().type_name())
                        .ends_with("ModuleWithProviders") =>
            {
                returned.type_arguments().first().map(|&module| items(file, Some(module)))
            }
            Some(_) => None,
            None => member.body().and_then(|body| {
                let mut returns = body.statements().iter();
                let returned = returns.find(|s| s.kind() == SyntaxKind::ReturnStatement)?;
                let value = option(bare(returned.expression()?), "ngModule")?;
                Some(items(file, Some(value)))
            }),
        };
        match module.as_deref() {
            Some([module]) => Some((name_text(name)?.to_string(), module.clone())),
            _ => None,
        }
    });
    methods.collect()
}

/// What a class extends, or Unknown if that is an expression.
fn parent(file: P<SourceFile>, class: P<SyntaxNode>) -> Option<AngularItem> {
    let heritage = ast::get_class_extends_heritage_element(class)?;
    Some(heritage.expression().map_or(AngularItem::Unknown, |extended| entity(file, extended)))
}

fn schemas(options: Option<P<SyntaxNode>>) -> AngularSchemas {
    let Some(options) = options else {
        return AngularSchemas::default();
    };
    if is_plain(options) && property(options, "schemas").is_none() {
        return AngularSchemas::default();
    }
    let list = option(options, "schemas").map(bare);
    let is_custom = list.is_some_and(|list| {
        list.kind() == SyntaxKind::ArrayLiteralExpression
            && list.elements().iter().all(|item| {
                item.kind() == SyntaxKind::Identifier && item.text() == "CUSTOM_ELEMENTS_SCHEMA"
            })
    });
    let is_empty = list.is_some_and(|list| {
        list.kind() == SyntaxKind::ArrayLiteralExpression && list.elements().is_empty()
    });
    AngularSchemas { is_any: !is_custom, is_custom: is_custom && !is_empty }
}

fn public(members: Vec<(String, &'static str)>) -> Vec<(String, String)> {
    members.into_iter().map(|(public, member)| (public, member.to_string())).collect()
}

/// The names in `["name", "name: alias"]`, each after its alias. None if there is something else in the list.
pub fn strings(list: P<SyntaxNode>) -> Option<Vec<(String, String)>> {
    let list =
        Some(constant(list)).filter(|list| list.kind() == SyntaxKind::ArrayLiteralExpression)?;
    let names = list.elements().iter().map(|&item| {
        let text = Some(bare(item)).filter(|&item| ast::is_string_literal_like(item))?.text();
        let (name, alias) = text.split_once(':').unwrap_or((text, text));
        Some((alias.trim().to_string(), name.trim().to_string()))
    });
    names.collect()
}

/// The host directives in the options of a decorator. None if not all of them are written there.
fn hosts(file: P<SourceFile>, options: P<SyntaxNode>) -> Option<Vec<AngularHost>> {
    if property(options, "hostDirectives").is_none() {
        return Some(Vec::new());
    }
    let list = value(options, "hostDirectives")?;
    if list.kind() != SyntaxKind::ArrayLiteralExpression {
        return None;
    }
    let hosts = list.elements().iter().map(|&item| {
        let item = bare(item);
        let is_object = item.kind() == SyntaxKind::ObjectLiteralExpression;
        let class = if is_object { option(item, "directive")? } else { item };
        let [class] = &*items(file, Some(class)) else {
            return None;
        };
        let is_written = !is_object || is_plain(item);
        let names = |name| match property(item, name) {
            Some(_) => strings(option(item, name)?),
            None => is_written.then(Vec::new),
        };
        Some(AngularHost {
            class: class.clone(),
            inputs: names("inputs")?,
            outputs: names("outputs")?,
        })
    });
    hosts.collect()
}

fn add_decorated(file: P<SourceFile>, class: P<SyntaxNode>, facts: &mut AngularFacts) {
    let Some(name) = class.name().map(|name| name.text().to_string()) else {
        return;
    };
    for (decorator, call) in class.modifier_nodes().iter().filter_map(|&node| decorator(node)) {
        let options = call.arguments().first().copied().map(bare);
        let is_known = options.is_none_or(is_plain);
        // False, true, or what is not known here.
        let standalone = options.and_then(|options| {
            property(options, "standalone")?;
            Some(
                option(options, "standalone")
                    .map_or(SyntaxKind::Unknown, |value| bare(value).kind()),
            )
        });
        let is_standalone = standalone.map(|value| value != SyntaxKind::FalseKeyword);
        let own = AngularClass { name: name.clone(), is_standalone, ..Default::default() };
        // The value of an option that is a string, or the constant with it.
        let text = |name: &str| -> (Option<&'static str>, Option<AngularItem>) {
            let Some(own) = options.and_then(|options| property(options, name)) else {
                return (None, (!is_known).then_some(AngularItem::Unknown));
            };
            let options = options.unwrap_or(own);
            let value = option(options, name).map(bare);
            match string_option(options, name) {
                Some(text) => (Some(text), None),
                None => (None, Some(value.map_or(AngularItem::Unknown, |v| entity(file, v)))),
            }
        };
        match decorator {
            "Component" | "Directive" => {
                let is_component = decorator == "Component";
                let mut members = members(file, class, None);
                if let Some(options) = options {
                    list_members(file, class, None, options, &mut members);
                }
                let hosts = options.map_or(Some(Vec::new()), |options| hosts(file, options));
                let (selector, constant) = text("selector");
                let exported = match text("exportAs") {
                    (names, None) if hosts.is_some() => {
                        Some(owned(names.map_or_else(Vec::new, export_names)))
                    }
                    _ => None,
                };
                let mut imports = listed(file, options, "imports");
                imports.extend(listed(file, options, "deferredImports"));
                let is_literal =
                    |value| matches!(value, SyntaxKind::TrueKeyword | SyntaxKind::FalseKeyword);
                // With other brackets than `{{ }}` the template says something else than is read here.
                let has_brackets =
                    options.is_some_and(|options| property(options, "interpolation").is_some());
                if has_brackets || standalone.is_some_and(|value| !is_literal(value)) {
                    imports.push(AngularItem::Unknown);
                }
                facts.classes.push(AngularClass {
                    selectors: parse(selector.unwrap_or_default()),
                    is_open: members.is_open || !is_known || hosts.is_none(),
                    exported,
                    inputs: public(members.inputs),
                    has_open_outputs: members.has_open_outputs || hosts.is_none(),
                    outputs: public(members.outputs),
                    required: members.required,
                    is_component,
                    is_structural: !is_component && text_of(file, class).contains("TemplateRef"),
                    imports,
                    schemas: schemas(options),
                    template: templates_of(file, class).into_iter().next(),
                    parent: parent(file, class),
                    hosts: hosts.unwrap_or_default(),
                    constant,
                    ..own
                });
            }
            "Pipe" => {
                let (pipe, constant) = text("name");
                let pipe = pipe.map(str::to_string);
                facts.classes.push(AngularClass { is_pipe: true, pipe, constant, ..own });
            }
            "NgModule" => facts.groups.push(AngularGroup {
                name: name.clone(),
                is_module: true,
                declarations: listed(file, options, "declarations"),
                imports: listed(file, options, "imports"),
                exports: listed(file, options, "exports"),
                schemas: schemas(options),
                methods: methods(file, class),
            }),
            _ => {}
        }
    }
}

fn owned(names: Vec<&str>) -> Vec<String> {
    names.into_iter().map(str::to_string).collect()
}

fn add_compiled(file: P<SourceFile>, class: P<SyntaxNode>, facts: &mut AngularFacts) {
    let (Some(name), Some((kind, arguments))) = (class.name(), compiled_arguments(class)) else {
        return;
    };
    let is_true = |at: usize| arguments.get(at).map(|&value| text_of(file, value) == "true");
    let own = AngularClass { name: name.text().to_string(), ..Default::default() };
    match (kind, arguments) {
        ("ɵpipe", [_, pipe, ..]) => facts.classes.push(AngularClass {
            is_pipe: true,
            pipe: string_type(*pipe).map(str::to_string),
            is_standalone: Some(is_true(2).unwrap_or_default()),
            ..own
        }),
        ("ɵmod", [_, _, _, exports]) => facts.groups.push(AngularGroup {
            name: own.name,
            is_module: true,
            exports: items(file, Some(*exports)),
            methods: methods(file, class),
            ..Default::default()
        }),
        ("ɵcmp" | "ɵdir", [_, selector, exported, inputs, outputs, ..]) => {
            // Its constructor takes the template, or it says how the template is typed.
            let is_of_template = |member: &P<SyntaxNode>| match member.kind() {
                SyntaxKind::Constructor => text_of(file, *member).contains("TemplateRef<"),
                _ => member.name().is_some_and(|own| {
                    own.kind() == SyntaxKind::Identifier && own.text().starts_with("ngTemplate")
                }),
            };
            let hosts = arguments.get(8).filter(|list| list.kind() == SyntaxKind::TupleType);
            let hosts = hosts.iter().flat_map(|list| list.elements());
            let inputs = compiled_members(*inputs);
            let required = inputs.iter().filter(|input| input.is_required);
            facts.classes.push(AngularClass {
                selectors: parse(string_type(*selector).unwrap_or_default()),
                required: required.map(|input| input.public.clone()).collect(),
                inputs: inputs
                    .into_iter()
                    .map(|input| (input.public, input.member.to_string()))
                    .collect(),
                outputs: compiled_names(*outputs),
                is_component: kind == "ɵcmp",
                exported: Some(owned(compiled_exports(*exported))),
                is_structural: kind == "ɵdir" && class.members().iter().any(is_of_template),
                is_standalone: Some(is_true(7).unwrap_or_default()),
                parent: parent(file, class),
                hosts: hosts.map(|&item| compiled_host(file, item)).collect(),
                ..own
            });
        }
        _ => {}
    }
}

/// `{ directive: typeof i1.Tip; inputs: { "name": "alias"; }; outputs: {}; }`
fn compiled_host(file: P<SourceFile>, item: P<SyntaxNode>) -> AngularHost {
    let find = |name| {
        let members = if item.kind() == SyntaxKind::TypeLiteral { item.members() } else { &[] };
        let member = members.iter().find(|own| own.name().and_then(name_text) == Some(name));
        member?.type_node()
    };
    AngularHost {
        class: items(file, find("directive")).pop().unwrap_or(AngularItem::Unknown),
        inputs: find("inputs").map_or_else(Vec::new, compiled_names),
        outputs: find("outputs").map_or_else(Vec::new, compiled_names),
    }
}

fn compiled_names(map: P<SyntaxNode>) -> Vec<(String, String)> {
    compiled_members(map).into_iter().map(|own| (own.public, own.member.to_string())).collect()
}
