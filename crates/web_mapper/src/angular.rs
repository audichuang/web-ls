//! Angular templates, in files of their own or in the component's decorator.
//!
//! The generated module has a class that extends the component's, so that the template's expressions can be written as
//! uses of `this`, those of protected members included. The component of a template in a file of its own is the one that
//! names it in `templateUrl` (`angular_types`). If that is not a plain string, the names of Angular's style guide decide:
//! `user-list.html` belongs to `UserList` in `user-list.ts`, `user-list.component.html` to `UserListComponent` in
//! `user-list.component.ts`. Otherwise every expression has the type `any`.

mod pipe_bar;

use std::borrow::Cow;
use std::fmt::Write as _;
use std::ops::Range;

use tsrs_ast::{Kind as SyntaxKind, Node as SyntaxNode, SourceFile};
use tsrs_core::{P, ScriptKind, tspath};
use tsrs_scanner::get_token_pos_of_node;
use tsrs_spanmap::{Feature, Kind};

use crate::angular_selector;
use crate::angular_types::{self, HTML_ATTRIBUTES, any_element, interface, lookup, union};
use crate::code::{Code, Edit, Piece, Span};
use crate::expression::{camelize, capitalize, closers_with, is_identifier, quoted};
use crate::scope::free_names;
use crate::{Options, Output, with_syntax_tree};
pub use pipe_bar::is_before_pipe_name;
use web_syntax::script::angular_pattern_end;

const HELPERS: &str = "\
declare function $any(value: any): any;
declare function $safeNavigationMigration<T>(value: T): T;
declare function __VLS_truthy<T>(value: T): Exclude<T, false | 0 | \"\" | null | undefined>;
type __VLS_Event<K extends string> = K extends keyof HTMLElementEventMap ? HTMLElementEventMap[K] : any;
declare function __VLS_dom<K extends string>(tag: K): K extends keyof HTMLElementTagNameMap ? HTMLElementTagNameMap[K] : any;
declare function __VLS_each<T>(list: T): __VLS_Any<T> extends true ? any[] : NonNullable<T> extends Iterable<infer U> ? U[] : any[];
declare function __VLS_target<K extends keyof HTMLElementTagNameMap>(target: unknown): asserts target is typeof import(\"@angular/core\") extends { ɵassertType: any } ? HTMLElementTagNameMap[K] : unknown;
type __VLS_ClassOf<C> = C extends abstract new (...args: any) => infer I ? abstract new () => I : C;
type __VLS_Common = typeof import(\"@angular/common\");
type __VLS_Pipe<K extends string> = __VLS_Common extends { [P in K]: new (...args: any) => { transform: infer F } } ? F : any;
declare function __VLS_pipe_after<T>(): <R>(result: R) => __VLS_Any<T> extends true ? any : R;
";

/// Those that return what is in the value, which for `any` the checker takes for `unknown`.
const GENERIC_PIPES: [&str; 3] = ["async", "keyvalue", "slice"];

/// The pipes of `@angular/common` and their classes.
const PIPES: &[(&str, &str)] = &[
    ("async", "AsyncPipe"),
    ("currency", "CurrencyPipe"),
    ("date", "DatePipe"),
    ("i18nPlural", "I18nPluralPipe"),
    ("i18nSelect", "I18nSelectPipe"),
    ("json", "JsonPipe"),
    ("keyvalue", "KeyValuePipe"),
    ("lowercase", "LowerCasePipe"),
    ("number", "DecimalPipe"),
    ("percent", "PercentPipe"),
    ("slice", "SlicePipe"),
    ("titlecase", "TitleCasePipe"),
    ("uppercase", "UpperCasePipe"),
];

const VOID_ELEMENTS: [&str; 14] = [
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];

const BLOCKS: [&str; 13] = [
    "if",
    "else if",
    "else",
    "for",
    "empty",
    "switch",
    "case",
    "default",
    "defer",
    "placeholder",
    "loading",
    "error",
    "let",
];

/// Attributes of HTML besides `HTML_ATTRIBUTES` that say nothing about a directive if they have no brackets.
const MORE_ATTRIBUTES: [&str; 23] = [
    "accept",
    "background",
    "border",
    "color",
    "cols",
    "controls",
    "default",
    "kind",
    "loading",
    "loop",
    "media",
    "method",
    "muted",
    "rel",
    "rows",
    "scope",
    "span",
    "start",
    "step",
    "summary",
    "target",
    "width",
    "wrap",
];

/// Nesting beyond this is read as if it were flat.
const MAX_DEPTH: usize = 200;

pub fn generate(file_name: &str, source: &str, options: Options) -> Output {
    let base = &*tspath::get_base_file_name(file_name);
    let module = base.strip_suffix(".html").unwrap_or(base);
    let class = capitalize(&camelize(&module.replace('.', "-")));
    let interface = angular_types::template_interface(file_name);
    let mut code = format!("declare global {{ interface {interface} {{}} }}\n");
    // NodeNext ESM requires the runtime extension even in a type query.
    let module = quoted(&format!("./{module}.js"));
    let _ =
        write!(code, "type __VLS_Module = typeof import({module});\ndeclare const __VLS_Class: ");
    for owner in ["own", "other"] {
        let _ = write!(code, "{interface} extends {{ {owner}: infer C }} ? __VLS_ClassOf<C> : ");
    }
    code.push_str("string extends keyof __VLS_Module ? any : ");
    for name in [&class, &format!("{class}Component"), "default"] {
        let name = quoted(name);
        let _ = write!(code, "__VLS_Module extends {{ {name}: infer C }} ? __VLS_ClassOf<C> : ");
    }
    code.push_str("any;\n");
    translate(file_name, source, 0, false, options, |class| class.push(&code))
}

/// Translates the templates written in `@Component({ template: `...` })`. Each comes with the classes that it names:
/// another module could not import one that is not exported, or that is in a function.
pub fn inline(
    file: P<SourceFile>,
    options: Options,
) -> Vec<(Output, Vec<(String, P<SyntaxNode>)>)> {
    let source = file.text();
    if file.is_declaration_file()
        || file.file_name().strip_suffix(".ts").is_none()
        || memchr::memmem::find(source.as_bytes(), b"@Component").is_none()
    {
        return Vec::new();
    }
    let classes = angular_types::classes(file);
    let templates = inline_templates(file).into_iter();
    let translated = templates.map(|(class, template)| {
        let own = angular_types::own_classes(file, class, &classes);
        let output = translate(
            file.file_name(),
            &source[..template.end],
            template.start,
            !own.is_empty(),
            options,
            |code| {
                if !own.is_empty() {
                    angular_types::push_own(code, file, &own);
                }
                let parameters = class.type_parameters().len();
                let class = if parameters == 0 || options.has(Options::GENERICS) {
                    "__VLS_ClassOf<typeof __VLS_Component>".to_string()
                } else {
                    let parameters = vec!["any"; parameters].join(", ");
                    format!("abstract new () => __VLS_Component<{parameters}>")
                };
                code.push(&format!("declare const __VLS_Class: {class};\n"));
            },
        );
        let own = own.into_iter().enumerate();
        let mut names: Vec<_> = own.map(|(i, class)| (angular_types::own_name(i), class)).collect();
        names.push(("__VLS_Component".to_string(), class));
        (output, names)
    });
    translated.collect()
}

/// The classes with a template string that is translated, and where its text is.
pub fn inline_templates(file: P<SourceFile>) -> Vec<(P<SyntaxNode>, Range<usize>)> {
    let mut result = Vec::new();
    for class in angular_types::classes(file) {
        for template in class.modifier_nodes().iter().filter_map(|&node| template_of(node)) {
            if let Some(span) = plain_text(file, template) {
                result.push((class, span.start as usize..span.end as usize));
            }
        }
    }
    result
}

/// The text of a string. None with escapes, where it is not the source's, or for one that is still being written.
fn plain_text(file: P<SourceFile>, string: P<SyntaxNode>) -> Option<Span> {
    let source = file.text();
    let end = string.end().source_offset().unwrap_or_default() as usize - 1;
    let start = get_token_pos_of_node(string, file, false) as usize + 1;
    // Without its quote, the last byte is a part of the text.
    let text = source.get(start..end)?;
    let is_plain = !text.contains('\\') && source.as_bytes()[start - 1] == source.as_bytes()[end];
    is_plain.then(|| Span::new(start, end))
}

/// The string in `@Component({ template: "..." })`.
fn template_of(decorator: P<SyntaxNode>) -> Option<P<SyntaxNode>> {
    if decorator.kind() != SyntaxKind::Decorator {
        return None;
    }
    let call = decorator.as_decorator().expression;
    if call.kind() != SyntaxKind::CallExpression
        || call.expression().is_none_or(|callee| {
            callee.kind() != SyntaxKind::Identifier || callee.text() != "Component"
        })
    {
        return None;
    }
    let options = call.arguments().first()?;
    if options.kind() != SyntaxKind::ObjectLiteralExpression {
        return None;
    }
    options
        .properties()
        .iter()
        .filter(|property| {
            property.kind() == SyntaxKind::PropertyAssignment
                && property.name().is_some_and(|name| {
                    name.kind() == SyntaxKind::Identifier && name.text() == "template"
                })
        })
        .find_map(|property| property.initializer())
        .filter(|value| {
            matches!(
                value.kind(),
                SyntaxKind::StringLiteral | SyntaxKind::NoSubstitutionTemplateLiteral
            )
        })
}

/// Translates the template from `start` to the end of `source`. `declare` adds `__VLS_Class`, which is the component, and
/// what `has_own` is about (`angular_types::helpers`).
fn translate(
    file_name: &str,
    source: &str,
    start: usize,
    has_own: bool,
    options: Options,
    declare: impl FnOnce(&mut Code),
) -> Output {
    let nodes = Parser { source, pos: start, open: Vec::new() }.parse();
    let mut writer = Writer::new(source, options);
    writer.code.push(HELPERS);
    writer.code.push(angular_types::CLASS_HELPERS);
    writer.code.push(&angular_types::helpers(has_own));
    for (name, pipe) in PIPES {
        let _ =
            writeln!(writer.code.text, "declare const __VLS_pipe_{name}: __VLS_Pipe<\"{pipe}\">;");
    }
    let helpers = writer.code.text.len();
    declare(&mut writer.code);
    writer.code.push("abstract class Template extends __VLS_Class {\n__VLS_template() {\n");
    writer.view(&nodes);
    let shared = writer.shared.concat();
    writer.code.push(&format!("}}\n}}\n{shared}export {{}};\n"));
    let Writer { mut code, expressions, .. } = writer;

    let (edits, unchecked) =
        with_syntax_tree(file_name, &code.text, ".ts", ScriptKind::TS, |file| {
            let mut edits = Vec::new();
            let body = file
                .statements()
                .nodes()
                .iter()
                .filter(|statement| statement.kind() == SyntaxKind::ClassDeclaration)
                .find_map(|class| class.members().first().and_then(|member| member.body()));
            let Some(body) = body else {
                return (edits, Vec::new());
            };
            free_names(body, &mut |free| {
                let name = free.node.text();
                let end = free.node.end().source_offset().unwrap_or_default();
                let start = end - (name.len() as u32).min(end);
                let index = expressions.partition_point(|expression| expression.1 < end);
                let is_written = expressions.get(index).is_some_and(|e| e.0 <= start);
                if !is_written
                    || matches!(name, "undefined" | "$any" | "$event" | "$safeNavigationMigration")
                    || name.starts_with("__VLS_")
                {
                    return;
                }
                // What precedes the name also maps the cursor at its start. The space keeps that off `this`, which cannot
                // be renamed.
                let mut pieces = vec![Piece::Text(" ".to_string())];
                if free.is_shorthand {
                    pieces.push(Piece::Text(format!("{name}: ")));
                }
                match code.source_of(start, end) {
                    Some((span, features)) => {
                        // A problem with the whole expression starts here.
                        pieces.push(Piece::Source {
                            text: "this.".to_string(),
                            span: Span { start: span.start, end: span.start },
                            kind: Kind::ATOM,
                            features: Feature::None,
                        });
                        pieces.push(Piece::Source {
                            text: name.to_string(),
                            span,
                            kind: Kind::VERBATIM,
                            features,
                        });
                    }
                    None => pieces.push(Piece::Text(format!("this.{name}"))),
                }
                edits.push(Edit { start, end, pieces });
            });
            let is_typed = [
                Options::LITERALS,
                Options::FULL,
                Options::INPUTS,
                Options::OUTPUTS,
                Options::ELEMENTS,
            ]
            .into_iter()
            .all(|one| options.has(one));
            if is_typed && !source[start..].contains("?.") {
                return (edits, Vec::new());
            }
            let expressions = &expressions;
            let mut adapter = Adapter {
                file,
                options,
                code: &code,
                expressions,
                variables: Vec::new(),
                is_any_list: false,
                edits,
                unchecked: Vec::new(),
            };
            adapter.adapt(body, Use::Any);
            (adapter.edits, adapter.unchecked)
        });
    code.unchecked.extend(unchecked);
    Output {
        code: code.edited(edits).without_unused(helpers),
        extension: ".ts",
        is_checked: true,
        scripts: Vec::new(),
    }
}

/// Writes `a?.b`, arrays and objects as Angular does with these options.
///
/// It gives some expressions the type `any`, and so all that is made of them, like `[a].b.c`. Here that is the type of
/// the whole, for the code around it. Each part keeps its own, for the cursor: `((0 as any, (0 as any, [a])!.b)!.c as any)`.
/// A variable of such a value has its type, too, and each use of the variable is `any` again. Problems with what is in
/// such parentheses start in them, where no source is, and those with the names are left out.
struct Adapter<'a> {
    file: P<SourceFile>,
    options: Options,
    code: &'a Code,
    /// Where expressions are in the code.
    expressions: &'a [(u32, u32)],
    /// The variables in scope, and whether Angular gives them the type `any`.
    variables: Vec<(&'static str, bool)>,
    /// Whether it gives `any` to the list of the loop whose variable comes next.
    is_any_list: bool,
    edits: Vec<Edit>,
    unchecked: Vec<Range<u32>>,
}

/// What is there for an expression to which Angular gives the type `any`.
#[derive(Clone, Copy, PartialEq)]
enum Use {
    /// `any`, as the code around it is checked with that.
    Any,
    /// The type without the options, with problems that are not shown.
    Quiet,
    /// The same in an expression that is one of the others.
    Part,
}

/// Opens the parentheses of something whose problems are not shown.
const QUIET: &str = "(0 as any, ";

/// What goes around an argument so that it fits any parameter. The problems with what does not fit in an object, array or
/// function are at the parts of it, so those are `any`.
fn hidden(argument: &str) -> (&'static str, &'static str) {
    let is_deep = argument.trim_start_matches(|c: char| c == '(' || c.is_whitespace());
    if is_deep.starts_with(['{', '[']) || argument.contains("=>") {
        ("((", ") as any)")
    } else {
        (QUIET, ")")
    }
}

impl Adapter<'_> {
    fn adapt(&mut self, node: P<SyntaxNode>, usage: Use) {
        let scope = self.variables.len();
        // Of several at one place, that of the outer expression is the first to open and the last to close.
        let after = self.open(node, usage);
        node.for_each_child(&mut |child| {
            self.adapt(child, self.use_of(node, child, usage));
            false
        });
        self.edits.extend(after);
        match node.kind() {
            SyntaxKind::Block | SyntaxKind::ForOfStatement | SyntaxKind::ArrowFunction => {
                self.variables.truncate(scope);
            }
            SyntaxKind::VariableDeclaration | SyntaxKind::Parameter => {
                let name = node.name().filter(|name| name.kind() == SyntaxKind::Identifier);
                let name = name.map_or("", |name| name.text());
                let is_any = match node.initializer() {
                    _ if node.kind() == SyntaxKind::Parameter => {
                        // The type of `$event` says that this is for the cursor.
                        name == "$event"
                            && self
                                .text(node)
                                .strip_prefix("$event: ")
                                .is_some_and(|event| event.starts_with("__VLS_AnyEvent<"))
                    }
                    Some(value) => self.is_any(value),
                    None => self.is_any_list,
                };
                self.variables.push((name, is_any));
            }
            _ => {}
        }
    }

    /// Adds what goes before the parts of an expression, and returns what goes after them. Not a part of `adapt`, as
    /// expressions can be deep.
    fn open(&mut self, node: P<SyntaxNode>, usage: Use) -> Vec<Edit> {
        if node.kind() == SyntaxKind::ForOfStatement {
            self.is_any_list = self.is_any(node.as_for_in_or_of_statement().expression);
        }
        let (start, end) = self.range(node);
        if !(is_pipe(node) || self.is_written(start) && self.is_written(end)) {
            return Vec::new();
        }
        let (is_safe, is_chain) =
            (self.options.has(Options::SAFE_NAVIGATION), self.options.has(Options::CHAINS));
        let value = question_of(node).and_then(|_| node.expression());
        let quiet = object_of(node).filter(|&object| self.is_any_object(node, object));
        // `a?.b()` calls `b` only if there is one.
        let callee = Some(node)
            .filter(|node| is_safe && value.is_none() && node.kind() == SyntaxKind::CallExpression)
            .and_then(|node| node.expression())
            .filter(|callee| callee.kind() != SyntaxKind::CallExpression)
            .filter(|&callee| question_of(callee).is_some());
        let is_property = node.kind() == SyntaxKind::PropertyAccessExpression;
        let dot = if value.is_some() && is_property { "." } else { "" };
        // What goes around it, and what is there for `?.`, after the value and in its place.
        let mut around = match usage {
            // What these are made of has the type `any`, see `use_of`, and still tells more about other names.
            Use::Any
                if matches!(
                    node.kind(),
                    SyntaxKind::BinaryExpression | SyntaxKind::ConditionalExpression
                ) =>
            {
                None
            }
            Use::Any if self.is_any(node) => Some(("(", " as any)")),
            Use::Quiet if self.is_any(node) => Some((QUIET, ")")),
            _ => None,
        };
        let mut operator = None;
        if quiet.is_some() {
            operator = Some((")!", dot));
        } else if is_safe && (value.is_some() || callee.is_some()) {
            if is_chain {
                operator = callee.map(|_| ("", "?."));
                around = (!self.options.has(Options::WHOLE_CHAINS)).then_some(("(", ")"));
            } else {
                around = Some(("((0 as any) ? ", " : undefined)"));
                operator = Some(("!", dot));
            }
        } else if value.is_some() {
            operator = Some(("!", dot));
        }

        // The name of its parameter is before it, other than in calls that only the generated code has.
        let is_argument = node.parent().is_some_and(|call| {
            call.kind() == SyntaxKind::CallExpression
                && call.expression() != Some(node)
                && self.is_written(self.range(call).0)
        });
        let insert = |at: u32, text: &str| Edit {
            start: at,
            end: at,
            pieces: vec![Piece::Text(text.to_string())],
        };
        // A problem with the whole expression starts and ends at what is around it.
        let mark = |at: u32, text: &str, source: Option<u32>, features: Feature| {
            let mut edit = insert(at, text);
            if let Some(at) = source {
                edit.pieces = vec![Piece::Source {
                    text: text.to_string(),
                    span: Span { start: at, end: at },
                    kind: Kind::ATOM,
                    features,
                }];
            }
            edit
        };
        let mut after = Vec::new();
        // Without the option nothing looks at the types in the object.
        if node.kind() == SyntaxKind::ShorthandPropertyAssignment
            && self.options.has(Options::LITERALS)
            && let Some(name) = node.name().filter(|&name| self.is_any(name))
        {
            let text = name.text();
            let value = match self.code.source_of(start, end) {
                Some((span, features)) => {
                    Piece::Source { text: text.to_string(), span, kind: Kind::VERBATIM, features }
                }
                None => Piece::Text(text.to_string()),
            };
            let key = match self.code.source_of(start, end) {
                Some((span, _)) => Piece::Source {
                    text: text.to_string(),
                    span,
                    kind: Kind::ATOM,
                    features: Feature::None,
                },
                None => Piece::Text(text.to_string()),
            };
            let (colon, closing) =
                (Piece::Text(": (".to_string()), Piece::Text(" as any)".to_string()));
            let pieces = vec![key, colon, value, closing];
            self.edits.push(Edit { start, end, pieces });
        }
        if let Some((opening, _)) = around {
            // The call of a pipe starts with `QUIET`, which has no source.
            let at = if is_pipe(node) { start + QUIET.len() as u32 } else { start };
            let source = self.code.edge_of(at, at + 1).map(|span| span.start);
            let features = if is_argument { Feature::InlayHints } else { Feature::None };
            self.edits.push(mark(start, opening, source, features));
        }
        if let Some(object) = quiet {
            self.edits.push(insert(self.range(object).0, QUIET));
            if let Some(name) = node.name().filter(|_| is_property) {
                let (start, end) = self.range(name);
                self.unchecked.push(start..end);
            }
            // shortcut: what can be no key at all (2538) is a problem for `any`, too, but not shown, until the checker can
            // leave out only the others.
            let key = (node.kind() == SyntaxKind::ElementAccessExpression)
                .then(|| node.as_element_access_expression().argument_expression);
            let arguments =
                if node.kind() == SyntaxKind::CallExpression { node.arguments() } else { &[] };
            for &given in key.iter().chain(arguments) {
                let (start, end) = self.range(given);
                if tsrs_ast::is_string_literal_like(given) {
                    // Completion needs to see what it is for.
                    self.unchecked.push(start..end);
                } else if given.kind() == SyntaxKind::SpreadElement {
                    // That there can be too many is a problem of the call, which is at the dots.
                    self.unchecked.push(start..start + 3);
                } else if start < end {
                    let (opening, closing) =
                        hidden(&self.file.text()[start as usize..end as usize]);
                    let mut edit = insert(start, opening);
                    // A key has no name.
                    if let Some(span) =
                        self.code.edge_of(start, start + 1).filter(|_| key.is_none())
                    {
                        let text = opening.to_string();
                        edit.pieces = vec![Piece::Argument { text, at: span.start }];
                    }
                    self.edits.push(edit);
                    after.push(insert(end, closing));
                }
            }
        }
        if let (Some((mark, text)), Some(value)) = (operator, quiet.or(value).or(callee)) {
            // There can be a new line before `?.`, but not before `!`.
            let at = self.range(value).1;
            after.push(insert(at, mark));
            let (start, end) = question_of(node).map_or((at, at), |token| self.range(token));
            let text = text.to_string();
            // The cursor after it is in what follows. In it, it is still among the arguments of a call.
            let piece = match self.code.source_of(start, end).filter(|_| start < end) {
                Some((span, features)) => Piece::Source {
                    text,
                    span,
                    kind: Kind::ATOM,
                    features: features & Feature::SignatureHelp,
                },
                None => Piece::Text(text),
            };
            after.push(Edit { start, end, pieces: vec![piece] });
        }
        if let Some((_, closing)) = around {
            let source = self.code.edge_of(end - 1, end).map(|span| span.end);
            after.push(mark(end, closing, source, Feature::None));
        }
        after
    }

    fn text(&self, node: P<SyntaxNode>) -> &'static str {
        let (start, end) = self.range(node);
        &self.file.text()[start as usize..end as usize]
    }

    fn range(&self, node: P<SyntaxNode>) -> (u32, u32) {
        let start = get_token_pos_of_node(node, self.file, false);
        (start, node.end().source_offset().unwrap_or_default())
    }

    fn is_written(&self, at: u32) -> bool {
        let index = self.expressions.partition_point(|expression| expression.1 < at);
        self.expressions.get(index).is_some_and(|expression| expression.0 <= at)
    }

    /// Whether Angular gives an expression the type `any` because of the options.
    fn is_any(&self, mut node: P<SyntaxNode>) -> bool {
        loop {
            node = match node.kind() {
                SyntaxKind::ArrayLiteralExpression | SyntaxKind::ObjectLiteralExpression => {
                    return !self.options.has(Options::LITERALS);
                }
                SyntaxKind::Identifier => {
                    let mut variables = self.variables.iter().rev();
                    return variables.find(|one| one.0 == node.text()).is_some_and(|one| one.1);
                }
                _ if is_comma(node) => return true,
                // They have the items of the list, and the value without what is false.
                SyntaxKind::CallExpression
                    if is_call_of(node, "__VLS_each") || is_call_of(node, "__VLS_truthy") =>
                {
                    match node.arguments().first() {
                        Some(&list) => list,
                        None => return false,
                    }
                }
                // One that still needs its name stays as it is, for completion. It is a mistake anyway.
                SyntaxKind::PropertyAccessExpression if !has_name(node) => return false,
                _ if is_pipe(node) => return !self.options.has(Options::FULL),
                _ if question_of(node).is_some() && !self.options.has(Options::SAFE_NAVIGATION) => {
                    return true;
                }
                SyntaxKind::ConditionalExpression => {
                    let node = node.as_conditional_expression();
                    return self.is_any(node.when_true) || self.is_any(node.when_false);
                }
                // The right side of `??` and `||` can be one that is never used, which only the checker knows. In the
                // `list || []` of a loop, the cursor needs the items more than the mistakes with them are missed.
                SyntaxKind::BinaryExpression => match values_of(node) {
                    [Some(_), Some(value)]
                        if value.kind() == SyntaxKind::ArrayLiteralExpression
                            && value.elements().is_empty()
                            && !self.options.has(Options::LITERALS)
                            && is_list_of_loop(node) =>
                    {
                        return true;
                    }
                    [Some(value), _] | [None, Some(value)] => value,
                    [None, None] => return false,
                },
                SyntaxKind::PropertyAccessExpression
                | SyntaxKind::ElementAccessExpression
                | SyntaxKind::CallExpression
                | SyntaxKind::ParenthesizedExpression
                | SyntaxKind::NonNullExpression => match node.expression() {
                    Some(inner) => inner,
                    None => return false,
                },
                _ => return false,
            }
        }
    }

    /// The same for what a name, key or arguments are for.
    fn is_any_object(&self, node: P<SyntaxNode>, object: P<SyntaxNode>) -> bool {
        self.is_any(object)
            || question_of(node).is_some()
                && !self.options.has(Options::SAFE_NAVIGATION)
                && is_any_in_safe_navigation(object)
    }

    fn use_of(&self, node: P<SyntaxNode>, child: P<SyntaxNode>, usage: Use) -> Use {
        // What was not written is generated code around it, and has nothing around itself.
        let (start, end) = self.range(node);
        let is_around = !(self.is_written(start) && self.is_written(end));
        let inside = if is_around { usage } else { Use::Part };
        match node.kind() {
            SyntaxKind::PropertyAccessExpression
            | SyntaxKind::ShorthandPropertyAssignment
            | SyntaxKind::Parameter => Use::Part,
            // Types are only for the cursor if Angular does not check inputs.
            SyntaxKind::PropertyAssignment
                if node.name() == Some(child)
                    || is_around && !self.options.has(Options::INPUTS) =>
            {
                Use::Part
            }
            SyntaxKind::VariableDeclaration if node.name() == Some(child) => Use::Part,
            SyntaxKind::VariableDeclaration | SyntaxKind::ForOfStatement => Use::Quiet,
            // Both take anything. The second says which type the value should have.
            SyntaxKind::CallExpression
                if is_call_of(node, "__VLS_each") || is_call_of(node, "__VLS_suggest") =>
            {
                Use::Quiet
            }
            SyntaxKind::ElementAccessExpression | SyntaxKind::CallExpression => {
                let is_part = is_pipe(node)
                    || object_of(node)
                        .is_some_and(|object| object == child || self.is_any_object(node, object));
                if is_part { Use::Part } else { Use::Any }
            }
            SyntaxKind::ParenthesizedExpression | SyntaxKind::NonNullExpression
                if is_around || self.is_any(node) =>
            {
                inside
            }
            SyntaxKind::ArrayLiteralExpression | SyntaxKind::ObjectLiteralExpression
                if !is_around && self.is_any(node) =>
            {
                Use::Quiet
            }
            SyntaxKind::PropertyAssignment if usage == Use::Quiet => Use::Quiet,
            // Only generated code has a `,`.
            SyntaxKind::BinaryExpression if is_comma(node) => Use::Part,
            // A variable that is changed, which is a mistake.
            SyntaxKind::BinaryExpression
                if node.as_binary_expression().left == child
                    && child.kind() == SyntaxKind::Identifier
                    && tsrs_ast::is_assignment_operator(
                        node.as_binary_expression().operator_token.kind(),
                    ) =>
            {
                Use::Part
            }
            SyntaxKind::PrefixUnaryExpression
                if matches!(
                    node.as_prefix_unary_expression().operator,
                    SyntaxKind::PlusPlusToken | SyntaxKind::MinusMinusToken
                ) && child.kind() == SyntaxKind::Identifier =>
            {
                Use::Part
            }
            SyntaxKind::PostfixUnaryExpression if child.kind() == SyntaxKind::Identifier => {
                Use::Part
            }
            SyntaxKind::BinaryExpression | SyntaxKind::ConditionalExpression
                if usage != Use::Any
                    && values_of(node).contains(&Some(child))
                    && (is_around || self.is_any(node)) =>
            {
                inside
            }
            _ => Use::Any,
        }
    }
}

/// What the name, key or arguments of an expression are for.
fn object_of(node: P<SyntaxNode>) -> Option<P<SyntaxNode>> {
    let is_access = matches!(
        node.kind(),
        SyntaxKind::PropertyAccessExpression
            | SyntaxKind::ElementAccessExpression
            | SyntaxKind::CallExpression
    );
    if is_access && !is_pipe(node) { node.expression() } else { None }
}

fn is_comma(node: P<SyntaxNode>) -> bool {
    node.kind() == SyntaxKind::BinaryExpression
        && node.as_binary_expression().operator_token.kind() == SyntaxKind::CommaToken
}

/// Whether it is the call of a function in the generated code.
fn is_call_of(node: P<SyntaxNode>, function: &str) -> bool {
    node.kind() == SyntaxKind::CallExpression
        && node.expression().is_some_and(|callee| {
            callee.kind() == SyntaxKind::Identifier && callee.text() == function
        })
}

/// Whether it is the call of a pipe that is not checked (`Writer::piped`).
fn is_pipe(node: P<SyntaxNode>) -> bool {
    let inside =
        |node: P<SyntaxNode>, kind| (node.kind() == kind).then(|| node.expression()).flatten();
    inside(node, SyntaxKind::CallExpression)
        .and_then(|callee| inside(callee, SyntaxKind::NonNullExpression))
        .and_then(|callee| inside(callee, SyntaxKind::ParenthesizedExpression))
        .is_some_and(is_comma)
}

/// Whether it is what `@for` or `*ngFor` goes through.
fn is_list_of_loop(node: P<SyntaxNode>) -> bool {
    let mut parent = node.parent();
    while let Some(node) = parent {
        match node.kind() {
            SyntaxKind::ParenthesizedExpression => parent = node.parent(),
            SyntaxKind::VariableDeclaration => {
                return node.name().is_some_and(|name| name.text() == "__VLS_list");
            }
            _ => return is_call_of(node, "__VLS_each"),
        }
    }
    false
}

/// What `a ?? b`, `a || b`, `a && b` and `c ? a : b` can be.
fn values_of(node: P<SyntaxNode>) -> [Option<P<SyntaxNode>>; 2] {
    if node.kind() == SyntaxKind::ConditionalExpression {
        let node = node.as_conditional_expression();
        return [Some(node.when_true), Some(node.when_false)];
    }
    let node = node.as_binary_expression();
    let right = Some(node.right.get());
    match node.operator_token.kind() {
        SyntaxKind::QuestionQuestionToken | SyntaxKind::BarBarToken => [Some(node.left), right],
        SyntaxKind::AmpersandAmpersandToken => [None, right],
        _ => [None, None],
    }
}

fn has_name(node: P<SyntaxNode>) -> bool {
    node.name().is_some_and(|name| !name.text().is_empty())
}

/// The `?.` right before the name, key or arguments of the expression.
fn question_of(node: P<SyntaxNode>) -> Option<P<SyntaxNode>> {
    match node.kind() {
        // One that still needs its name stays as it is, for completion. It is a mistake anyway.
        SyntaxKind::PropertyAccessExpression if !has_name(node) => None,
        SyntaxKind::PropertyAccessExpression
        | SyntaxKind::ElementAccessExpression
        | SyntaxKind::CallExpression => node.question_dot_token(),
        _ => None,
    }
}

/// Whether `value?.name` is also `any` without a look at `name`, like in Angular's `VeSafeLhsInferenceBugDetector`.
fn is_any_in_safe_navigation(value: P<SyntaxNode>) -> bool {
    match value.kind() {
        SyntaxKind::CallExpression => value.question_dot_token().is_none(),
        SyntaxKind::ArrayLiteralExpression | SyntaxKind::ObjectLiteralExpression => true,
        SyntaxKind::ParenthesizedExpression
        | SyntaxKind::NonNullExpression
        | SyntaxKind::PrefixUnaryExpression
        | SyntaxKind::TypeOfExpression
        | SyntaxKind::VoidExpression
        | SyntaxKind::BinaryExpression
        | SyntaxKind::ConditionalExpression => {
            value.for_each_child(&mut |child| is_any_in_safe_navigation(child))
        }
        _ => false,
    }
}

struct Element {
    tag: Span,
    /// Names, and values without their quotes.
    attributes: Vec<(Span, Option<Span>)>,
    children: Vec<Node>,
}

enum Node {
    Element(Element),
    Interpolation(Span),
    /// `@name (parameters) { ... }`
    Block {
        name: &'static str,
        parameters: Option<Span>,
        children: Vec<Node>,
    },
}

struct Parser<'a> {
    source: &'a str,
    pos: usize,
    /// The elements around the position, and `{` for blocks.
    open: Vec<&'a str>,
}

impl<'a> Parser<'a> {
    fn parse(mut self) -> Vec<Node> {
        let mut result = Vec::new();
        while self.pos < self.source.len() {
            self.nodes(&mut result);
            // What stopped it has nothing to close here.
            if self.pos < self.source.len() {
                self.pos += 1;
            }
        }
        result
    }

    fn rest(&self) -> &'a str {
        &self.source[self.pos..]
    }

    fn find(&self, needle: &str) -> usize {
        self.rest().find(needle).map_or(self.source.len(), |found| self.pos + found)
    }

    fn children(&mut self, name: &'a str) -> Vec<Node> {
        let mut result = Vec::new();
        if self.open.len() < MAX_DEPTH {
            self.open.push(name);
            self.nodes(&mut result);
            self.open.pop();
        }
        result
    }

    fn nodes(&mut self, result: &mut Vec<Node>) {
        while self.pos < self.source.len() {
            self.pos =
                self.rest().find(['<', '{', '}', '@']).map_or(self.source.len(), |n| self.pos + n);
            let rest = self.rest();
            if rest.starts_with("<!--") {
                self.pos = (self.find("-->") + 3).min(self.source.len());
            } else if let Some(after) = rest.strip_prefix("</") {
                let length = after.find(is_tag_end).unwrap_or(after.len());
                if self.open.contains(&&after[..length]) {
                    return;
                }
                self.pos = (self.find(">") + 1).min(self.source.len());
            } else if rest.starts_with("{{") {
                let start = self.pos + 2;
                let end = self.find("}}").max(start.min(self.source.len()));
                result.push(Node::Interpolation(Span::new(start.min(end), end)));
                self.pos = (end + 2).min(self.source.len());
            } else if rest.starts_with('{') {
                self.pos += 1;
                self.expansion(result);
            } else if rest.starts_with('}') && self.open.contains(&"{") {
                return;
            } else if rest[1.min(rest.len())..].starts_with(|c: char| c.is_ascii_alphabetic())
                && rest.starts_with('<')
            {
                self.pos += 1;
                let element = self.element();
                result.push(Node::Element(element));
            } else if rest.starts_with('@') {
                self.pos += 1;
                self.block(result);
            } else if !rest.is_empty() {
                self.pos += 1;
            }
        }
    }

    /// Those in the value of an attribute.
    fn interpolations(&self, value: Span, result: &mut Vec<Node>) {
        let end = value.end as usize;
        let mut pos = value.start as usize;
        while let Some(found) = self.source[pos..end].find("{{") {
            let start = pos + found + 2;
            let close = self.source[start..end].find("}}").map_or(end, |n| start + n);
            result.push(Node::Interpolation(Span::new(start, close)));
            pos = (close + 2).min(end);
        }
    }

    /// `{value, plural, =1 {one} other {{{ value }} of them}}`, after the first brace. Its braces are not those of blocks.
    /// Angular checks no more of the cases than their interpolations. Other text stays where it is.
    fn expansion(&mut self, result: &mut Vec<Node>) {
        let mut parts = self.rest().splitn(3, ',');
        let (Some(value), Some(kind), Some(_)) = (parts.next(), parts.next(), parts.next()) else {
            return;
        };
        if value.contains(['{', '}', '<'])
            || !matches!(kind.trim(), "plural" | "select" | "selectordinal")
        {
            return;
        }
        result.push(Node::Interpolation(Span::new(self.pos, self.pos + value.len())));
        self.pos += value.len() + kind.len() + 2;
        let mut depth = 1;
        while depth > 0 && self.pos < self.source.len() {
            self.pos =
                self.rest().find(['{', '}', '<']).map_or(self.source.len(), |n| self.pos + n);
            // The brace of a case can be right before an interpolation.
            if depth > 1 && self.rest().starts_with("{{") {
                let start = self.pos + 2;
                let end = self.find("}}").max(start);
                result.push(Node::Interpolation(Span::new(start, end)));
                self.pos = (end + 2).min(self.source.len());
            } else if self.rest().starts_with('{') {
                self.pos += 1;
                if depth > 1 {
                    self.expansion(result);
                } else {
                    depth += 1;
                }
            } else if self.rest().starts_with("<!--") {
                self.pos = (self.find("-->") + 3).min(self.source.len());
            } else if self.rest().starts_with('<') {
                self.pos += 1;
                if self.rest().starts_with(|c: char| c.is_ascii_alphabetic()) {
                    self.pos += self.rest().find(is_tag_end).unwrap_or(self.rest().len());
                    let mut attributes = Vec::new();
                    self.attributes(&mut attributes);
                    for value in attributes.into_iter().filter_map(|(_, value)| value) {
                        self.interpolations(value, result);
                    }
                }
            } else if !self.rest().is_empty() {
                self.pos += 1;
                depth -= 1;
            }
        }
    }

    fn skip_whitespace(&mut self) {
        self.pos += self.rest().len() - self.rest().trim_start().len();
    }

    fn block(&mut self, result: &mut Vec<Node>) {
        let rest = self.rest();
        let Some(name) = block_name(rest) else {
            return;
        };
        let start = self.pos;
        self.pos += name.len();
        if name == "let" {
            // `@let name = expression;`
            let end = self.find(";");
            result.push(Node::Block {
                name,
                parameters: Some(Span::new(self.pos, end)),
                children: Vec::new(),
            });
            self.pos = end;
            return;
        }
        self.skip_whitespace();
        let mut parameters = None;
        if self.rest().starts_with('(') {
            let from = self.pos + 1;
            let end = closing_parenthesis(self.source, from);
            parameters = Some(Span::new(from, end));
            self.pos = (end + 1).min(self.source.len());
            self.skip_whitespace();
        }
        if !self.rest().starts_with('{') {
            // Text that looks like one, or one still being written.
            if parameters.is_none() {
                self.pos = start;
                return;
            }
            result.push(Node::Block { name, parameters, children: Vec::new() });
            return;
        }
        self.pos += 1;
        let children = self.children("{");
        if self.rest().starts_with('}') {
            self.pos += 1;
        }
        result.push(Node::Block { name, parameters, children });
    }

    fn element(&mut self) -> Element {
        let start = self.pos;
        let length = self.rest().find(is_tag_end).unwrap_or(self.rest().len());
        let tag = Span::new(start, start + length);
        let name = tag.text(self.source);
        self.pos += length;
        let mut attributes = Vec::new();
        let is_closed = self.attributes(&mut attributes);
        let mut element = Element { tag, attributes, children: Vec::new() };
        if is_closed || VOID_ELEMENTS.contains(&name) {
            return element;
        }
        if matches!(name, "script" | "style" | "textarea") {
            self.pos = self.find(&format!("</{name}"));
        } else {
            element.children = self.children(name);
        }
        let is_own = self
            .rest()
            .strip_prefix("</")
            .and_then(|rest| rest.strip_prefix(name))
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(is_tag_end));
        // Another closing tag ends this element, too, and is left for the one it names.
        if is_own {
            self.pos = (self.find(">") + 1).min(self.source.len());
        }
        element
    }

    fn attributes(&mut self, result: &mut Vec<(Span, Option<Span>)>) -> bool {
        loop {
            self.skip_whitespace();
            let rest = self.rest();
            if rest.starts_with("/>") {
                self.pos += 2;
                return true;
            }
            if rest.starts_with('>') {
                self.pos += 1;
                return false;
            }
            if rest.is_empty() || rest.starts_with('<') {
                return false;
            }
            let length = rest
                .find(|c: char| c.is_whitespace() || matches!(c, '=' | '>' | '<'))
                .unwrap_or(rest.len());
            let is_closing = rest[..length].ends_with('/') && rest[length..].starts_with('>');
            let length = length - usize::from(is_closing);
            if length == 0 {
                self.pos += 1;
                continue;
            }
            let name = Span::new(self.pos, self.pos + length);
            self.pos += length;
            let after_name = self.pos;
            self.skip_whitespace();
            if !self.rest().starts_with('=') {
                self.pos = after_name;
                result.push((name, None));
                continue;
            }
            self.pos += 1;
            self.skip_whitespace();
            let rest = self.rest();
            let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\''));
            let value = if let Some(quote) = quote {
                let start = self.pos + 1;
                let end = rest[1..].find(quote).map_or(self.source.len(), |n| start + n);
                self.pos = (end + 1).min(self.source.len());
                Span::new(start, end)
            } else {
                let length =
                    rest.find(|c: char| c.is_whitespace() || c == '>').unwrap_or(rest.len());
                let is_closing = rest[..length].ends_with('/') && rest[length..].starts_with('>');
                let length = length - usize::from(is_closing);
                let start = self.pos;
                self.pos += length;
                Span::new(start, self.pos)
            };
            result.push((name, Some(value)));
        }
    }
}

/// The name of the block that the text after `@` starts.
fn block_name(text: &str) -> Option<&'static str> {
    // Longer names first: `else if` starts with `else`.
    BLOCKS.iter().copied().find(|name| {
        text.strip_prefix(name).is_some_and(|rest| !rest.starts_with(|c: char| c.is_alphanumeric()))
    })
}

fn is_tag_end(c: char) -> bool {
    c.is_whitespace() || matches!(c, '>' | '/' | '<')
}

/// Where the parenthesis that `from` is in closes.
fn closing_parenthesis(source: &str, from: usize) -> usize {
    let mut pos = from;
    let mut depth = 0_i32;
    let bytes = source.as_bytes();
    while pos < bytes.len() {
        match bytes[pos] {
            b'(' => depth += 1,
            b')' if depth == 0 => return pos,
            b')' => depth -= 1,
            quote @ (b'"' | b'\'' | b'`') => {
                match memchr::memchr2(quote, b'\n', &bytes[pos + 1..]) {
                    Some(length) if bytes[pos + 1 + length] == quote => pos += length + 1,
                    _ => {}
                }
            }
            _ => {}
        }
        pos += 1;
    }
    source.len()
}

/// What an input is given, to infer the type parameters of its class.
enum Given {
    Code(String),
    /// The name of another component or directive.
    Untyped,
}

struct Writer<'a> {
    source: &'a str,
    options: Options,
    code: Code,
    /// Generated ranges to look for names of the component in.
    expressions: Vec<(u32, u32)>,
    /// The conditions around the position, as statements that leave a function if they do not hold, and how many names
    /// were declared before them.
    guards: Vec<(String, usize)>,
    /// The names that the blocks around the position declare.
    declared: Vec<&'a str>,
    /// The names of components and directives, `#name`, whose class is not known here.
    untyped: Vec<&'a str>,
    /// Variables around the position with names that TypeScript does not allow. They get a prefix.
    reserved: Vec<Span>,
    /// Declarations for after the class.
    shared: Vec<String>,
}

impl<'a> Writer<'a> {
    fn new(source: &'a str, options: Options) -> Self {
        Writer {
            source,
            options,
            code: Code::default(),
            expressions: Vec::new(),
            guards: Vec::new(),
            declared: Vec::new(),
            untyped: Vec::new(),
            reserved: Vec::new(),
            shared: Vec::new(),
        }
    }

    /// Writes `const name`.
    fn declare(&mut self, name: Span) {
        self.code.push("const ");
        let text = name.text(self.source);
        if KEYWORDS.contains(&text) || STRICT_KEYWORDS.contains(&text) {
            self.code.mapped(&format!("__VLS_{text}"), name, Kind::ALIAS, Feature::All);
            self.reserved.push(name);
        } else if OPERATORS.contains(&text) {
            self.code.mapped(&format!("__VLS_{text}"), name, Kind::ALIAS, Feature::All);
        } else {
            self.code.copy(self.source, name, Feature::All);
        }
        self.declared.push(text);
    }

    /// Where names in an expression need a prefix, and which: variables, or members of the component.
    fn prefixes(&self, text: &str) -> Vec<(usize, &'static str)> {
        let is_variable =
            |word: &str| self.reserved.iter().any(|name| name.text(self.source) == word);
        let names = keyword_names(text, |word| KEYWORDS.contains(&word) || is_variable(word));
        let names = names
            .into_iter()
            .map(|(at, word)| (at, if is_variable(word) { "__VLS_" } else { "this." }));
        names.collect()
    }

    fn copy(&mut self, span: Span) {
        let start = self.code.len();
        let mut from = span.start as usize;
        for (name, prefix) in self.prefixes(span.text(self.source)) {
            let at = span.start as usize + name;
            self.code.copy(self.source, Span::new(from, at), Feature::All);
            from = at;
            if prefix == "this." {
                // A problem with the whole name starts here.
                self.code.mapped(prefix, Span::new(at, at), Kind::ATOM, Feature::None);
            } else {
                from += self.source[at..].find(|c| !is_word(c)).unwrap_or(self.source.len() - at);
                let name = Span::new(at, from);
                let text = format!("{prefix}{}", name.text(self.source));
                self.code.mapped(&text, name, Kind::ALIAS, Feature::All);
            }
        }
        self.code.copy(self.source, Span::new(from, span.end as usize), Feature::All);
        self.expressions.push((start, self.code.len()));
    }

    /// Writes `(expression)`. One that would break the code around it is left out.
    fn expression(&mut self, span: Span) {
        self.code.push("(");
        self.content(span);
        self.end(span, ")");
    }

    /// Closes what an expression is in. One that ends too early has its problem here.
    fn end(&mut self, expression: Span, closing: &str) {
        let end = Span { start: expression.end, end: expression.end };
        self.code.mapped(closing, end, Kind::ATOM, Feature::None);
    }

    fn statement(&mut self, span: Span) {
        self.expression(span);
        self.code.push(";\n");
    }

    fn content(&mut self, span: Span) {
        self.content_with(span, true);
    }

    /// In handlers and `track` Angular has no pipes: a `|` stays what it is, which is an error, too.
    fn content_with(&mut self, span: Span, has_pipes: bool) {
        let text = span.text(self.source);
        match closers_with(text, angular_pattern_end) {
            None => self.code.push("undefined"),
            Some(_) if text.trim().is_empty() => {
                // Completion needs something to complete: a member of the component.
                self.code.push("this.");
                self.code.copy(self.source, span, Feature::All);
            }
            Some(closers) => {
                if closers.is_empty() && has_pipes {
                    self.piped(&pipes_of(self.source, span));
                } else {
                    self.copy(span);
                }
                self.code.push("\n");
                self.code.push(&closers);
            }
        }
    }

    /// Copies an expression. `value | name: argument` in it calls the pipe's function.
    fn piped(&mut self, expression: &Expression) {
        let mut from = expression.span.start;
        for pipe in &expression.pipes {
            if from < pipe.span.start {
                self.copy(Span { start: from, end: pipe.span.start });
            }
            from = pipe.span.end;
            let name = pipe.name.text(self.source);
            // A problem with what the pipe returns is one with the whole of it.
            let whole = pipe.span.trimmed(self.source);
            let start = Span { start: whole.start, end: whole.start };
            let end = Span { start: whole.end, end: whole.end };
            // Keeps the cursor at the start of the value off the call.
            self.code.push(" ");
            let is_typed = self.options.has(Options::FULL);
            let after = pipe_before(self.source, pipe).filter(|_| is_typed);
            if let Some(name) = after {
                let helper = format!("__VLS_pipe_after<{}>()(", lookup("Pipe", name));
                self.code.mapped(&helper, start, Kind::ATOM, Feature::None);
                self.code.push(" ");
            }
            // One that is not checked has the type `any`, which `Adapter` gives it.
            self.code.push(if is_typed { "" } else { QUIET });
            if PIPES.iter().any(|(pipe, _)| *pipe == name) {
                self.code.mapped("__VLS_pipe_", start, Kind::ATOM, Feature::None);
                self.code.copy(self.source, pipe.name, Feature::Hover);
            } else {
                self.code.mapped("(", start, Kind::ATOM, Feature::None);
                let name = if is_identifier(name) { name } else { "" };
                let pipe_type = lookup("Pipe", name);
                self.code.push(&format!("{{}} as __VLS_Transform<{pipe_type}>"));
                self.code.mapped(")", pipe.name, Kind::ATOM, Feature::None);
            }
            self.code.push(if is_typed { "(" } else { ")!(" });
            for (i, given) in std::iter::once(&pipe.value).chain(&pipe.arguments).enumerate() {
                self.code.push(if i > 0 { ", " } else { "" });
                let (opening, closing) =
                    if is_typed { ("", "") } else { hidden(given.span.text(self.source)) };
                if i > 0 && !is_typed {
                    self.code.argument(opening, given.span.trimmed(self.source).start);
                } else {
                    self.code.push(opening);
                }
                self.piped(given);
                self.code.push(closing);
            }
            self.code.mapped(")", end, Kind::ATOM, Feature::None);
            if after.is_some() {
                self.code.mapped(")", end, Kind::ATOM, Feature::None);
            }
        }
        if from < expression.span.end || expression.pipes.is_empty() {
            self.copy(Span { start: from, end: expression.span.end });
        }
    }

    /// The code of a whole expression, to repeat it without a place in the source.
    fn repeated(&mut self, span: Span) -> Option<String> {
        let text = span.text(self.source);
        // A mistake would be shown again, where no source is: `user.` still needs a name.
        if text.trim().is_empty()
            || is_unfinished(text)
            || !closers_with(text, angular_pattern_end)?.is_empty()
        {
            return None;
        }
        let code = std::mem::take(&mut self.code);
        let count = self.expressions.len();
        self.piped(&pipes_of(self.source, span));
        self.expressions.truncate(count);
        Some(std::mem::replace(&mut self.code, code).text)
    }

    /// The parts of a block's parameters or a directive's value.
    fn statements_of(&self, span: Option<Span>) -> Vec<Span> {
        span.map_or_else(Vec::new, |span| split_top_level(self.source, span, b';'))
    }

    /// Notes that what was written since `start` is in a view, which Angular checks only with some options.
    fn end_view(&mut self, start: u32) {
        if !self.options.has(Options::FULL) {
            self.code.unchecked.push(start..self.code.len());
        }
    }

    /// Writes the contents of a view: an element's `#name` can be used anywhere in it.
    fn view(&mut self, nodes: &[Node]) {
        let count = self.untyped.len();
        self.references(nodes, &mut Vec::new());
        self.nodes(nodes);
        self.untyped.truncate(count);
    }

    /// Writes the value of an element's `#name`, after its declaration.
    fn reference(&mut self, name: &'a str, tag: &str, has_value: bool) {
        if has_value || tag.contains('-') {
            self.untyped.push(name);
        } else {
            let before = if self.options.has(Options::ELEMENTS) { "(" } else { QUIET };
            self.code.push(&format!(" = {before}__VLS_dom({}));\n", quoted(tag)));
            return;
        }
        self.code.push(" = {} as any;\n");
    }

    /// Declares the names of elements in a view, but for those in `seen`: the first one with a name has it.
    fn references(&mut self, nodes: &[Node], seen: &mut Vec<&'a str>) {
        for node in nodes {
            let Node::Element(element) = node else {
                continue;
            };
            let tag = element.tag.text(self.source);
            let is_own_view = tag == "ng-template"
                || element
                    .attributes
                    .iter()
                    .any(|(name, _)| name.text(self.source).starts_with('*'));
            let mut names = Vec::new();
            for &(name, value) in &element.attributes {
                let text = name.text(self.source);
                let variable = Span { start: name.start + 1, end: name.end };
                // Inside a view of its own the element's name is not visible here, unlike a template's.
                if !text.starts_with('#')
                    || !is_identifier(&text[1..])
                    || is_own_view && tag != "ng-template"
                {
                    continue;
                }
                // Twice in one element is a mistake.
                let is_twice = names.contains(&&text[1..]);
                names.push(&text[1..]);
                if seen.contains(&&text[1..]) && !is_twice {
                    continue;
                }
                self.declare(variable);
                self.reference(&text[1..], tag, value.is_some());
            }
            seen.extend(names);
            if !is_own_view {
                self.references(&element.children, seen);
            }
        }
    }

    fn nodes(&mut self, nodes: &[Node]) {
        // The conditions before an `@else`.
        let mut chain: Vec<String> = Vec::new();
        // Those that it is in, for the values with a name.
        let mut blocks = 0;
        for node in nodes {
            if !matches!(node, Node::Block { name: "else" | "else if", .. }) {
                self.code.push(&"}\n".repeat(std::mem::take(&mut blocks)));
            }
            match node {
                Node::Interpolation(span) => self.statement(*span),
                Node::Element(element) => self.element(element),
                Node::Block { name, parameters, children } => {
                    let reserved = self.reserved.len();
                    self.block(name, *parameters, children, &mut chain, &mut blocks);
                    if *name != "let" {
                        self.reserved.truncate(reserved);
                    }
                }
            }
        }
        self.code.push(&"}\n".repeat(blocks));
    }

    fn block(
        &mut self,
        name: &str,
        parameters: Option<Span>,
        children: &[Node],
        chain: &mut Vec<String>,
        blocks: &mut usize,
    ) {
        let declared = self.declared.len();
        match name {
            "let" => {
                let Some(span) = parameters else {
                    return;
                };
                let text = span.text(self.source);
                if let Some(equals) = text.find('=') {
                    let start = span.start as usize;
                    let variable = Span::new(start, start + equals).trimmed(self.source);
                    if is_identifier(variable.text(self.source)) {
                        self.declare(variable);
                        self.code.push(" = ");
                        let value = Span::new(start + equals + 1, span.end as usize);
                        self.statement(value);
                    }
                }
            }
            "if" | "else if" | "else" => {
                if name == "if" {
                    chain.clear();
                } else if !chain.is_empty() {
                    self.code.push("else ");
                }
                let depth = self.guards.len();
                let at = self.declared.len();
                self.guards
                    .extend(chain.iter().map(|text| (format!("if ({text}\n) return;\n"), at)));
                let parts = parameters.map(|span| split_top_level(self.source, span, b';'));
                let condition = parts.as_ref().and_then(|parts| parts.first().copied());
                // `@if (value; as name)`
                let aliases: Vec<Span> = parts
                    .iter()
                    .flatten()
                    .skip(1)
                    .filter_map(|part| {
                        let part = part.trimmed(self.source);
                        let alias = part.text(self.source).strip_prefix("as ")?.trim_start();
                        Some(Span::new(part.end as usize - alias.len(), part.end as usize))
                    })
                    .collect();
                if let Some(condition) = condition.filter(|_| name != "else") {
                    let text = self.repeated(condition);
                    if aliases.is_empty() {
                        self.code.push("if (");
                        self.expression(condition);
                        self.code.push(") ");
                    } else {
                        // An `@else` after it is in this block, too.
                        *blocks += 1;
                        self.value(condition, text.is_some());
                    }
                    if let Some(text) = &text {
                        self.guards
                            .push((format!("if (!({text}\n)) return;\n"), self.declared.len()));
                    }
                    chain.push(text.unwrap_or_else(|| "false".to_string()));
                } else if name != "else" {
                    self.code.push("if (true) ");
                    chain.push("false".to_string());
                }
                self.code.push("{\n");
                if condition.is_some() && !aliases.is_empty() {
                    self.code.push("if (__VLS_value) {\n");
                    self.aliases(&aliases, "__VLS_value");
                }
                let start = self.code.len();
                self.view(children);
                self.end_view(start);
                self.code.push(if aliases.is_empty() { "}\n" } else { "}\n}\n" });
                self.guards.truncate(depth);
                if name == "else" {
                    chain.clear();
                }
            }
            "for" => {
                let parts = self.statements_of(parameters);
                let head = parts.first().copied();
                self.each(head);
                for name in ["$index", "$count"] {
                    self.code.push(&format!("const {name} = 0 as number;\n"));
                    self.declared.push(name);
                }
                for name in ["$first", "$last", "$even", "$odd"] {
                    self.code.push(&format!("const {name} = false as boolean;\n"));
                    self.declared.push(name);
                }
                // With the space at the end: after `track ` completion asks for what is still to be written.
                let parts = || {
                    let rest = parts.iter().skip(1);
                    rest.map(|part| Span { start: part.trimmed(self.source).start, ..*part })
                };
                // `track` can use a name for `$index`, also one that is after it.
                let is_index = |span: &Span| span.text(self.source).trim_end().ends_with("$index");
                let (indexes, others): (Vec<Span>, Vec<Span>) = parts()
                    .filter(|part| part.text(self.source).starts_with("let "))
                    .map(|part| Span { start: part.start + 4, end: part.end })
                    .flat_map(|list| split_top_level(self.source, list, b','))
                    .partition(is_index);
                let keys: Vec<Span> = parts()
                    .filter(|part| part.text(self.source).starts_with("track"))
                    .map(|part| Span { start: part.start + 5, end: part.end })
                    .collect();
                for declaration in indexes {
                    self.declaration(declaration);
                }
                for key in keys {
                    self.code.push("(");
                    self.content_with(key, false);
                    self.code.push(");\n");
                }
                for declaration in others {
                    self.declaration(declaration);
                }
                let start = self.code.len();
                self.view(children);
                self.end_view(start);
                self.code.push("}\n}\n");
            }
            "switch" => {
                self.code.push("switch ");
                match parameters {
                    Some(span) => self.expression(span),
                    None => self.code.push("(0 as any)"),
                }
                self.code.push(" {\n");
                self.nodes(children);
                self.code.push("}\n");
            }
            "case" | "default" => {
                // Outside of a `@switch` it is text that is still being written.
                if name == "case" {
                    self.code.push("case ");
                    match parameters {
                        Some(span) => self.content(span),
                        None => self.code.push("0 as any"),
                    }
                } else {
                    self.code.push("default");
                }
                self.code.push(": {\n");
                let start = self.code.len();
                self.view(children);
                self.end_view(start);
                self.code.push("break;\n}\n");
            }
            _ => {
                // `@defer (when condition)`
                for part in self.statements_of(parameters) {
                    let part = Span { start: part.trimmed(self.source).start, ..part };
                    if part.text(self.source).starts_with("when ") {
                        self.statement(Span::new(part.start as usize + 5, part.end as usize));
                    }
                }
                self.code.push("{\n");
                let start = self.code.len();
                self.view(children);
                // The parts of `@defer` are checked with what it is in.
                if name == "empty" {
                    self.end_view(start);
                }
                self.code.push("}\n");
            }
        }
        if name != "let" {
            self.declared.truncate(declared);
        }
    }

    /// Opens a block with the value of a condition that has a name, and writes the `if`. Like in Angular the value comes
    /// first: what the condition says would change the types in it.
    fn value(&mut self, condition: Span, is_finished: bool) {
        self.code.push("{\n");
        if !is_finished {
            self.code.push("let __VLS_value: any = {};\n");
            self.condition(condition);
            return;
        }
        let start = self.code.len();
        self.code.push("let __VLS_value = ");
        self.statement(condition);
        self.code.unchecked.push(start..self.code.len());
        // The same code again, only for its problems.
        let segments = self.code.segments.len();
        self.condition(condition);
        for segment in &mut self.code.segments[segments..] {
            segment.features = Feature::None;
        }
    }

    /// Writes an `if` that, like Angular, does not report a value that is always true.
    fn condition(&mut self, condition: Span) {
        let start = condition.trimmed(self.source).start;
        self.code.push("if (");
        // A problem with the whole condition starts here.
        self.code.mapped("true && ", Span { start, end: start }, Kind::ATOM, Feature::None);
        self.expression(condition);
        self.code.push(") ");
    }

    /// Declares the names of a condition's value, in the block that depends on it.
    fn aliases(&mut self, names: &[Span], value: &str) {
        for &name in names {
            if is_identifier(name.text(self.source)) {
                self.declare(name);
                self.code.push(&format!(" = {value};\n"));
            }
        }
    }

    /// `name = value` of a loop's variables, or `name`.
    fn declaration(&mut self, span: Span) {
        let text = span.text(self.source);
        let equals = text.find('=').unwrap_or(text.len());
        let start = span.start as usize;
        let name = Span::new(start, start + equals).trimmed(self.source);
        let value = text.get(equals + 1..).unwrap_or_default().trim().trim_start_matches('$');
        self.constant(name, loop_variable(value));
    }

    /// Opens the two blocks of a loop over `item of list`.
    fn each(&mut self, head: Option<Span>) {
        self.code.push("{\n");
        let parts = head.and_then(|head| {
            let found = head.text(self.source).find(" of ")?;
            let start = head.start as usize;
            let item = Span::new(start, start + found).trimmed(self.source);
            is_identifier(item.text(self.source))
                .then(|| (item, Span::new(start + found + 4, head.end as usize)))
        });
        if let Some((item, list)) = parts {
            // The list is not about the item, which can have a name in it.
            self.code.push("const __VLS_list = __VLS_each");
            self.statement(list);
            self.code.push("for (");
            self.declare(item);
            self.code.push(" of __VLS_list) ");
        } else if let Some(head) = head {
            self.statement(head);
        }
        self.code.push("{\n");
    }

    /// Opens the blocks of `*ngIf="..."`, `*ngFor="..."` and the like, and returns how many.
    fn structural(&mut self, name: Span, value: Option<Span>) -> usize {
        let source = self.source;
        let directive = &name.text(source)[1..];
        let Microsyntax { inputs, variables } = microsyntax(source, directive, value);
        // `value as` still needs a name.
        for variable in variables.iter().filter(|variable| variable.name.start == variable.name.end)
        {
            self.statement(variable.name);
        }
        // Without the option Angular does not ask the directives for the types.
        let is_typed = self.options.has(Options::INPUTS);
        let find = |input: &str| {
            inputs.iter().position(|(name, _)| name.strip_prefix(directive) == Some(input))
        };
        match directive {
            "ngIf" => {
                let Some(condition) = find("").map(|i| inputs[i].1) else {
                    self.code.push("{\n");
                    for variable in &variables {
                        self.constant(variable.name, "{} as any");
                    }
                    return 1;
                };
                // Like in Angular, they are not about the names or what the condition says.
                for &(_, value) in &inputs[1..] {
                    self.statement(value);
                }
                let text = self.repeated(condition);
                if variables.is_empty() {
                    self.condition(condition);
                } else {
                    self.value(condition, text.is_some());
                }
                self.code.push("{\n");
                if let Some(text) = &text {
                    self.guards.push((format!("if (!({text}\n)) return;\n"), self.declared.len()));
                }
                let names: Vec<Span> = variables.iter().map(|variable| variable.name).collect();
                // The type that `NgIfContext` gives them.
                let value = "__VLS_truthy(__VLS_value)";
                if is_typed {
                    self.aliases(&names, value);
                } else {
                    self.aliases(&names, &format!("{QUIET}{value})"));
                }
                if variables.is_empty() { 1 } else { 2 }
            }
            "ngFor" => {
                self.code.push("{\n");
                let list = find("Of");
                if let Some(list) = list {
                    self.code.push("const __VLS_list = ");
                    self.statement(inputs[list].1);
                }
                let mut items = variables.iter().filter(|variable| variable.member == "$implicit");
                let item = items.next().filter(|v| is_identifier(v.name.text(source)));
                if let Some(item) = item
                    && list.is_some()
                {
                    self.code.push("for (");
                    self.declare(item.name);
                    let (before, after) = if is_typed { ("", "") } else { (QUIET, ")") };
                    self.code.push(&format!(" of {before}__VLS_each(__VLS_list){after}) "));
                }
                self.code.push("{\n");
                // Another `let` is the item, too.
                let first = item.map(|item| {
                    let text = item.name.text(source);
                    let prefix = self.prefixes(text).first().map_or("", |&(_, prefix)| prefix);
                    (item.name, format!("{prefix}{text}"))
                });
                for variable in &variables {
                    let value = match (variable.member.as_str(), &first) {
                        ("$implicit", Some((name, _))) if name.start == variable.name.start => {
                            continue;
                        }
                        ("$implicit", Some((_, item))) if list.is_some() => item,
                        ("ngForOf", _) if list.is_some() => "__VLS_list!",
                        (member, _) => loop_variable(member),
                    };
                    if is_typed {
                        self.constant(variable.name, value);
                    } else {
                        self.constant(variable.name, &format!("{QUIET}{value})"));
                    }
                }
                for (i, &(_, value)) in inputs.iter().enumerate() {
                    if Some(i) != list {
                        self.statement(value);
                    }
                }
                2
            }
            _ => self.directive(directive, &inputs, &variables),
        }
    }

    /// Opens the blocks of a directive that is not built into Angular's syntax. Its class says which types the variables
    /// have (`ngTemplateContextGuard`) and what is known where the template is shown (`ngTemplateGuard_input`).
    fn directive(
        &mut self,
        directive: &str,
        inputs: &[(String, Span)],
        variables: &[Variable],
    ) -> usize {
        let source = self.source;
        let is_typed = self.options.has(Options::INPUTS);
        self.code.push("{\n");
        // Angular selects by these, for an `<ng-template>`.
        let names: Vec<&str> = std::iter::once(directive)
            .chain(inputs.iter().map(|(input, _)| input.as_str()).filter(|name| *name != directive))
            .collect();
        let inputs = match inputs {
            [(_, value), rest @ ..] if value.text(source).trim().is_empty() => rest,
            _ => inputs,
        };
        // What the values have no part in is the same for all uses of the directive with these inputs.
        let classes: Vec<_> = names.iter().map(|name| interface("Directive", name)).collect();
        let mut host = vec!["ng-template".to_string()];
        host.extend(names.iter().map(|name| angular_selector::attribute(name, "")));
        let names = names.join(" ");
        let name = interface("Directive", &names);
        let types = format!("{name}_class");
        self.share(format!(
            "type {types} = __VLS_Or<__VLS_Found<{}, {}>, any>;\n",
            union(&classes),
            union(&host)
        ));
        let codes: Vec<_> = inputs.iter().map(|&(_, value)| self.repeated(value)).collect();
        let mut given = Vec::new();
        // Values that are not checked tell nothing about the parameters, but for the cursor.
        if is_typed || !variables.is_empty() {
            for (input, value) in inputs {
                if let Some(value) = self.given_value(*value) {
                    given.push((input.clone(), value));
                }
            }
            if inputs.first().is_none_or(|(input, _)| input != directive) {
                // Like an attribute without a value.
                given.push((directive.to_string(), Given::Code("\"\"".to_string())));
            }
        }
        // The guards of a view name it again in the views inside.
        let made = format!("__VLS_Structural{}", self.code.len());
        self.make(&made, &types, &given);
        for (input, value) in inputs {
            self.accept(&format!("__VLS_Input<never, {made}, {}>", quoted(input)), *value);
        }
        // Only a name can become narrower.
        let conditions: Vec<_> = inputs
            .iter()
            .zip(codes)
            .filter(|((_, value), _)| {
                let text = value.text(source).trim_start();
                !text.starts_with(['"', '\'', '`', '[', '{'])
                    && pipes_of(source, *value).pipes.is_empty()
            })
            .filter_map(|((input, _), code)| Some((input, code?)))
            .collect();
        if variables.is_empty() && conditions.is_empty() {
            return 1;
        }
        if !variables.is_empty() {
            self.share(format!(
                "const {name}_infer = __VLS_contextOf(__VLS_contextGuard<{types}>());\n"
            ));
            // Without the option Angular does not ask the directive, and gives the variables `any`.
            let quiet = if is_typed { "(" } else { QUIET };
            self.code.push(&format!(
                "const __VLS_context = {quiet}{name}_infer(null! as __VLS_Instance<{made}>));\n"
            ));
        }
        // What is known in the template is not after it.
        self.code.push("if (__VLS_shown) {\n");
        let has_conditions = !conditions.is_empty();
        for (input, text) in conditions {
            let stop = format!("{}_stop", interface("Directive", &format!("{names} {input}")));
            let input = quoted(input);
            self.share(format!("declare const {stop}: __VLS_Stop<{types}, {input}>;\n"));
            self.share(format!("const {stop}_is = __VLS_guard<{types}, {input}>();\n"));
            let guard = format!(
                "if (!({text}\n)) {stop}();\nif (!{stop}_is(null! as __VLS_Instance<{made}>, ({text}\n))) __VLS_never();\n"
            );
            let start = self.code.len();
            self.code.push(&guard);
            self.expressions.push((start, self.code.len()));
            self.guards.push((guard, self.declared.len()));
        }
        // The conditions are not about the variables.
        self.code.push(if has_conditions { "{\n" } else { "" });
        let start = self.code.len();
        for Variable { name, member, key } in variables {
            if !is_identifier(name.text(source)) {
                continue;
            }
            self.declare(*name);
            self.code.push(" = __VLS_context");
            match key {
                Some(key) if is_identifier(member) => {
                    self.code.push(".");
                    self.code.copy(source, *key, Feature::All);
                }
                _ if is_identifier(member) => {
                    self.code.push(".");
                    self.code.mapped(member, *name, Kind::ATOM, Feature::None);
                }
                _ => self.code.push(&format!("[{}]", quoted(member))),
            }
            self.code.push(";\n");
        }
        if !is_typed {
            self.code.unchecked.push(start..self.code.len());
        }
        self.end_view(start);
        2 + usize::from(has_conditions)
    }

    /// Adds a declaration to the module, once.
    fn share(&mut self, declaration: String) {
        if !self.shared.contains(&declaration) {
            self.shared.push(declaration);
        }
    }

    /// `const name = value`
    fn constant(&mut self, name: Span, value: &str) {
        if is_identifier(name.text(self.source)) {
            self.declare(name);
            self.code.push(&format!(" = {value};\n"));
        }
    }

    fn element(&mut self, element: &Element) {
        let source = self.source;
        let tag = element.tag.text(source);
        let depth = self.guards.len();
        let scope = (self.declared.len(), self.reserved.len());
        let untyped = self.untyped.len();
        let structural =
            element.attributes.iter().find(|(name, _)| name.text(source).starts_with('*'));
        let blocks = if let Some(&(name, value)) = structural {
            self.structural(name, value)
        } else {
            self.code.push("{\n");
            1
        };
        let start = self.code.len();
        let is_view = structural.is_some() || tag == "ng-template";
        let mut seen: Vec<&str> = Vec::new();
        if structural.is_some() {
            let names = element.attributes.iter().map(|(name, _)| name.text(source));
            seen.extend(names.filter_map(|name| name.strip_prefix('#')));
            self.references(&element.children, &mut seen);
        }
        // Names of the element itself, in its own view.
        for &(name, value) in &element.attributes {
            let text = name.text(source);
            if tag == "ng-template" && text.starts_with("let-") {
                let variable = Span { start: name.start + 4, end: name.end };
                if is_identifier(variable.text(source)) {
                    self.declare(variable);
                    self.code.push(" = {} as any;\n");
                }
            } else if text.starts_with('#')
                && structural.is_some()
                && tag != "ng-template"
                && is_identifier(&text[1..])
            {
                self.declare(Span { start: name.start + 1, end: name.end });
                self.reference(&text[1..], tag, value.is_some());
            }
        }
        if tag.contains('-') {
            self.code.push(&format!("({{}} as {}).", lookup("Component", tag)));
            self.code.mapped("tag", element.tag, Kind::ATOM, LINK);
            self.code.push(";\n");
        }
        let directives = self.hosts(element);
        for &(name, value) in &element.attributes {
            if let Some(directives) = directives
                && is_text(name.text(source))
            {
                self.text_attribute(element, directives, name, value);
            }
            if let Some(value) = value {
                self.attribute(element, name, value);
            }
        }
        if !is_view {
            // `@let` in an element is for the rest of the view.
            self.code.push("}\n");
            self.nodes(&element.children);
            return;
        }
        if structural.is_none() {
            let start = self.code.len();
            self.view(&element.children);
            self.end_view(start);
        } else {
            self.nodes(&element.children);
            self.end_view(start);
        }
        self.code.push(&"}\n".repeat(blocks));
        self.guards.truncate(depth);
        self.untyped.truncate(untyped);
        self.declared.truncate(scope.0);
        self.reserved.truncate(scope.1);
    }

    /// Refers to the member of a component or directive that an attribute in brackets names. `classes` is the type of
    /// those on the element, see `hosts`.
    fn member(&mut self, classes: &str, attribute: Span, brackets: u32) {
        let name = Span { start: attribute.start + brackets, end: attribute.end - brackets };
        if name.start < name.end && is_identifier(name.text(self.source)) {
            self.code.push(&format!("({{}} as __VLS_Members<{classes}>)."));
            self.code.copy(self.source, name, LINK);
            self.code.push(";\n");
        }
    }

    /// The code of a value that an input is given, see `Given`.
    fn given_value(&mut self, value: Span) -> Option<Given> {
        if self.untyped.contains(&value.text(self.source).trim()) {
            return Some(Given::Untyped);
        }
        let end = if self.keeps_null(value) { "" } else { "!" };
        self.repeated(value).map(|code| Given::Code(format!("({code}\n){end}")))
    }

    /// The values of the element's inputs, which tell the parameters of generic classes, by name. Those that are not
    /// checked tell nothing.
    fn given(&mut self, element: &Element) -> Vec<(String, Given)> {
        let source = self.source;
        let mut given = Vec::new();
        // With only the other types, Angular has `any` for the parameters. Without any, `$event` is for the cursor.
        let has_event = || {
            element.attributes.iter().any(|(name, value)| {
                name.text(source).starts_with(['(', 'o'])
                    && value.is_some_and(|value| mentions(value.text(source), "$event"))
            })
        };
        if !self.options.has(Options::INPUTS)
            && (self.options.has(Options::OUTPUTS) || !has_event())
        {
            return given;
        }
        for &(name, value) in &element.attributes {
            let text = name.text(source);
            if is_text(text) {
                if matches!(text, "class" | "style") {
                    continue;
                }
                let value = value.map_or("", |value| value.text(source));
                let value = if value.contains("{{") {
                    "\"\" as string".to_string()
                } else if !self.options.has(Options::ATTRIBUTES) {
                    continue;
                } else if value.contains('&') {
                    // An entity stands for another text.
                    "null! as any".to_string()
                } else {
                    quoted(value)
                };
                given.push((text.to_string(), Given::Code(value)));
                continue;
            }
            let Some((key, is_two_way)) = bound(text) else {
                continue;
            };
            // Not `[style.name]` or `[@name]`.
            let value = value.filter(|_| !key.contains(['.', '@']));
            if let Some(value) = value.and_then(|value| self.given_value(value)) {
                let value = match value {
                    Given::Code(code) if is_two_way => Given::Code(format!("__VLS_read({code})")),
                    value => value,
                };
                given.push((key.to_string(), value));
            }
        }
        given
    }

    /// Declares `name` as the type of `classes`, with an instance made of the inputs in `given` for a generic one. Their
    /// values are arguments of the call, which can keep the literal types in them.
    fn make(&mut self, name: &str, classes: &str, given: &[(String, Given)]) {
        if given.is_empty() {
            self.code.push(&format!("type {name} = {classes};\n"));
            return;
        }
        self.code.push(&format!(
            "type {name}_of = {classes};\nconst {name}_made = __VLS_make<{name}_of>()({{ ...__VLS_unset<{name}_of>(), "
        ));
        for (key, value) in given {
            self.code.push(&format!("{}: ", quoted(key)));
            let start = self.code.len();
            match value {
                Given::Code(code) => {
                    self.code.push(code);
                    self.expressions.push((start, self.code.len()));
                }
                // With `any` for the parameters, like the type that Angular has for it.
                Given::Untyped => {
                    self.code.push(&format!("null! as __VLS_InputOf<{name}_of, {}>", quoted(key)));
                }
            }
            self.code.push(", ");
        }
        self.code
            .push(&format!("}});\ntype {name} = __VLS_Typed<{name}_of, typeof {name}_made>;\n"));
    }

    /// Declares the classes of everything that can be on the element, once for all of its attributes. Returns the
    /// directives whose inputs can be attributes without brackets.
    fn hosts(&mut self, element: &Element) -> Option<&'static str> {
        let source = self.source;
        let names = || element.attributes.iter().map(|(name, _)| name.text(source));
        let selected = selected(source, element);
        // Elements have the attributes of HTML, too, and the directive may not be in scope.
        let is_native = |name: &str| {
            (HTML_ATTRIBUTES.contains(&name) || MORE_ATTRIBUTES.contains(&name))
                && names().any(|written| written == name)
        };
        let tag = local_name(element.tag.text(source));
        let has_text = tag != "ng-content"
            && (tag.contains('-') || selected.iter().any(|(name, _)| !is_native(name)))
            && names().any(is_text);
        if !has_text && !names().any(|name| name.starts_with(['[', '(']) || name.starts_with("on-"))
        {
            return None;
        }
        let mut host = vec![tag.to_string()];
        let mut directives = vec![any_element(), interface("Element", tag)];
        let mut component = Vec::new();
        let own = if tag.contains('-') { &mut component } else { &mut directives };
        own.push(interface("Component", tag));
        let mut native = Vec::new();
        for (name, value) in &selected {
            let directive = interface("Directive", name);
            if is_native(name) {
                native.push(directive.clone());
            }
            directives.push(directive);
            host.push(angular_selector::attribute(name, ""));
            if value.is_empty() {
                continue;
            }
            host.push(angular_selector::attribute(name, value));
            if name.eq_ignore_ascii_case("class") {
                host.extend(value.split_whitespace().map(angular_selector::class));
            }
        }
        self.code.push(&format!("type __VLS_Host = {};\n", union(&host)));
        let found = |names: &[String]| format!("__VLS_Found<{}, __VLS_Host>", union(names));
        // Of the attributes that lead to directives, those without brackets have strings, which tell little.
        let is_telling = selected
            .iter()
            .any(|(name, _)| names().any(|text| bound(text).is_some_and(|(key, _)| key == *name)));
        // The generated code of every template stays in memory, so it has no call that can tell nothing.
        let given =
            if is_telling || !component.is_empty() { self.given(element) } else { Vec::new() };
        let is_made = is_telling && !given.is_empty();
        self.make(
            "__VLS_Component",
            &found(&component),
            if component.is_empty() { &[] } else { &given },
        );
        self.make("__VLS_Directives", &found(&directives), if is_made { &given } else { &[] });
        if !has_text {
            return None;
        }
        if native.is_empty() {
            return Some("__VLS_Directives");
        }
        directives.retain(|directive| !native.contains(directive));
        let rest = found(&directives);
        let rest = if is_made {
            format!("__VLS_Typed<{rest}, typeof __VLS_Directives_made>")
        } else {
            rest
        };
        self.code.push(&format!("type __VLS_OfText = {rest};\n"));
        Some("__VLS_OfText")
    }

    /// `name="value"` and `name`. If it is an input, Angular assigns the string to it.
    fn text_attribute(
        &mut self,
        element: &Element,
        directives: &str,
        name: Span,
        value: Option<Span>,
    ) {
        let key = name.text(self.source);
        let tag = element.tag.text(self.source);
        if tag.contains('-') && !matches!(key, "class" | "id" | "style" | "slot" | "ngProjectAs") {
            self.member("__VLS_Component", name, 0);
        }
        let text = value.map_or("", |value| value.text(self.source));
        let is_bound = text.contains("{{");
        // Angular 20 binds `name` for `data-name="{{ value }}"`, Angular 22 does not. An entity stands for another text.
        let is_unknown = if is_bound { key.starts_with("data-") } else { text.contains('&') };
        if is_unknown {
            return;
        }
        // `strictAttributeTypes` is about whether there is a check, `strictInputTypes` about the type of the value.
        let is_checked = is_bound || self.options.has(Options::ATTRIBUTES);
        if is_checked {
            self.access(name);
        }
        let start = self.code.len();
        self.code.push("(");
        match value {
            Some(value) if !is_bound => self.code.string(text, value),
            _ => self.code.push(if is_bound { "\"\" as string" } else { "\"\"" }),
        }
        self.code.push(" ");
        // The error is at this word.
        let span = value.filter(|_| !text.is_empty()).unwrap_or(name);
        self.code.mapped("satisfies", span, Kind::ATOM, Feature::None);
        let input = self.taken("Input", directives, name, is_checked);
        self.code.push(&format!(" {input});\n"));
        // The type is still good for completion.
        if !is_checked || !self.options.has(Options::INPUTS) {
            self.code.unchecked.push(start..self.code.len());
        }
    }

    /// `[name]="value"`, `[(name)]="value"`
    fn input(&mut self, element: &Element, name: Span, value: Span) {
        let text = name.text(self.source);
        let (inner, brackets, kind) = if let Some(inner) =
            text.strip_prefix("[(").and_then(|text| text.strip_suffix(")]"))
        {
            (inner, 2, "TwoWay")
        } else if let Some(inner) = text.strip_prefix('[').and_then(|text| text.strip_suffix(']')) {
            (inner, 1, "Input")
        } else {
            ("", 0, "")
        };
        let is_empty = value.text(self.source).trim().is_empty();
        if !is_identifier(inner) || is_empty && brackets == 2 {
            if is_empty && brackets != 2 {
                self.empty(value);
            } else {
                self.statement(value);
            }
            return;
        }
        let tag = element.tag.text(self.source);
        let classes = if tag.contains('-') {
            "__VLS_Component".to_string()
        } else {
            format!("__VLS_Found<{}, __VLS_Host>", quoted(&interface("Directive", inner)))
        };
        self.member(&classes, name, brackets);
        let member = Span { start: name.start + brackets, end: name.end - brackets };
        self.access(member);
        self.accept(&self.taken(kind, "__VLS_Directives", member, true), value);
    }

    /// Whether Angular checks a value for an input as it is, without `!`: `null` has to fit, or the value is an object or
    /// array, whose parts have their problems then. `[a][0]` is taken for an array, too.
    fn keeps_null(&self, value: Span) -> bool {
        self.options.has(Options::NULLS)
            || value.text(self.source).trim_start().starts_with(['{', '['])
    }

    /// Writes a value that has to fit the type of an input.
    fn accept(&mut self, input: &str, value: Span) {
        let is_checked = self.options.has(Options::INPUTS);
        let accept = if is_checked { "__VLS_accept" } else { "__VLS_suggest" };
        self.code.push(&format!("{accept}<{input}>"));
        if value.text(self.source).trim().is_empty() {
            self.code.push("(");
            let nothing = if self.options.has(Options::NULLS) { "undefined" } else { "undefined!" };
            self.code.mapped(nothing, value, Kind::ATOM, Feature::None);
            self.code.push(");\n");
            self.empty(value);
        } else if self.keeps_null(value) {
            self.statement(value);
        } else {
            // A problem with the value starts and ends at what is around it.
            let text = value.text(self.source);
            let start = value.end - text.trim_start().len() as u32;
            let end = value.start + text.trim_end().len() as u32;
            self.code.push("(");
            self.code.mapped("(", Span { start, end: start }, Kind::ATOM, Feature::None);
            self.content(value);
            self.code.mapped(")!", Span { start: end, end }, Kind::ATOM, Feature::None);
            self.code.push(");\n");
        }
    }

    fn has_access(&self, name: Span) -> bool {
        self.options.has(Options::ACCESS) && is_identifier(name.text(self.source))
    }

    /// The type of what the input `name` takes, of a `kind` that is `Input` or `TwoWay`.
    fn taken(&self, kind: &str, directives: &str, name: Span, is_checked: bool) -> String {
        let (settable, all) = match is_checked && self.has_access(name) {
            true if directives != "__VLS_Directives" => ("Settable", ", __VLS_Directives"),
            true => ("Settable", ""),
            false => ("", ""),
        };
        let key = quoted(name.text(self.source));
        format!("__VLS_{settable}{kind}<__VLS_Component, {directives}, {key}{all}>")
    }

    /// Assigns something to the member that is the input `name`: that member can be `private` or `readonly`.
    fn access(&mut self, name: Span) {
        let key = quoted(name.text(self.source));
        if self.has_access(name) {
            self.code.push(&format!("__VLS_holder<__VLS_Component, __VLS_Directives, {key}>()."));
            self.code.copy(self.source, name, Feature::None);
            self.code.push(" = null!;\n");
        }
    }

    /// The place of a value that is not there, which completion needs. It is no mistake.
    fn empty(&mut self, value: Span) {
        self.code.push("this.");
        self.code.copy(self.source, value, Feature::All);
        // A name keeps the syntax right. That there is no such member is nobody's problem.
        self.code.push("\n__VLS_nothing;\n");
    }

    fn attribute(&mut self, element: &Element, name: Span, value: Span) {
        let source = self.source;
        let text = name.text(source);
        if text.starts_with(['*', '#']) {
            return;
        }
        let event = text
            .strip_prefix('(')
            .and_then(|event| event.strip_suffix(')'))
            .or_else(|| text.strip_prefix("on-"));
        if let Some(event) = event {
            // `keyup.enter` is a `keyup` event, but not an output `keyup`. Other elements can have outputs with the
            // names of events.
            let output = quoted(event);
            // Without content it can only be the element itself. Angular knows that since 20.2.
            let tag = element.tag.text(source);
            let has_target = VOID_ELEMENTS.contains(&tag)
                && !event.contains(':')
                && mentions(value.text(source), "target");
            let event = event.split('.').next().unwrap_or_default();
            let event = quoted(event.split(':').next_back().unwrap_or_default());
            let is_custom = tag.contains('-');
            // Other elements can have the outputs of components, too, but which is not known.
            let (is_output, is_event) =
                (self.options.has(Options::OUTPUTS), self.options.has(Options::EVENTS));
            // One that has the type `any` whatever it is keeps its type for the cursor, see `Adapter`.
            let is_any = !is_output && (is_custom || !is_event);
            let own = match (is_custom, is_any || is_event) {
                (true, _) | (_, false) => "any".to_string(),
                _ if is_any && has_target => {
                    format!(
                        "__VLS_Event<{event}> & {{ target: HTMLElementTagNameMap[{}] }}",
                        quoted(tag)
                    )
                }
                _ => format!("__VLS_Event<{event}>"),
            };
            let output_type = match (is_any, is_output) {
                (true, _) => "__VLS_AnyEvent",
                (_, true) => "__VLS_Output",
                _ => "__VLS_AnyOutput",
            };
            if is_custom {
                // `(name)` or `on-name`
                let (before, after) = if text.starts_with('(') { (1, 1) } else { ("on-".len(), 0) };
                let name = Span::new(name.start as usize + before, name.end as usize - after);
                self.member("__VLS_Component", name, 0);
            }
            self.code.push(&format!(
                "(($event: {output_type}<__VLS_Component, __VLS_Directives, {output}, {own}>) => {{\n"
            ));
            if has_target && is_event {
                self.code.push(&format!("__VLS_target<{}>($event.target);\n", quoted(tag)));
            }
            for (guard, at) in self.guards.clone() {
                if is_hidden(&guard, &self.declared[at..]) {
                    continue;
                }
                let start = self.code.len();
                self.code.push(&guard);
                self.expressions.push((start, self.code.len()));
            }
            self.content_with(value, false);
            self.end(value, "}");
            self.code.push(");\n");
        } else if text.starts_with('[') || text.starts_with("bind-") {
            // An animation can be named without a state.
            if !value.text(source).trim().is_empty() || !text.starts_with("[@") {
                self.input(element, name, value);
            }
        } else {
            // `title="{{ name }}"`
            let mut pos = value.start as usize;
            while let Some(found) = source[pos..value.end as usize].find("{{") {
                let start = pos + found + 2;
                let end = source[start..value.end as usize]
                    .find("}}")
                    .map_or(value.end as usize, |n| start + n);
                self.statement(Span::new(start, end));
                pos = end;
            }
        }
    }
}

/// Whether an attribute of this name is no binding, declaration or note for translators.
fn is_text(name: &str) -> bool {
    !name.starts_with(['[', '(', '*', '#', '@'])
        && name != "i18n"
        && !["bind-", "bindon-", "on-", "let-", "ref-", "i18n-"]
            .iter()
            .any(|prefix| name.starts_with(prefix))
}

/// `href` of `xlink:href`, which is what selectors see.
fn local_name(name: &str) -> &str {
    name.split_once(':').map_or(name, |(_, name)| name)
}

/// The name in `[name]`, `[(name)]`, `bind-name` and `bindon-name`, and whether the element can change the value.
fn bound(attribute: &str) -> Option<(&str, bool)> {
    let inside = |start, end| attribute.strip_prefix(start)?.strip_suffix(end);
    let two_way = inside("[(", ")]").or_else(|| attribute.strip_prefix("bindon-"));
    if let Some(name) = two_way {
        return Some((name, true));
    }
    let name = inside("[", "]").or_else(|| attribute.strip_prefix("bind-"))?;
    Some((name, false))
}

/// The attributes of an element that selectors see, with their values. One that is bound has none, even if it is written
/// with one, too.
fn selected<'a>(source: &'a str, element: &Element) -> Vec<(Cow<'a, str>, &'a str)> {
    let tag = element.tag.text(source);
    let mut written: Vec<(Cow<str>, &str)> = Vec::new();
    let mut bound: Vec<Cow<str>> = Vec::new();
    for &(name, value) in &element.attributes {
        let name = name.text(source);
        let inside = |start, end| name.strip_prefix(start)?.strip_suffix(end);
        let two_way = inside("[(", ")]").or_else(|| name.strip_prefix("bindon-"));
        let input = inside("[", "]").or_else(|| name.strip_prefix("bind-"));
        let output = inside("(", ")").or_else(|| name.strip_prefix("on-"));
        if let Some(name) = two_way {
            bound.extend([name.into(), format!("{name}Change").into()]);
        } else if let Some(name) = input {
            let is_other = name.starts_with('@')
                || ["attr.", "class.", "style.", "animate."].iter().any(|p| name.starts_with(p));
            if !is_other {
                bound.push(name.into());
            }
        } else if let Some(name) = output {
            // `window:resize`
            bound.push(name.rsplit(':').next().unwrap_or_default().into());
        } else if !(name.starts_with(['*', '#', '@', '[', '('])
            || name == "i18n"
            || name.starts_with("i18n-")
            || tag == "ng-template" && name.starts_with("let-"))
        {
            let value = value.map_or("", |value| value.text(source));
            let name = local_name(name);
            if value.contains("{{") {
                bound.push(name.into());
            } else {
                // The last one counts.
                written.retain(|(other, _)| other != name);
                written.push((name.into(), value));
            }
        }
    }
    written.retain(|(name, _)| !bound.contains(name));
    written.extend(bound.into_iter().map(|name| (name, "")));
    written
}

/// What the names of elements, inputs and outputs are good for. They complete as HTML.
const LINK: Feature = Feature::All.difference(Feature::Completion);

/// Words that are names in a template but not in TypeScript.
const KEYWORDS: [&str; 27] = [
    "break", "case", "catch", "class", "const", "continue", "debugger", "default", "delete", "do",
    "enum", "export", "extends", "finally", "for", "function", "import", "new", "return", "super",
    "switch", "throw", "try", "while", "with", "yield", "await",
];

/// Words that cannot be the name of a variable in a class, either.
const STRICT_KEYWORDS: [&str; 8] =
    ["implements", "interface", "let", "package", "private", "protected", "public", "static"];

/// Words that an element can be named by, as in `<input #in>`, though expressions cannot use that name.
const OPERATORS: [&str; 11] =
    ["else", "false", "if", "in", "instanceof", "null", "this", "true", "typeof", "var", "void"];

/// The names in an expression that `is_searched` is true for, and where they start, as in `delete.emit()`.
fn keyword_names(text: &str, is_searched: impl Fn(&str) -> bool) -> Vec<(usize, &str)> {
    let mut result = Vec::new();
    let mut pos = 0;
    while let Some(first) = text[pos..].chars().next() {
        if matches!(first, '"' | '\'' | '`') {
            let length = text[pos + 1..].find(first).map_or(text.len() - pos, |n| n + 2);
            pos += length;
            continue;
        }
        if !is_word(first) {
            pos += first.len_utf8();
            continue;
        }
        let length = text[pos..].find(|c| !is_word(c)).unwrap_or(text.len() - pos);
        // A member of something else, or a key.
        let before = text[..pos].trim_end();
        let is_key =
            before.ends_with(['{', ',']) && text[pos + length..].trim_start().starts_with(':');
        if !is_key && !before.ends_with('.') && is_searched(&text[pos..pos + length]) {
            result.push((pos, &text[pos..pos + length]));
        }
        pos += length;
    }
    result
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '$')
}

/// Whether something is missing after an operator, as in `user.` or `find(user && )`.
fn is_unfinished(text: &str) -> bool {
    let is_operator = |c| ".+-*%&|^?:<>=".contains(c);
    let mut quote = None;
    let mut last = ' ';
    let mut pattern = 0;
    for (i, c) in text.char_indices() {
        if i < pattern {
            continue;
        }
        if quote.is_some() {
            if quote == Some(c) && last != '\\' {
                quote = None;
                last = '"';
                continue;
            }
        } else if c.is_whitespace() {
            continue;
        } else if matches!(c, '"' | '\'' | '`') {
            quote = Some(c);
        } else if c == '/'
            && let Some(end) = angular_pattern_end(text, i)
        {
            pattern = end;
            // Not a division, if it is the end of a regular expression.
            last = ' ';
            continue;
        } else if matches!(c, ')' | ']' | '}' | ',' | ';') && is_operator(last)
            || c == '|' && last == '.'
        {
            return true;
        }
        last = c;
    }
    is_operator(last) || last == '/'
}

/// Whether the text has the name in it.
fn mentions(text: &str, name: &str) -> bool {
    text.split(|c| !is_word(c)).any(|word| word == name)
}

/// Whether there can be a pipe in the text: a `|` that is not a part of `||`.
fn has_pipe(text: &str) -> bool {
    let bytes = text.as_bytes();
    memchr::memchr_iter(b'|', bytes)
        .any(|i| bytes.get(i + 1) != Some(&b'|') && (i == 0 || bytes[i - 1] != b'|'))
}

/// Whether one of the names declared since a condition with pipes is in it. Repeated, it would be about that.
fn is_hidden(condition: &str, declared: &[&str]) -> bool {
    !declared.is_empty()
        && condition.contains("__VLS_")
        && condition
            .split(|c| !is_word(c))
            .any(|word| declared.contains(&word.trim_start_matches("__VLS_")))
}

/// An expression, with the pipes in it from left to right. A pipe before another one is in the value of that.
struct Expression {
    span: Span,
    pipes: Vec<Pipe>,
}

/// `value | name: argument`
struct Pipe {
    span: Span,
    value: Expression,
    name: Span,
    arguments: Vec<Expression>,
}

/// The pipe before a generic one: if it is not known here, neither is what the generic one returns.
fn pipe_before<'a>(source: &'a str, mut pipe: &Pipe) -> Option<&'a str> {
    while GENERIC_PIPES.contains(&pipe.name.text(source)) {
        let whole = pipe.value.span.trimmed(source);
        pipe = pipe.value.pipes.last()?;
        if pipe.span.trimmed(source) != whole {
            return None;
        }
        let name = pipe.name.text(source);
        if is_identifier(name) && !PIPES.iter().any(|(pipe, _)| *pipe == name) {
            return Some(name);
        }
    }
    None
}

/// The names of the pipes in `span`, an expression or the value of a structural directive.
pub fn pipe_names(source: &str, span: Span) -> Vec<Span> {
    fn add(source: &str, expression: Expression, names: &mut Vec<Span>) {
        for pipe in expression.pipes {
            add(source, pipe.value, names);
            let name = pipe.name.text(source);
            // A word can follow: `list | async as name`.
            let length = name.find(|c| !is_word(c)).unwrap_or(name.len());
            if length > 0 {
                names.push(Span { end: pipe.name.start + length as u32, ..pipe.name });
            }
            for argument in pipe.arguments {
                add(source, argument, names);
            }
        }
    }
    let mut names = Vec::new();
    add(source, pipes_of(source, span), &mut names);
    names
}

/// Finds the pipes of an expression.
fn pipes_of(source: &str, span: Span) -> Expression {
    let mut pipes = Vec::new();
    if has_pipe(span.text(source)) {
        Pipes::new(source, span).list(&mut pipes);
    }
    Expression { span, pipes }
}

/// Reads expressions like Angular's parser, but only as far as it matters for where pipes start and end.
struct Pipes<'a> {
    /// The source up to the end of the expression.
    bytes: &'a [u8],
    source: &'a str,
    /// Where the expression starts.
    start: usize,
    pos: usize,
    depth: usize,
}

impl<'a> Pipes<'a> {
    fn new(source: &'a str, span: Span) -> Self {
        let start = span.start as usize;
        let bytes = &source.as_bytes()[..span.end as usize];
        Pipes { bytes, source, start, pos: start, depth: 0 }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    /// What is in brackets, up to the closing one.
    fn list(&mut self, pipes: &mut Vec<Pipe>) {
        loop {
            self.piped(pipes);
            if matches!(self.peek(), None | Some(b')' | b']' | b'}')) {
                return;
            }
            // A separator, or the colon after a key.
            self.pos += 1;
        }
    }

    /// An expression and the pipes after it.
    fn piped(&mut self, pipes: &mut Vec<Pipe>) {
        if self.depth == MAX_DEPTH {
            self.pos = self.bytes.len();
            return;
        }
        self.depth += 1;
        // `...a | b` spreads what the pipe returns.
        let rest = &self.bytes[self.pos..];
        let space = rest.len() - rest.trim_ascii_start().len();
        if rest[space..].starts_with(b"...") {
            self.pos += space + 3;
        }
        let start = self.pos;
        let mut value = self.operand();
        while self.peek() == Some(b'|') {
            let bar = self.pos;
            self.pos = self.bytes[bar + 1..]
                .iter()
                .position(|byte| matches!(byte, b'|' | b':' | b',' | b';' | b')' | b']' | b'}'))
                .map_or(self.bytes.len(), |length| bar + 1 + length);
            let name = Span::new(bar + 1, self.pos).trimmed(self.source);
            // `a | b ?? c` is a mistake that stays one. A word is the next part of a structural directive.
            let after = name.text(self.source).trim_start_matches(is_word).trim_start();
            if after.starts_with(|c| !is_word(c) && c != '/') {
                self.pos = bar + 1;
                let rest = self.operand();
                value.span.end = rest.span.end;
                value.pipes.extend(rest.pipes);
                continue;
            }
            let mut arguments = Vec::new();
            while self.peek() == Some(b':') {
                self.pos += 1;
                arguments.push(self.operand());
            }
            let span = Span::new(start, self.pos);
            value = Expression { span, pipes: vec![Pipe { span, value, name, arguments }] };
        }
        pipes.append(&mut value.pipes);
        self.depth -= 1;
    }

    /// An expression up to a pipe, a separator or a closing bracket.
    fn operand(&mut self) -> Expression {
        let start = self.pos;
        let mut pipes = Vec::new();
        while let Some(byte) = self.peek() {
            let next = self.bytes.get(self.pos + 1);
            match byte {
                b'"' | b'\'' | b'`' => self.string(byte, &mut pipes),
                b'/' if next == Some(&b'/') => {
                    self.pos = memchr::memchr(b'\n', &self.bytes[self.pos..])
                        .map_or(self.bytes.len(), |length| self.pos + length);
                }
                b'/' if self.pattern() => {}
                b'(' | b'[' | b'{' => {
                    self.pos += 1;
                    self.list(&mut pipes);
                    self.pos += 1;
                }
                b'|' if next == Some(&b'|') => self.pos += 2,
                b'?' if matches!(next, Some(b'?' | b'.')) => self.pos += 2,
                // Each side of a condition has its own pipes: `a ? b : c | d` is `a ? b : (c | d)`.
                b'?' => {
                    self.pos += 1;
                    self.piped(&mut pipes);
                    if self.peek() == Some(b':') {
                        self.pos += 1;
                        self.piped(&mut pipes);
                    }
                    break;
                }
                b'|' | b':' | b',' | b';' | b')' | b']' | b'}' => break,
                _ => self.pos += 1,
            }
        }
        self.pos = self.pos.min(self.bytes.len());
        Expression { span: Span::new(start, self.pos), pipes }
    }

    fn rest(&self) -> &str {
        &self.source[self.pos.min(self.bytes.len())..self.bytes.len()]
    }

    fn space(&mut self) {
        self.pos += self.rest().len() - self.rest().trim_start().len();
    }

    /// Skips the word if it is the next one.
    fn word(&mut self, word: &str) -> bool {
        self.space();
        let is_next = self.rest().strip_prefix(word).is_some_and(|rest| !rest.starts_with(is_word));
        if is_next {
            self.pos += word.len();
        }
        is_next
    }

    /// The name of a variable or a member of a structural directive's context.
    fn key(&mut self) -> Span {
        self.space();
        let start = self.pos;
        let rest = self.rest();
        self.pos += rest.find(|c| !is_word(c) && c != '-').unwrap_or(rest.len());
        Span::new(start, self.pos)
    }

    /// The value for an input of a structural directive, and its name after `as`.
    fn binding(&mut self, input: String, result: &mut Microsyntax) {
        self.space();
        if self.peek() == Some(b':') {
            self.pos += 1;
        }
        let start = self.pos;
        if !self.word("let") && !self.word("as") {
            self.pos = start;
            self.value();
            result.inputs.push((input.clone(), Span::new(start, self.pos)));
        } else {
            self.pos = start;
        }
        if self.word("as") {
            let name = self.key();
            result.variables.push(Variable { name, member: input, key: None });
        }
    }

    /// Skips an expression that a word can follow: `list | slice: 1 as name`.
    fn value(&mut self) {
        // Whether the next word is not a part of the expression.
        let mut is_complete = false;
        while let Some(byte) = self.peek() {
            let next = self.rest().chars().next().unwrap_or_default();
            if next.is_whitespace() {
                self.pos += next.len_utf8();
            } else if is_word(next) {
                let rest = self.rest();
                let word = &rest[..rest.find(|c| !is_word(c)).unwrap_or(rest.len())];
                let before = self.bytes[..self.pos].trim_ascii_end();
                let is_member = before.ends_with(b".") && !before.ends_with(b"...");
                let is_operator = !is_member && matches!(word, "in" | "instanceof");
                if is_complete && !is_operator {
                    return;
                }
                is_complete = is_member || !is_operator && !matches!(word, "typeof" | "void");
                self.pos += word.len();
            } else {
                match byte {
                    b';' | b',' | b')' | b']' | b'}' => return,
                    b'"' | b'\'' | b'`' => {
                        self.string(byte, &mut Vec::new());
                        is_complete = true;
                    }
                    b'(' | b'[' | b'{' => {
                        self.pos += 1;
                        self.list(&mut Vec::new());
                        self.pos += 1;
                        is_complete = true;
                    }
                    // `/,/.test(value)`
                    b'/' if self.pattern() => is_complete = true,
                    // `value!`
                    b'!' if is_complete && self.bytes.get(self.pos + 1) != Some(&b'=') => {
                        self.pos += 1;
                    }
                    _ => {
                        self.pos += next.len_utf8();
                        is_complete = false;
                    }
                }
            }
        }
        self.pos = self.pos.min(self.bytes.len());
    }

    /// Skips the regular expression that starts here, if one does.
    fn pattern(&mut self) -> bool {
        let code = &self.source[self.start..self.bytes.len()];
        let end = angular_pattern_end(code, self.pos - self.start);
        self.pos = end.map_or(self.pos, |end| self.start + end);
        end.is_some()
    }

    /// A string, with the pipes in the substitutions of a template.
    fn string(&mut self, quote: u8, pipes: &mut Vec<Pipe>) {
        self.pos += 1;
        while let Some(byte) = self.peek() {
            self.pos += 1;
            match byte {
                b'\\' => self.pos += 1,
                b'$' if quote == b'`' && self.peek() == Some(b'{') => {
                    self.pos += 1;
                    self.list(pipes);
                    self.pos += 1;
                }
                _ if byte == quote => return,
                _ => {}
            }
        }
    }
}

/// What the value of a structural directive says: `*directive="value as name; let name = key; key: value"`.
#[derive(Default)]
struct Microsyntax {
    /// Inputs of the directive and what they are bound to. The first can be blank.
    inputs: Vec<(String, Span)>,
    variables: Vec<Variable>,
}

/// A name for a member of the directive's context, and where the template names the member.
struct Variable {
    name: Span,
    member: String,
    key: Option<Span>,
}

/// Reads the value of a structural directive like Angular's parser. Separators are optional.
fn microsyntax(source: &str, directive: &str, value: Option<Span>) -> Microsyntax {
    let mut result = Microsyntax::default();
    let Some(span) = value else {
        return result;
    };
    let mut scanner = Pipes::new(source, span);
    scanner.binding(directive.to_string(), &mut result);
    loop {
        scanner.space();
        let Some(byte) = scanner.peek() else {
            return result;
        };
        if matches!(byte, b';' | b',') {
            scanner.pos += 1;
            continue;
        }
        if scanner.word("let") {
            let name = scanner.key();
            scanner.space();
            let key = (scanner.peek() == Some(b'=')).then(|| {
                scanner.pos += 1;
                scanner.key()
            });
            let member = key.map_or("$implicit", |key| key.text(source)).to_string();
            result.variables.push(Variable { name, member, key });
            continue;
        }
        let key = scanner.key();
        let text = key.text(source);
        if text.is_empty() {
            // A mistake, or something still being written.
            scanner.pos += scanner.rest().chars().next().map_or(1, char::len_utf8);
        } else if scanner.word("as") {
            let name = scanner.key();
            result.variables.push(Variable { name, member: text.to_string(), key: Some(key) });
        } else {
            scanner.binding(format!("{directive}{}", capitalize(text)), &mut result);
        }
    }
}

/// The value of a member of the context of `*ngFor` or `@for`, other than the item.
fn loop_variable(member: &str) -> &'static str {
    match member {
        "index" | "count" => "0 as number",
        "first" | "last" | "even" | "odd" => "false as boolean",
        _ => "{} as any",
    }
}

/// The parts of `span` between separators outside of brackets and strings.
fn split_top_level(source: &str, span: Span, separator: u8) -> Vec<Span> {
    let bytes = source.as_bytes();
    let (start, end) = (span.start as usize, span.end as usize);
    let mut parts = Vec::new();
    let mut part = start;
    let mut depth = 0_i32;
    let mut pos = start;
    while pos < end {
        let byte = bytes[pos];
        match byte {
            b'"' | b'\'' | b'`' => {
                let mut scanner = Pipes::new(source, Span::new(pos, end));
                scanner.string(byte, &mut Vec::new());
                let last = scanner.pos.min(end) - 1;
                if last > pos && bytes[last] == byte {
                    pos = last;
                }
            }
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            _ if byte == separator && depth == 0 => {
                parts.push(Span::new(part, pos));
                part = pos + 1;
            }
            _ => {}
        }
        pos += 1;
    }
    parts.push(Span::new(part, end));
    parts
}
