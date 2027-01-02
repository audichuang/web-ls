//! The names of Angular classes that templates use, where the scripts of a project write them.

use std::ops::Range;

use tsrs_ast::{self as ast, Kind as SyntaxKind, Node as SyntaxNode, SourceFile};
use tsrs_core::{P, tspath};
use tsrs_scanner::get_token_pos_of_node;

use crate::angular_types::{decorator, option, string_option};

/// A name or the content of a string, and where it starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    pub text: String,
    pub start: usize,
}

/// An input or output.
#[derive(Clone, Debug)]
pub struct Member {
    pub name: Written,
    /// Its name in templates, if that is another.
    pub alias: Option<Written>,
    pub is_input: bool,
    /// A `model()` is both, and the output has the name `nameChange`.
    pub is_output: bool,
}

impl Member {
    pub fn public(&self) -> &str {
        &self.alias.as_ref().unwrap_or(&self.name).text
    }

    pub fn is_model(&self) -> bool {
        self.is_input && self.is_output
    }
}

/// An expression that a script writes in a string.
#[derive(Clone, Debug)]
pub struct Expression {
    pub code: Written,
    /// Whether it is one string without escapes. Otherwise this is the script's text for it.
    pub is_plain: bool,
}

/// A class with a decorator of Angular, or one that such a class can extend.
#[derive(Clone, Debug, Default)]
pub struct Class {
    pub name: String,
    pub base: Option<String>,
    pub range: Range<usize>,
    pub selector: Option<Written>,
    pub pipe: Option<Written>,
    pub members: Vec<Member>,
    /// Where the names of all members start.
    pub names: Vec<usize>,
    /// The file in `templateUrl`.
    pub template: Option<String>,
    /// The names in `viewChild('name')` and the like.
    pub view_queries: Vec<Written>,
    pub content_queries: Vec<Written>,
    /// The expressions in `host` of the decorator and in the arguments of `@HostListener()`.
    pub host: Vec<Expression>,
    /// The names in the lists `inputs` and `outputs` of the decorator, also of those in `hostDirectives`.
    pub listed: Vec<String>,
}

fn range(file: P<SourceFile>, node: P<SyntaxNode>) -> Range<usize> {
    let end = node.end().source_offset().unwrap_or_default() as usize;
    get_token_pos_of_node(node, file, false) as usize..end
}

/// The string, if it is written as it is read.
fn written(file: P<SourceFile>, node: P<SyntaxNode>) -> Option<Written> {
    let is_string = ast::is_string_literal_like(node);
    let start = range(file, node).start + usize::from(is_string);
    let text = node.text();
    file.text().get(start..)?.starts_with(text).then(|| Written { text: text.to_string(), start })
}

fn written_option(file: P<SourceFile>, options: P<SyntaxNode>, name: &str) -> Option<Written> {
    let value = option(options, name).filter(|&value| ast::is_string_literal_like(value))?;
    written(file, value)
}

fn expression(file: P<SourceFile>, node: P<SyntaxNode>) -> Expression {
    let plain = ast::is_string_literal_like(node).then(|| written(file, node)).flatten();
    let is_plain = plain.is_some();
    let code = plain.unwrap_or_else(|| {
        let range = range(file, node);
        Written { text: file.text()[range.clone()].to_string(), start: range.start }
    });
    Expression { code, is_plain }
}

/// The values of `[name]` and `(name)` in `host`. Those of other names are only text.
fn host(file: P<SourceFile>, options: P<SyntaxNode>, found: &mut Vec<Expression>) {
    let Some(host) = option(options, "host") else {
        return;
    };
    if host.kind() != SyntaxKind::ObjectLiteralExpression {
        return;
    }
    for &property in host.properties() {
        match property.name().and_then(ast::try_get_text_of_property_name) {
            // `...base` and `[key]: value`: it is not known what they bind.
            None => found.push(expression(file, property)),
            Some(key)
                if key.starts_with(['[', '('])
                    && property.kind() == SyntaxKind::PropertyAssignment =>
            {
                found.extend(property.initializer().map(|value| expression(file, value)));
            }
            Some(_) => {}
        }
    }
}

fn strings(node: P<SyntaxNode>, found: &mut Vec<String>) {
    if ast::is_string_literal_like(node) {
        found.extend(node.text().split(':').map(|name| name.trim().to_string()));
    }
    node.for_each_child(&mut |child| {
        strings(child, found);
        false
    });
}

/// The names in `inputs` and `outputs`, at any depth.
fn listed(node: P<SyntaxNode>, found: &mut Vec<String>) {
    if node.kind() == SyntaxKind::PropertyAssignment
        && node.name().is_some_and(|name| {
            name.kind() == SyntaxKind::Identifier && matches!(name.text(), "inputs" | "outputs")
        })
    {
        strings(node, found);
        return;
    }
    node.for_each_child(&mut |child| {
        listed(child, found);
        false
    });
}

/// `input` of `input()` and `input.required()`, and whether it is the latter.
fn function(call: P<SyntaxNode>) -> Option<(&'static str, bool)> {
    let callee = call.expression()?;
    if callee.kind() == SyntaxKind::Identifier {
        return Some((callee.text(), false));
    }
    if callee.kind() != SyntaxKind::PropertyAccessExpression
        || callee.name().is_none_or(|name| name.text() != "required")
    {
        return None;
    }
    let object = callee.expression().filter(|object| object.kind() == SyntaxKind::Identifier)?;
    Some((object.text(), true))
}

fn read_member(file: P<SourceFile>, node: P<SyntaxNode>, class: &mut Class) {
    let Some(name) = node.name().filter(|name| name.kind() == SyntaxKind::Identifier) else {
        return;
    };
    let mut add = |alias: Option<Written>, is_input: bool, is_output: bool| {
        if let Some(name) = written(file, name) {
            class.members.push(Member { name, alias, is_input, is_output });
        }
    };
    let mut queries = Vec::new();
    let mut expressions = Vec::new();
    for (decorator, call) in node.modifier_nodes().iter().filter_map(|&node| decorator(node)) {
        let argument = call.arguments().first().copied();
        let string = argument.filter(|&own| ast::is_string_literal_like(own));
        let string = string.and_then(|own| written(file, own));
        match decorator {
            "Input" | "Output" => {
                let alias = string.or_else(|| written_option(file, argument?, "alias"));
                add(alias, decorator == "Input", decorator == "Output");
            }
            "ViewChild" | "ViewChildren" | "ContentChild" | "ContentChildren" => {
                queries.extend(string.map(|name| (decorator.starts_with("View"), name)));
            }
            "HostListener" => {
                let list = call.arguments().get(1).copied();
                let list = list.filter(|own| own.kind() == SyntaxKind::ArrayLiteralExpression);
                let elements = list.into_iter().flat_map(|list| list.elements());
                expressions.extend(elements.map(|&own| expression(file, own)));
            }
            _ => {}
        }
    }
    let initializer = (node.kind() == SyntaxKind::PropertyDeclaration)
        .then(|| node.initializer())
        .flatten()
        .filter(|value| value.kind() == SyntaxKind::CallExpression);
    if let Some(call) = initializer
        && let Some((function, is_required)) = function(call)
    {
        let arguments = call.arguments();
        let options = |at: usize| written_option(file, *arguments.get(at)?, "alias");
        let after_value = usize::from(!is_required);
        match function {
            "input" => add(options(after_value), true, false),
            "model" => add(options(after_value), true, true),
            "output" => add(options(0), false, true),
            "outputFromObservable" => add(options(1), false, true),
            "viewChild" | "viewChildren" | "contentChild" | "contentChildren" => {
                let name = arguments.first().filter(|&&own| ast::is_string_literal_like(own));
                let name = name.and_then(|&own| written(file, own));
                queries.extend(name.map(|name| (function.starts_with("view"), name)));
            }
            _ => {}
        }
    }
    class.host.extend(expressions);
    for (is_view, name) in queries {
        if is_view { &mut class.view_queries } else { &mut class.content_queries }.push(name);
    }
}

fn read_class(file: P<SourceFile>, node: P<SyntaxNode>) -> Class {
    let mut class = Class {
        name: node.name().map_or_else(String::new, |name| name.text().to_string()),
        base: ast::get_heritage_elements(node, SyntaxKind::ExtendsKeyword)
            .first()
            .map(|&element| ast::get_heritage_clause_element_name(element))
            .filter(|name| name.kind() == SyntaxKind::Identifier)
            .map(|name| name.text().to_string()),
        range: range(file, node),
        ..Default::default()
    };
    for (decorator, call) in node.modifier_nodes().iter().filter_map(|&node| decorator(node)) {
        let Some(&options) = call.arguments().first() else {
            continue;
        };
        match decorator {
            "Component" | "Directive" => {
                class.selector = written_option(file, options, "selector");
                class.template = string_option(options, "templateUrl").map(|url| {
                    let directory = tspath::get_directory_path(file.file_name());
                    tspath::resolve_path(&directory, &[url])
                });
                listed(options, &mut class.listed);
                host(file, options, &mut class.host);
            }
            "Pipe" => class.pipe = written_option(file, options, "name"),
            _ => {}
        }
    }
    for &member in node.members() {
        class.names.extend(member.name().map(|name| range(file, name).start));
        if member.kind() == SyntaxKind::Constructor {
            // `constructor(private name: string)` declares a member.
            let parameters = member.parameters().iter();
            let members = parameters.filter(|own| !own.modifier_nodes().is_empty());
            class.names.extend(members.filter_map(|own| Some(range(file, own.name()?).start)));
        }
        read_member(file, member, &mut class);
    }
    class
}

fn visit(file: P<SourceFile>, node: P<SyntaxNode>, classes: &mut Vec<Class>) {
    if ast::is_class_like(node) {
        classes.push(read_class(file, node));
    }
    // A test can declare one in a function.
    node.for_each_child(&mut |child| {
        visit(file, child, classes);
        false
    });
}

pub fn classes(file: P<SourceFile>) -> Vec<Class> {
    let mut classes = Vec::new();
    for &statement in file.statements().nodes() {
        visit(file, statement, &mut classes);
    }
    classes
}
