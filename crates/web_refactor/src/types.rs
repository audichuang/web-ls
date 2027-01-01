//! Refactorings of types and members.

use std::fmt::Write as _;

use tsrs_ast::{self as ast, Kind, ModifierFlags, Node};
use tsrs_checker::Checker;
use tsrs_core::P;
use tsrs_lsproto::CodeActionKind;

use crate::extract_function::printed;
use crate::extract_variable::unique_name;
use crate::signature::references;
use crate::{
    Edit, Refactoring, Selection, end_of, indentation_at, indentation_unit, is_in_statement_list,
    is_script_with_types, line_start, new_line_of, start_of, text_of, walk,
};

/// `let a: { b: string }` -> `interface NewType { b: string }`
pub fn extract_type(selection: &Selection) -> Vec<Refactoring> {
    extracted_type(selection).unwrap_or_default()
}

fn extracted_type(selection: &Selection) -> Option<Vec<Refactoring>> {
    let file = selection.file;
    let text = file.text();
    let selected = text.get(selection.start as usize..selection.end as usize)?;
    if selected.trim().is_empty() || !is_script_with_types(file) || file.is_content_mapped() {
        return None;
    }
    let start = selection.start + (selected.len() - selected.trim_start().len()) as u32;
    let end = start + selected.trim().len() as u32;
    let token = tsrs_astnav::get_token_at_position(file, start);
    let node = ast::find_ancestor(token, |node| {
        ast::is_part_of_type_node(node)
            && ast::is_type_node(node)
            && start_of(node, file) == start
            && end_of(node) == end
    })?;
    let statement = ast::find_ancestor(node, is_in_statement_list)?;
    // A type parameter from around it, `infer`, `this` and `asserts` mean something only where they are.
    let mut is_local = matches!(node.kind(), Kind::TypePredicate);
    let program = selection.ls.get_program();
    let mut checker = program.get_type_checker_for_file(selection.ctx, file);
    let mut parameters: Vec<P<Node>> = Vec::new();
    walk(node, &mut |inner| match inner.kind() {
        Kind::InferType | Kind::ThisType | Kind::ThisKeyword => is_local = true,
        Kind::Identifier => {
            let symbol = checker.get_symbol_at_location_exported(inner);
            for &declaration in symbol.map_or(&[][..], |symbol| symbol.declarations()) {
                let is_outside = ast::find_ancestor(declaration, |n| n == node).is_none();
                if declaration.kind() == Kind::TypeParameter && is_outside {
                    // One of the statement itself: `type A<T> = ...`.
                    if parameters.iter().all(|&known| known != declaration) {
                        parameters.push(declaration);
                    }
                }
            }
        }
        _ => {}
    });
    drop(checker);
    if is_local {
        return None;
    }
    let name = unique_name(selection, "NewType");
    let list = |describe: &dyn Fn(P<Node>) -> String| {
        if parameters.is_empty() {
            String::new()
        } else {
            let names: Vec<String> = parameters.iter().map(|&p| describe(p)).collect();
            format!("<{}>", names.join(", "))
        }
    };
    let declared = list(&|parameter| {
        let text = text_of(parameter, file);
        // A default is of use where the parameter was.
        text.split(" = ").next().unwrap_or(text).to_string()
    });
    let used = list(&|parameter| {
        parameter.name().map_or_else(String::new, |name| name.text().to_string())
    });
    let new_line = new_line_of(text);
    let anchor = start_of(statement, file);
    let indentation = indentation_at(text, anchor);
    let own = text_of(node, file);
    let at = line_start(text, anchor);
    let mut result = Vec::new();
    let mut offer = |title: &str, declaration: String| {
        result.push(Refactoring::new(
            title,
            CodeActionKind::REFACTOR_EXTRACT,
            vec![
                Edit::insert(at, format!("{indentation}{declaration}{new_line}{new_line}")),
                Edit::replace(start, end, format!("{name}{used}")),
            ],
        ));
    };
    offer("Extract to type alias", format!("type {name}{declared} = {own};"));
    if node.kind() == Kind::TypeLiteral {
        offer("Extract to interface", format!("interface {name}{declared} {own}"));
    }
    Some(result)
}

/// `function f() { return 1 }` -> `function f(): number { return 1 }`, with the cursor before the body.
pub fn infer_return_type(selection: &Selection) -> Option<Refactoring> {
    let file = selection.file;
    if !is_script_with_types(file) || file.is_declaration_file() {
        return None;
    }
    let token = tsrs_astnav::get_token_at_position(file, selection.start);
    let function = ast::find_ancestor(token, |node| {
        matches!(
            node.kind(),
            Kind::FunctionDeclaration
                | Kind::FunctionExpression
                | Kind::ArrowFunction
                | Kind::MethodDeclaration
                | Kind::GetAccessor
        )
    })?;
    let body = function.body()?;
    let text = file.text();
    if function.type_node().is_some() || selection.start > start_of(body, file) {
        return None;
    }
    let head_end = match function.kind() {
        Kind::ArrowFunction => {
            start_of(function.as_arrow_function().equals_greater_than_token?, file)
        }
        _ => start_of(body, file),
    };
    let head = text[..head_end as usize].trim_end();
    let result = {
        let program = selection.ls.get_program();
        let mut checker = program.get_type_checker_for_file(selection.ctx, file);
        let signature = checker.get_signature_from_declaration_exported(function);
        let kind = checker.get_return_type_of_signature_exported(signature);
        printed(selection, &mut checker, kind, function)?
    };
    let mut edits = Vec::new();
    if head.ends_with(')') {
        edits.push(Edit::insert(head.len() as u32, format!(": {result}")));
    } else {
        // `a => a`
        let &[parameter] = function.parameters() else {
            return None;
        };
        edits.push(Edit::insert(start_of(parameter, file), "("));
        edits.push(Edit::insert(end_of(parameter), format!("): {result}")));
    }
    Some(Refactoring::new("Add the inferred return type", CodeActionKind::REFACTOR_REWRITE, edits))
}

/// `a = 1` in a class -> `private _a = 1` with `get a()` and `set a(value)`.
pub fn generate_accessors(selection: &Selection) -> Option<Refactoring> {
    let file = selection.file;
    let token = tsrs_astnav::get_touching_property_name(file, selection.start);
    let property = ast::find_ancestor(token, |node| node.kind() == Kind::PropertyDeclaration)?;
    let name = property.name()?;
    let text = file.text();
    let class = property.parent()?;
    let unsupported = ModifierFlags::Abstract
        | ModifierFlags::Ambient
        | ModifierFlags::Accessor
        | ModifierFlags::Override;
    if name.kind() != Kind::Identifier
        || selection.start > end_of(name)
        || !ast::is_class_like(class)
        || ast::has_syntactic_modifier(property, unsupported)
        || text[start_of(property, file) as usize..].starts_with('@')
        || property.question_token().is_some()
    {
        return None;
    }
    let field = format!("_{}", name.text().trim_start_matches('_'));
    let is_taken = name.text().starts_with('_')
        || class.members().iter().any(|member| {
            member.name().is_some_and(|own| own.kind() == Kind::Identifier && own.text() == field)
        });
    if is_taken {
        return None;
    }
    let is_static = ast::has_syntactic_modifier(property, ModifierFlags::Static);
    let is_readonly = ast::has_syntactic_modifier(property, ModifierFlags::Readonly);
    let is_typed = is_script_with_types(file);
    let kind = match property.type_node() {
        Some(kind) => Some(text_of(kind, file).to_string()),
        None if is_typed => {
            let program = selection.ls.get_program();
            let mut checker = program.get_type_checker_for_file(selection.ctx, file);
            let kind = checker.get_type_at_location(name);
            Some(printed(selection, &mut checker, kind, property)?)
        }
        None => None,
    };
    let (new_line, unit) = (new_line_of(text), indentation_unit(text));
    let start = start_of(property, file);
    let indentation = indentation_at(text, start);
    let modifiers = &text[start as usize..start_of(name, file) as usize];
    let visibility = ["private", "protected", "public"]
        .into_iter()
        .find(|word| modifiers.split_ascii_whitespace().any(|own| own == *word));
    let prefix = format!(
        "{}{}",
        visibility.map_or_else(String::new, |word| format!("{word} ")),
        if is_static { "static " } else { "" }
    );
    let own_modifiers = format!(
        "{}{}{}",
        if is_typed { "private " } else { "" },
        if is_static { "static " } else { "" },
        if is_readonly { "readonly " } else { "" }
    );
    let owner = if is_static { class.name()?.text().to_string() } else { "this".to_string() };
    let of_type = kind.map_or_else(String::new, |kind| format!(": {kind}"));
    let property_name = name.text();
    let line = format!("{new_line}{indentation}");
    let mut accessors = format!(
        "{line}{prefix}get {property_name}(){of_type} {{{line}{unit}return {owner}.{field};{line}}}"
    );
    if !is_readonly {
        let _ = write!(
            accessors,
            "{line}{prefix}set {property_name}(value{of_type}) {{{line}{unit}{owner}.{field} = value;{line}}}"
        );
    }
    let mut edits = vec![
        Edit::replace(start, end_of(name), format!("{own_modifiers}{field}")),
        Edit::insert(end_of(property), accessors),
    ];
    // Only the constructor can write to a property without a setter.
    if is_readonly {
        for reference in references(selection, name)? {
            let in_constructor = ast::find_ancestor(reference, |n| n.kind() == Kind::Constructor);
            if in_constructor.is_some_and(|constructor| constructor.parent() == Some(class)) {
                edits.push(Edit::replace(
                    start_of(reference, file),
                    end_of(reference),
                    field.as_str(),
                ));
            }
        }
    }
    Some(Refactoring::new(
        "Generate 'get' and 'set' accessors",
        CodeActionKind::REFACTOR_REWRITE,
        edits,
    ))
}

/// `a && a.b && a.b.c` -> `a?.b?.c`
pub fn to_optional_chain(selection: &Selection) -> Option<Refactoring> {
    let file = selection.file;
    let is_and = |node: P<Node>| {
        node.kind() == Kind::BinaryExpression
            && node.as_binary_expression().operator_token.kind() == Kind::AmpersandAmpersandToken
    };
    let token = tsrs_astnav::get_token_at_position(file, selection.start);
    let mut root = ast::find_ancestor(token, is_and)?;
    while let Some(parent) = root.parent().filter(|&parent| is_and(parent)) {
        root = parent;
    }
    let mut operands = Vec::new();
    let mut node = root;
    while is_and(node) {
        let binary = node.as_binary_expression();
        operands.push(binary.right.get());
        node = binary.left;
    }
    operands.push(node);
    operands.reverse();

    // The longest run of operands that each go on from the one before.
    let is_chain = |node: P<Node>| {
        let mut node = node;
        loop {
            match node.kind() {
                Kind::Identifier | Kind::ThisKeyword => return true,
                Kind::PropertyAccessExpression
                | Kind::ElementAccessExpression
                | Kind::CallExpression => {}
                _ => return false,
            }
            match node.expression() {
                Some(inner) => node = inner,
                None => return false,
            }
        }
    };
    let own = |node: P<Node>| text_of(node, file);
    let last = operands.len() - 1;
    let target = operands[last];
    let mut first = last;
    while first > 0
        && is_chain(operands[first])
        && is_chain(operands[first - 1])
        && operands[first - 1].kind() != Kind::CallExpression
        && continues(own(operands[first - 1]), own(operands[first]))
    {
        first -= 1;
    }
    if first == last {
        return None;
    }
    {
        // Another falsy value than null and undefined is not what `?.` stops at.
        let program = selection.ls.get_program();
        let mut checker = program.get_type_checker_for_file(selection.ctx, file);
        if !operands[first..last].iter().all(|&operand| only_nullish(&mut checker, operand)) {
            return None;
        }
        // `a && a.b` is `null` where `a?.b` is `undefined`; as a condition both are false.
        if !is_condition(root)
            && operands[first..last].iter().any(|&operand| can_be_null(&mut checker, operand))
        {
            return None;
        }
    }
    let text = own(target);
    let mut result = String::new();
    let mut at = 0;
    for &operand in &operands[first..last] {
        let length = own(operand).len();
        result.push_str(&text[at..length]);
        let rest = &text[length..];
        if !rest.starts_with("?.") {
            result.push_str(if rest.starts_with('.') { "?" } else { "?." });
        }
        at = length;
    }
    result.push_str(&text[at..]);
    let start = start_of(operands[first], file);
    Some(Refactoring::new(
        "Convert to optional chaining",
        CodeActionKind::REFACTOR_REWRITE,
        vec![Edit::replace(start, end_of(target), result)],
    ))
}

fn continues(shorter: &str, longer: &str) -> bool {
    longer.strip_prefix(shorter).is_some_and(|rest| rest.starts_with(['.', '[', '(', '?']))
}

fn is_condition(node: P<Node>) -> bool {
    node.parent().is_some_and(|parent| match parent.kind() {
        Kind::IfStatement | Kind::WhileStatement | Kind::DoStatement => {
            parent.expression() == Some(node)
        }
        Kind::ConditionalExpression => parent.as_conditional_expression().condition == node,
        Kind::ParenthesizedExpression => is_condition(parent),
        Kind::PrefixUnaryExpression | Kind::ExpressionStatement => true,
        _ => false,
    })
}

pub fn parts(kind: P<tsrs_checker::Type>) -> Vec<P<tsrs_checker::Type>> {
    if kind.flags().intersects(tsrs_checker::TypeFlags::Union) {
        kind.types().to_vec()
    } else {
        vec![kind]
    }
}

/// Whether the only falsy values of the expression are null and undefined.
fn only_nullish(checker: &mut Checker, node: P<Node>) -> bool {
    use tsrs_checker::TypeFlags;
    let kind = checker.get_type_at_location(node);
    let truthy = TypeFlags::Object | TypeFlags::ESSymbolLike | TypeFlags::Nullable;
    parts(kind).into_iter().all(|part| part.flags().intersects(truthy))
}

fn can_be_null(checker: &mut Checker, node: P<Node>) -> bool {
    let kind = checker.get_type_at_location(node);
    parts(kind).into_iter().any(|part| part.flags().intersects(tsrs_checker::TypeFlags::Null))
}
