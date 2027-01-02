//! Angular templates, in files of their own or in the component's decorator.
//!
//! The generated module has a class that extends the component's, so that the template's expressions can be written as
//! uses of `this`, those of protected members included. The component of a template in a file of its own is the one that
//! names it in `templateUrl` (`angular_types`). If that is not a plain string, the names of Angular's style guide decide:
//! `user-list.html` belongs to `UserList` in `user-list.ts`, `user-list.component.html` to `UserListComponent` in
//! `user-list.component.ts`. Otherwise every expression has the type `any`.

pub mod host;
mod pipe_bar;
mod plain;
pub mod uses;

use std::borrow::Cow;
use std::fmt::Write as _;
use std::ops::Range;

use rustc_hash::{FxHashMap, FxHashSet};
use tsrs_ast::{Kind as SyntaxKind, Node as SyntaxNode, SourceFile, is_unterminated_literal};
use tsrs_core::{P, ScriptKind, tspath};
use tsrs_scanner::get_token_pos_of_node;
use tsrs_spanmap::{Feature, Kind};

use crate::angular_facts::{AngularFacts, AngularItem, facts};
use crate::angular_html::{
    self, Element, MAX_DEPTH, Node, Template, decoded, interpolations, is_void,
};
use crate::angular_selector::{self, Selector, is_element};
use crate::angular_types::{self, HTML_ATTRIBUTES, any_element, interface, lookup, union};
use crate::code::{Code, Edit, Piece, Span};
use crate::expression::{camelize, capitalize, closers_with, is_identifier, quoted};
use crate::scope::{FreeName, free_names};
use crate::vue::markup::is_native as is_native_tag;
use crate::{Options, Output, with_syntax_tree};
pub use pipe_bar::{is_before_pipe_name, pipe_names};
use plain::{Parser, block_name, is_tag_end};
use web_syntax::script::angular_pattern_end;

mod blocks;

pub use blocks::Problem;
use blocks::{Found, LOOP_VARIABLES, Scope};

/// Those about the class of the template or a package that `@angular/core` does not depend on, and the functions. The
/// others are in `angular_types`.
const HELPERS: &str = "\
declare function $any(value: any): any;
declare function $safeNavigationMigration<T>(value: T): T;
declare function __VLS_truthy<T>({}: T): Exclude<T, false | 0 | \"\" | null | undefined>;
type __VLS_ClassOf<C> = C extends abstract new (...args: any) => infer I ? abstract new () => I : C;
declare function __VLS_make<E>(): __VLS_Types.__VLS_One<E extends { make: infer F } ? F : never>;
declare function __VLS_unset<E>(): __VLS_Types.__VLS_Or<E extends { make: any } ? { [P in __VLS_Types.__VLS_Names<E>]: any } : never, {}>;
declare function __VLS_accept<T>({}: T): void;
declare function __VLS_handler<E>(handler: ($event: E) => void): void;
declare function __VLS_suggest<T>({}: T | {} | null | undefined): void;
declare function __VLS_suggest<T>({}: unknown): void;
declare function __VLS_read<T>({}: T): __VLS_Types.__VLS_Written<T>;
declare function __VLS_contextGuard<E>(): [__VLS_Types.__VLS_Statics<E>] extends [{ ngTemplateContextGuard: any }] ? __VLS_Types.__VLS_Any<__VLS_Types.__VLS_Statics<E>> extends true ? __VLS_Types.__VLS_AnyContext : __VLS_Types.__VLS_Statics<E>[\"ngTemplateContextGuard\"] : __VLS_Types.__VLS_AnyContext;
declare function __VLS_contextOf<D, X>(guard: (directive: D, context: any) => context is X): (directive: D) => X;
declare function __VLS_guard<E, K extends string>(): __VLS_Types.__VLS_Any<E> extends true ? (directive: any, value: any) => boolean : __VLS_Types.__VLS_Or<Extract<__VLS_Types.__VLS_GuardOf<__VLS_Types.__VLS_Statics<E>, K>, (...args: any) => any>, (directive: any, value: any) => boolean>;
declare function __VLS_typed<T>(): T;
declare function __VLS_never(): never;
declare const __VLS_shown: boolean;
declare function __VLS_each<T>({}: T): __VLS_Types.__VLS_Any<T> extends true ? any[] : NonNullable<T> extends Iterable<infer U> ? U[] : any[];
declare function __VLS_misused(value: () => void): any;
declare function __VLS_target<T>(target: unknown): asserts target is __VLS_Types.__VLS_Target<T>;
declare function __VLS_pipe_after<T>(): <R>({}: R) => __VLS_Types.__VLS_Any<T> extends true ? any : R;
type __VLS_List<T> = __VLS_Types.__VLS_Any<typeof __VLS_Class> extends true ? T extends Iterable<any> ? T : any : T;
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

pub fn generate(file_name: &str, source: &str, options: Options) -> Output {
    let base = &*tspath::get_base_file_name(file_name);
    let module = base.strip_suffix(".html").unwrap_or(base);
    let class = capitalize(&camelize(&module.replace('.', "-")));
    // The imports have to be the same. Types of its own import more or less, depending on which are used, and the events
    // of `@angular/animations` import that.
    let is_closed = options.has(Options::CLOSED)
        && options.has(Options::SHARED)
        && !["(@", "on-@"].iter().any(|event| source.contains(event));
    let source = if is_closed { "" } else { source };
    translate(
        file_name,
        source,
        0,
        module,
        &[&class, &format!("{class}Component"), "default"],
        Some(file_name),
        0,
        options,
        Vec::new(),
    )
}

/// Translates the templates written in `@Component({ template: `...` })`, for exported classes.
pub fn inline(file: P<SourceFile>, options: Options) -> Vec<Output> {
    let source = file.text();
    let base = &*tspath::get_base_file_name(file.file_name());
    let Some(module) = base.strip_suffix(".ts") else {
        return Vec::new();
    };
    if file.is_declaration_file()
        || memchr::memmem::find(source.as_bytes(), b"@Component").is_none()
    {
        return Vec::new();
    }
    let is_test = angular_types::own_interface(file.file_name(), "").is_some();
    let facts = is_test.then(|| facts(file));
    inline_templates(file)
        .into_iter()
        .map(|(class, parameters, template)| {
            let own = facts.as_ref().map(|facts| own_classes(file, facts, class));
            translate(
                file.file_name(),
                &source[..template.end],
                template.start,
                module,
                &[class],
                None,
                if options.has(Options::GENERICS) { 0 } else { parameters },
                options,
                own.unwrap_or_default(),
            )
        })
        .collect()
}

/// A class that the file of a test declares and that a template in it can use.
struct OwnClass {
    interface: String,
    selectors: Vec<Selector>,
    is_component: bool,
    /// The name of a pipe.
    pipe: Option<String>,
}

impl OwnClass {
    /// The alternatives of its selector that an element with these tokens has.
    fn matches(&self, tokens: &[String]) -> impl Iterator<Item = &Selector> {
        self.selectors.iter().filter(move |selector| selector.is_match(tokens))
    }

    /// Whether a name on the element leads to it.
    fn has(&self, token: &str, tokens: &[String]) -> bool {
        self.matches(tokens).any(|selector| selector.tokens.iter().any(|own| own == token))
    }

    /// Whether it is there instead of the class of the project that the name leads to: it asks for nothing else.
    fn stands_in(&self, token: &str, tokens: &[String]) -> bool {
        let is_same = |own: &String| own == token || is_element(own);
        self.has(token, tokens)
            && self.matches(tokens).any(|selector| selector.tokens.iter().all(is_same))
    }
}

/// What the file of a test declares of what its class has in the template. If neither the class nor a module of the file
/// says what that is, it is all of it, as the test bed can declare it then, unless the class is `standalone: true`.
fn own_classes(file: P<SourceFile>, facts: &AngularFacts, class: &str) -> Vec<OwnClass> {
    let is_default = |class: &P<SyntaxNode>| {
        class.modifier_nodes().iter().any(|node| node.kind() == SyntaxKind::DefaultKeyword)
    };
    let class = match class {
        "default" => angular_types::classes(file).find(is_default).and_then(|own| own.name()),
        _ => None,
    }
    .map_or(class, |name| name.text());
    let host = facts.classes.iter().find(|own| own.name == class);
    let own = AngularItem::Own(class.to_string());
    let module = facts.groups.iter().find(|group| group.declarations.contains(&own));
    let mut queue: Vec<&AngularItem> = match module {
        Some(module) => module.declarations.iter().chain(&module.imports).collect(),
        None => host.map_or_else(Vec::new, |own| own.imports.iter().collect()),
    };
    let is_any = queue.is_empty() && host.is_none_or(|own| own.is_standalone != Some(true));
    let mut names = vec![class];
    while let Some(item) = queue.pop() {
        match item {
            AngularItem::Call(module, _) => queue.push(module),
            AngularItem::Own(name) if !names.contains(&&**name) => {
                names.push(name);
                let groups = facts.groups.iter().filter(|group| group.name == *name);
                queue.extend(groups.flat_map(|group| &group.exports));
            }
            _ => {}
        }
    }
    let usable = facts.classes.iter().filter(|own| is_any || names.contains(&&*own.name));
    let usable = usable.filter_map(|own| {
        Some(OwnClass {
            interface: angular_types::own_interface(file.file_name(), &own.name)?,
            selectors: own.selectors.clone(),
            is_component: own.is_component,
            pipe: own.pipe.clone(),
        })
    });
    usable.collect()
}

/// The names of the classes with a template string that is translated, how many type parameters they have, and where the
/// text of the template is.
pub fn inline_templates(file: P<SourceFile>) -> Vec<(&'static str, usize, Range<usize>)> {
    let mut result = Vec::new();
    for (class, span) in inline_classes(file) {
        let is_default =
            class.modifier_nodes().iter().any(|node| node.kind() == SyntaxKind::DefaultKeyword);
        // `export default class` has no other name for other modules.
        let name = if is_default { "default" } else { class.name().map_or("", |name| name.text()) };
        let parameters = class.type_parameters().len();
        result.push((name, parameters, span.start as usize..span.end as usize));
    }
    result
}

/// The same with the classes, also of those that are in a function.
pub fn inline_classes(file: P<SourceFile>) -> Vec<(P<SyntaxNode>, Span)> {
    let mut result = Vec::new();
    for class in angular_types::all_classes(file) {
        for template in class.modifier_nodes().iter().filter_map(|&node| template_of(node)) {
            if class.name().is_some()
                && let Some(span) = plain_text(file, template)
            {
                result.push((class, span));
            }
        }
    }
    result
}

/// The text of a string. None with escapes, where it is not the source's, or for one that is still being written.
fn plain_text(file: P<SourceFile>, string: P<SyntaxNode>) -> Option<Span> {
    if is_unterminated_literal(string) {
        return None;
    }
    let source = file.text();
    let end = string.end().source_offset().unwrap_or_default() as usize - 1;
    let start = get_token_pos_of_node(string, file, false) as usize + 1;
    // Without its quote, the last byte is a part of the text.
    let text = source.get(start..end)?;
    let is_plain = !text.contains('\\') && source.as_bytes()[start - 1] == source.as_bytes()[end];
    is_plain.then(|| Span::new(start, end))
}

/// The mistakes in the blocks, `@let` and variables of the file's templates. The file is a template or a module.
pub fn problems(file: P<SourceFile>, source: &str) -> Vec<Problem> {
    let options = Options(file.parse_options().mapper_options);
    let problems = parsed(file, source).flat_map(|template| {
        let mut writer = Writer::new(&template.text, options);
        writer.view(&template.nodes);
        let problems = writer.into_problems().into_iter();
        problems
            .map(|mut problem| {
                problem.span = template.to_source(problem.span);
                problem
            })
            .collect::<Vec<_>>()
    });
    problems.collect()
}

/// What is in a view of its own, such as in `<ng-template>` and `@if`: Angular checks that only with `Options::FULL`.
/// In the order of the source.
fn add_in_views(source: &str, nodes: &[Node], is_embedded: bool, result: &mut Vec<Span>) {
    for node in nodes {
        match node {
            Node::Interpolation(span) => result.extend(is_embedded.then_some(*span)),
            Node::Element(element) => {
                let is_directive = |name: Span| name.text(source).starts_with('*');
                let is_inner =
                    is_embedded || element.attributes.iter().any(|&(name, _)| is_directive(name));
                result.extend(is_inner.then_some(element.tag));
                for &(name, value) in &element.attributes {
                    if is_embedded || is_inner && !is_directive(name) {
                        result.push(Span { start: name.start, end: value.unwrap_or(name).end });
                    }
                }
                // The default content of `<ng-content>` is a view of its own, but always checked.
                let is_view = is_inner || element.tag.text(source) == "ng-template";
                add_in_views(source, &element.children, is_view, result);
            }
            Node::Text(_) => {}
            Node::Block { name, parameters, children, .. } => {
                result.extend(parameters.filter(|_| is_embedded));
                // The parts of `@defer` are checked with what it is in, and only `@case` can be in `@switch`.
                let is_same =
                    matches!(*name, "switch" | "defer" | "placeholder" | "loading" | "error");
                add_in_views(source, children, is_embedded || !is_same, result);
            }
        }
    }
}

/// What a template uses that has to be in the scope of its component.
pub struct TemplateNames {
    pub elements: Vec<TemplateElement>,
    /// The names of pipes.
    pub pipes: Vec<Span>,
    pub options: Options,
    /// The names after `*`, and what selectors see of the template that each makes of its element. Nothing reports them,
    /// so these are all, whatever is checked.
    pub structural: Vec<(Span, Vec<String>)>,
}

pub struct TemplateElement {
    pub tag: Span,
    /// What selectors see of it.
    pub tokens: Vec<String>,
    /// The names of properties that are bound. Not those that are always right, or only in some versions of Angular.
    pub bound: Vec<Span>,
    /// The names of events that can only be outputs or a mistake.
    pub events: Vec<Span>,
    /// The values of `#name="exported"`, and the names in them.
    pub references: Vec<(Span, String)>,
    /// Whether it is in an element with `ngNonBindable`, where nothing is bound.
    pub is_text: bool,
}

/// The names in each of the templates that a file, which is one or a module, has. The places are those in the file.
pub fn template_names(file: P<SourceFile>, source: &str) -> Vec<TemplateNames> {
    let files = std::iter::once(file).chain(file.supplemental_source_files().iter().copied());
    let mut pipes: Vec<Span> = files.flat_map(|file| used_pipes(file, source)).collect();
    let names = parsed(file, source).map(|template| {
        // The source goes up to the end of this template.
        let end = template.source.len();
        let (own, others) = pipes.iter().partition(|pipe| pipe.end as usize <= end);
        pipes = others;
        let options = Options(file.parse_options().mapper_options);
        let mut names =
            TemplateNames { elements: Vec::new(), pipes: own, options, structural: Vec::new() };
        add_elements(&template.text, &template.nodes, false, &mut names);
        for (value, _) in names.elements.iter_mut().flat_map(|element| &mut element.references) {
            *value = template.to_source(*value);
        }
        if !options.has(Options::FULL) {
            let mut views = Vec::new();
            add_in_views(&template.text, &template.nodes, false, &mut views);
            for view in &mut views {
                // From the name of an attribute to the end of its value, which can be decoded.
                let [start, end] = [view.start, view.end]
                    .map(|at| template.to_source(Span { start: at, end: at }));
                *view = Span { start: start.start, end: end.end };
            }
            let is_checked = |name: Span| {
                let before = views.partition_point(|view| view.start <= name.start);
                before.checked_sub(1).is_none_or(|last| views[last].end < name.end)
            };
            names.elements.retain(|element| is_checked(element.tag));
            names.pipes.retain(|&pipe| is_checked(pipe));
        }
        names
    });
    names.collect()
}

/// The names of the pipes that the translation of a template calls, see `Writer::piped`.
fn used_pipes(file: P<SourceFile>, source: &str) -> Vec<Span> {
    let mut result = Vec::new();
    for segment in file.span_map().map_or_default(|map| map.segments()) {
        let (before, rest) = file.text().split_at(segment.virtual_start as usize);
        // One with an entity in it has a segment for each part.
        let is_whole =
            || !rest[(segment.virtual_end - segment.virtual_start) as usize..].starts_with(is_word);
        let is_name = before.ends_with("__VLS_pipe_") && is_whole()
            || segment.kind == Kind::ATOM && rest.starts_with(')');
        let name = Span { start: segment.original_start, end: segment.original_end };
        if is_name && is_identifier(name.text(source)) && !result.contains(&name) {
            result.push(name);
        }
    }
    result
}

/// Adds the elements, also those in what is only text.
fn add_elements(source: &str, nodes: &[Node], is_text: bool, result: &mut TemplateNames) {
    for node in nodes {
        match node {
            Node::Interpolation(_) | Node::Text(_) => {}
            Node::Element(element) => {
                let bound = element.attributes.iter().filter(|_| !is_text);
                // Names are never decoded, so their places are those in the file.
                let bound = bound.filter_map(|&(name, value)| bound_name(source, name, value));
                let names = element.attributes.iter().filter(|_| !is_text);
                let references = element.attributes.iter().filter_map(|&(name, value)| {
                    reference_name(name.text(source))?;
                    let exported = exported_name(source, value)?;
                    Some((value?, exported.into_owned()))
                });
                result.structural.extend(structural(source, element).filter(|_| !is_text));
                result.elements.push(TemplateElement {
                    tag: element.tag,
                    tokens: tokens(source, element, &selected(source, element)),
                    bound: bound.collect(),
                    events: names.filter_map(|&(name, _)| event_name(source, name)).collect(),
                    references: references.collect(),
                    is_text,
                });
                add_elements(source, &element.children, is_text || !element.is_bound, result);
            }
            Node::Block { children, .. } => add_elements(source, children, is_text, result),
        }
    }
}

/// The directive that is written with `*`, and the tokens of its template.
fn structural(source: &str, element: &Element) -> Option<(Span, Vec<String>)> {
    let is_star = |own: &&(Span, Option<Span>)| own.0.text(source).starts_with('*');
    let &(name, value) = element.attributes.iter().find(is_star)?;
    let name = Span { start: name.start + 1, end: name.end };
    let inputs = microsyntax(source, name.text(source), value).inputs;
    let names = std::iter::once(name.text(source)).chain(inputs.iter().map(|(input, _)| &**input));
    let attributes = names.map(|name| angular_selector::attribute(name, ""));
    Some((name, std::iter::once("ng-template".to_string()).chain(attributes).collect()))
}

/// The name of the property that an attribute is bound to. None if any name is right, or if it depends on the version
/// of Angular.
fn bound_name(source: &str, attribute: Span, value: Option<Span>) -> Option<Span> {
    let text = attribute.text(source);
    let inside = |start, end| text.strip_prefix(start)?.strip_suffix(end);
    let brackets = if inside("[(", ")]").is_some() {
        2
    } else if inside("[", "]").is_some() {
        1
    } else if is_text(text) && value.is_some_and(|value| value.text(source).contains("{{")) {
        0
    } else {
        return None;
    };
    let span = Span { start: attribute.start + brackets, end: attribute.end - brackets };
    is_property(span.text(source)).then_some(span)
}

/// Whether a name that is bound to can only be that of a property.
fn is_property(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '$'))
        && !["aria-", "data-", "on"].iter().any(|prefix| name.starts_with(prefix))
        && !matches!(name, "class" | "style")
}

/// The name in `(name)` and `on-name`. None if Angular takes any such name: `my-event`, `keydown.enter`, `window:load`, and
/// one without capital letters.
fn event_name(source: &str, attribute: Span) -> Option<Span> {
    let text = attribute.text(source);
    let (before, after) = if text.starts_with('(') && text.ends_with(')') {
        (1, 1)
    } else {
        text.starts_with("on-").then_some((3, 0))?
    };
    let span = Span { start: attribute.start + before, end: attribute.end - after };
    let name = span.text(source);
    let is_candidate = name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '$' | '_'))
        && name.contains(|c: char| c.is_ascii_uppercase());
    is_candidate.then_some(span)
}

/// The templates in a file that is one or a module.
fn parsed(file: P<SourceFile>, source: &str) -> impl Iterator<Item = Template<'_>> {
    let extension = std::path::Path::new(file.file_name()).extension();
    let templates: Vec<Span> = if extension.is_some_and(|extension| extension == "html") {
        vec![Span::new(0, source.len())]
    } else {
        let classes = file.statements().nodes().iter();
        classes
            .filter(|class| class.kind() == SyntaxKind::ClassDeclaration)
            .flat_map(|class| class.modifier_nodes())
            .filter_map(|&node| plain_text(file, template_of(node)?))
            .collect()
    };
    templates
        .into_iter()
        .map(|span| angular_html::parse(&source[..span.end as usize], span.start as usize))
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

/// Translates the template from `start` to the end of `source`. The component is the one that names the file
/// `template`, or else the first of `classes` that the module exports. `loose_parameters` is how many type parameters it
/// has that are `any`.
fn translate(
    file_name: &str,
    source: &str,
    start: usize,
    module: &str,
    classes: &[&str],
    template: Option<&str>,
    loose_parameters: usize,
    options: Options,
    own: Vec<OwnClass>,
) -> Output {
    let parsed = angular_html::parse(source, start);
    let mut writer = Writer::new(&parsed.text, options);
    writer.own = own;
    for (name, pipe) in PIPES {
        let _ = writeln!(
            writer.code.text,
            "declare const __VLS_pipe_{name}: __VLS_Types.__VLS_Pipe<__VLS_Common[\"{pipe}\"]>;"
        );
    }
    let helpers = writer.helpers();
    let mut class = String::new();
    if let Some(template) = template {
        let interface = angular_types::template_interface(template);
        let _ = writeln!(writer.code.text, "declare global {{ interface {interface} {{}} }}");
        for owner in ["own", "other"] {
            let _ =
                write!(class, "{interface} extends {{ {owner}: infer C }} ? __VLS_ClassOf<C> : ");
        }
    }
    class.push_str("string extends keyof __VLS_Module ? any : ");
    // NodeNext ESM requires the runtime extension even in a type query.
    let path = quoted(&format!("./{module}.js"));
    if template.is_none() {
        // The class itself (`inline_classes`): another module could not name one that is not exported.
        class = match loose_parameters {
            0 => "__VLS_ClassOf<typeof __VLS_Component>".to_string(),
            count => {
                let parameters = vec!["any"; count].join(", ");
                format!("abstract new () => __VLS_Component<{parameters}>")
            }
        };
    }
    for name in classes.iter().filter(|_| template.is_some()) {
        let found = match loose_parameters {
            0 => "__VLS_ClassOf<C>".to_string(),
            count => {
                let parameters = vec!["any"; count].join(", ");
                format!("abstract new () => import({path}).{name}<{parameters}>")
            }
        };
        let _ = write!(class, "__VLS_Module extends {{ {}: infer C }} ? {found} : ", quoted(name));
    }
    class.push_str(if template.is_some() { "any" } else { "" });
    // There whether a pipe uses it or not: with the same imports after an edit, or once the template is opened
    // (`Options::CLOSED`), the checker replaces this file and keeps the rest of the program.
    writer.code.push(
        "type __VLS_Common = typeof import(\"@angular/common\") & { [name: string]: any };\n",
    );
    let _ = write!(
        writer.code.text,
        "type __VLS_Module = typeof import({path});\ndeclare const __VLS_Class: {class};\n"
    );
    writer.hide(0);
    writer.code.push("abstract class Template extends __VLS_Class {\n__VLS_template() {\n");
    writer.view(&parsed.nodes);
    writer.code.push("}\n}\n");
    let shared = writer.shared.concat();
    writer.hidden(&format!("{shared}export {{}};\n"));
    finish(file_name, &parsed, writer, helpers)
}

/// Makes the names in the expressions of the generated classes those of members. The code up to `helpers` has what they
/// can use.
fn finish(file_name: &str, parsed: &Template, writer: Writer, helpers: usize) -> Output {
    let Writer { mut code, expressions, options, hidden, .. } = writer;
    let visible = Visible::new(&code.text, &hidden);
    let (edits, unchecked) =
        with_syntax_tree(file_name, &visible.text, ".ts", ScriptKind::TS, |file| {
            let mut edits = Vec::new();
            let mut unchecked = Vec::new();
            let edit_of = |free: FreeName| {
                let (start, end) = visible.range(file, free.node);
                // As it is written, which can be with escapes.
                let name = &code.text[start as usize..end as usize];
                let index = expressions.partition_point(|expression| expression.1 < end);
                let is_written = expressions.get(index).is_some_and(|e| e.0 <= start);
                if !is_written
                    || matches!(name, "undefined" | "$any" | "$event" | "$safeNavigationMigration")
                    || name.starts_with("__VLS_")
                {
                    return None;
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
                            features: features & Feature::InlayHints,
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
                Some(Edit { start, end, pieces })
            };
            // Most have none of what `Adapter` changes.
            let is_typed = [
                Options::LITERALS,
                Options::FULL,
                Options::INPUTS,
                Options::OUTPUTS,
                Options::ELEMENTS,
            ]
            .into_iter()
            .all(|one| options.has(one));
            let is_adapted = !is_typed || visible.text.contains("?.");
            for class in angular_types::classes(file) {
                let Some(body) = class.members().first().and_then(|member| member.body()) else {
                    continue;
                };
                free_names(body, &mut |free| edits.extend(edit_of(free)));
                if is_adapted {
                    let mut adapter = Adapter {
                        file,
                        visible: &visible,
                        options,
                        code: &code,
                        expressions: &expressions,
                        variables: Vec::new(),
                        is_any_list: false,
                        edits: std::mem::take(&mut edits),
                        unchecked: std::mem::take(&mut unchecked),
                    };
                    adapter.adapt(body, Use::Any);
                    (edits, unchecked) = (adapter.edits, adapter.unchecked);
                }
            }
            (edits, unchecked)
        });
    code.unchecked.extend(unchecked);
    let mut code = parsed.in_source(code.edited(edits).without_unused(helpers));
    code.unfinished = parsed.unfinished.iter().map(|&span| parsed.to_source(span)).collect();
    Output { code, extension: ".ts", is_checked: true, scripts: Vec::new() }
}

/// Generated code without the parts that cannot have a name of the component. With those, the types of the elements and
/// the declarations that they use, each template took several times as long to read.
struct Visible {
    text: String,
    /// The place in `text` of each part that is left out, and how much is left out up to the end of it.
    gaps: Vec<(u32, u32)>,
}

impl Visible {
    fn new(code: &str, hidden: &[Range<u32>]) -> Self {
        let mut result = Visible { text: String::new(), gaps: Vec::with_capacity(hidden.len()) };
        let (mut from, mut removed) = (0, 0);
        for part in hidden {
            result.text.push_str(&code[from as usize..part.start as usize]);
            removed += part.end - part.start;
            result.gaps.push((part.start - (removed - (part.end - part.start)), removed));
            from = part.end;
        }
        result.text.push_str(&code[from as usize..]);
        result
    }

    /// Where a node of the syntax tree of `text` is in the code. It has no gap at its start or end.
    fn range(&self, file: P<SourceFile>, node: P<SyntaxNode>) -> (u32, u32) {
        let removed = |count: usize| count.checked_sub(1).map_or(0, |last| self.gaps[last].1);
        let (start, end) = (
            get_token_pos_of_node(node, file, false),
            node.end().source_offset().unwrap_or_default(),
        );
        let end = end + removed(self.gaps.partition_point(|gap| gap.0 < end));
        ((start + removed(self.gaps.partition_point(|gap| gap.0 <= start))).min(end), end)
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
    visible: &'a Visible,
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
                            && node.parent().and_then(|handler| handler.parent()).is_some_and(
                                |call| {
                                    self.text(call)
                                        .starts_with("__VLS_handler<__VLS_Types.__VLS_AnyEvent<")
                                },
                            )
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
            let list = node.as_for_in_or_of_statement().expression;
            self.is_any_list = self.is_any(list);
            if self.is_any_list {
                let (start, end) = self.range(list);
                self.unchecked.push(start..end);
            }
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
                    let (opening, closing) = hidden(&self.code.text[start as usize..end as usize]);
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

    fn text(&self, node: P<SyntaxNode>) -> &str {
        let (start, end) = self.range(node);
        &self.code.text[start as usize..end as usize]
    }

    fn range(&self, node: P<SyntaxNode>) -> (u32, u32) {
        self.visible.range(self.file, node)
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
                | SyntaxKind::AsExpression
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
            SyntaxKind::ParenthesizedExpression | SyntaxKind::NonNullExpression => {
                parent = node.parent();
            }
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

/// What an input is given, to infer the type parameters of its class.
enum Given {
    Code(String),
    /// A `#name` whose type can be unknown here.
    Reference(String),
    /// What needs the element itself.
    Circular,
}

/// The global interfaces for what can be on an element, and what selectors see of it.
struct Classes {
    component: Vec<String>,
    directives: Vec<String>,
    /// Those of the directives whose attribute is one of HTML, too.
    native: Vec<String>,
    tokens: Vec<String>,
    /// Whether an attribute that leads to a directive has a value that tells its type parameters.
    is_telling: bool,
    /// The same for one without brackets. It tells little, so only a `#name` asks.
    is_text_telling: bool,
}

struct Writer<'a> {
    source: &'a str,
    options: Options,
    code: Code,
    /// What the template can have of the classes that its file declares, if that is a test.
    own: Vec<OwnClass>,
    /// Generated ranges to look for names of the component in.
    expressions: Vec<(u32, u32)>,
    /// Those that have none, and without which the syntax is still right, see `Visible`.
    hidden: Vec<Range<u32>>,
    /// The conditions around the position, as statements that leave a function if they do not hold, and how many names
    /// were declared before them.
    guards: Vec<(String, usize)>,
    /// The names that the blocks around the position declare.
    declared: Vec<&'a str>,
    /// What the names of the types and instances of elements start with, by the place of the element, if they are
    /// already declared where the view starts, for a `#name`. And whether there is an instance of the directives.
    declared_classes: FxHashMap<u32, (String, bool)>,
    /// Where the values start of inputs that need their own element, by way of its `#name`.
    circular: FxHashSet<u32>,
    /// Variables around the position with names that TypeScript does not allow. They get a prefix.
    reserved: Vec<Span>,
    /// Declarations for after the class.
    shared: Vec<String>,
    /// The names around the position, by the block or template that declares them.
    scopes: Vec<Scope<'a>>,
    /// Whether the position is in `track`, which cannot use all of them.
    is_track: bool,
    /// Whether the position is in an event handler, which runs after every `@let` has its value.
    is_handler: bool,
    /// The names in the expression that is written that Angular does not allow there, and the code around each.
    misused: Vec<(Span, String, &'static str)>,
    found: Found<'a>,
}

impl<'a> Writer<'a> {
    fn new(source: &'a str, options: Options) -> Self {
        Writer {
            source,
            options,
            code: Code::default(),
            own: Vec::new(),
            expressions: Vec::new(),
            hidden: Vec::new(),
            guards: Vec::new(),
            declared: Vec::new(),
            declared_classes: FxHashMap::default(),
            circular: FxHashSet::default(),
            reserved: Vec::new(),
            shared: Vec::new(),
            scopes: vec![Scope::default()],
            is_track: false,
            is_handler: false,
            misused: Vec::new(),
            found: Found::default(),
        }
    }

    /// Writes the declarations that expressions use, and returns where they end.
    fn helpers(&mut self) -> usize {
        self.code.push(HELPERS);
        self.code.push(angular_types::helpers(self.options));
        self.code.text.len()
    }

    /// Writes code that is not searched for names of the component, see `hidden`.
    fn hidden(&mut self, text: &str) {
        let start = self.code.len();
        self.code.push(text);
        self.hide(start);
    }

    /// Notes that what was written since `start` is not searched for names of the component.
    fn hide(&mut self, start: u32) {
        let end = self.code.len();
        match self.hidden.last_mut() {
            Some(last) if last.end == start => last.end = end,
            _ => self.hidden.push(start..end),
        }
    }

    /// Writes `const name`.
    fn write_name(&mut self, name: Span) {
        self.code.push("const ");
        let text = name.text(self.source);
        self.reserve(name);
        if self.is_reserved(text) || OPERATORS.contains(&text) {
            self.code.mapped(&format!("__VLS_{text}"), name, Kind::ALIAS, Feature::All);
        } else {
            self.code.copy(self.source, name, Feature::All);
        }
        self.type_hint(name);
        self.declared.push(text);
    }

    /// After a name without a type: where the hint with the type is.
    fn type_hint(&mut self, name: Span) {
        self.code.mapped(
            " ",
            Span { start: name.end, end: name.end },
            Kind::ATOM,
            Feature::InlayHints,
        );
    }

    /// Notes that a variable has another name in the code, if it needs one.
    fn reserve(&mut self, name: Span) {
        let text = name.text(self.source);
        if KEYWORDS.contains(&text) || STRICT_KEYWORDS.contains(&text) {
            self.reserved.push(name);
        }
    }

    /// Whether it is a variable that has another name in the code.
    fn is_reserved(&self, word: &str) -> bool {
        self.reserved.iter().any(|name| name.text(self.source) == word)
    }

    /// Where names in an expression need a prefix, and which: variables, or members of the component.
    fn prefixes(&self, text: &str) -> Vec<(usize, &'static str)> {
        let names = keyword_names(text, |word| KEYWORDS.contains(&word) || self.is_reserved(word));
        let names = names
            .into_iter()
            .map(|(at, word)| (at, if self.is_reserved(word) { "__VLS_" } else { "this." }));
        names.collect()
    }

    fn copy(&mut self, span: Span) {
        let start = self.code.len();
        let mut from = span.start;
        let misused = std::mem::take(&mut self.misused);
        for (name, before, after) in &misused {
            if name.start < from || span.end < name.end {
                continue;
            }
            self.copy_part(Span { start: from, end: name.start });
            self.code.push(before);
            self.copy_part(*name);
            self.code.push(after);
            from = name.end;
        }
        self.misused = misused;
        self.copy_part(Span { start: from, end: span.end });
        self.expressions.push((start, self.code.len()));
    }

    fn copy_part(&mut self, span: Span) {
        let mut from = span.start as usize;
        for (name, prefix) in self.prefixes(span.text(self.source)) {
            let at = span.start as usize + name;
            self.code.copy(self.source, Span::new(from, at), Feature::All);
            from = at;
            if prefix == "this." {
                // A problem with the whole name starts here.
                self.code.mapped(prefix, Span::new(at, at), Kind::ATOM, Feature::InlayHints);
            } else {
                from += self.source[at..].find(|c| !is_word(c)).unwrap_or(self.source.len() - at);
                let name = Span::new(at, from);
                let text = format!("{prefix}{}", name.text(self.source));
                self.code.mapped(&text, name, Kind::ALIAS, Feature::All);
            }
        }
        self.code.copy(self.source, Span::new(from, span.end as usize), Feature::All);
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

    /// In handlers Angular has no pipes: a `|` stays what it is, which is an error, too.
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
                let expression = if closers.is_empty() && has_pipes {
                    pipes_of(self.source, span)
                } else {
                    Expression { span, pipes: Vec::new() }
                };
                self.check_names(&expression);
                self.piped(&expression);
                match closers.strip_prefix(['"', '\'']) {
                    // The line break ends the string, which is a problem at the end of the expression. A quote would start
                    // another string.
                    Some(closers) if !text.ends_with('\\') => {
                        self.end(span, "\n");
                        self.code.push(closers);
                    }
                    _ => {
                        self.code.push("\n");
                        self.code.push(&closers);
                    }
                }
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
                // The type argument is not mapped: a problem in it, as without installed packages, would be shown here.
                self.code.mapped("__VLS_pipe_after", start, Kind::ATOM, Feature::None);
                self.code.push(&format!("<{}>", self.pipe_type(name)));
                self.code.mapped("()(", start, Kind::ATOM, Feature::None);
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
                let class = self.pipe_type(name);
                self.code.push("{}");
                self.hidden(&format!(" as __VLS_Types.__VLS_Transform<{class}>"));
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
                // In parentheses it gets no hint with the name of a parameter: it is not where arguments are. Around no
                // value they would be a problem of their own.
                let value = given.span.trimmed(self.source);
                let has_value = i == 0 && is_typed && value.start < value.end;
                if has_value {
                    let start = Span { end: value.start, ..value };
                    self.code.mapped("(", start, Kind::ATOM, Feature::None);
                }
                self.piped(given);
                if has_value {
                    let end = Span { start: value.end, ..value };
                    self.code.mapped(")", end, Kind::ATOM, Feature::None);
                }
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
        let hidden = std::mem::take(&mut self.hidden);
        let count = self.expressions.len();
        let expression = pipes_of(self.source, span);
        self.check_names(&expression);
        self.piped(&expression);
        self.expressions.truncate(count);
        self.hidden = hidden;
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
        self.declarations(None, nodes);
        self.nodes(nodes, "");
    }

    /// The type of the classes on an element for a `#name` at the start of its view. If the values of inputs tell the type
    /// parameters, their instance is declared here, for the element, too.
    fn referred(&mut self, element: &Element) -> String {
        let place = element.tag.start;
        if !self.declared_classes.contains_key(&place) {
            let mut classes = self.classes(element);
            classes.is_telling |= classes.is_text_telling;
            let given = self.given_to(element, &classes);
            if given.is_empty() && classes.component.is_empty() {
                let all = classes.component.iter().chain(&classes.directives);
                return format!(
                    "__VLS_Types.__VLS_Found<{}, {}>",
                    union(all),
                    union(&classes.tokens)
                );
            }
            let prefix = format!("__VLS_At{}_", self.code.len());
            // Without inputs a component has the defaults of its type parameters.
            self.declare_classes(&prefix, &classes, Some(&given));
            let is_made = classes.is_telling && !given.is_empty();
            self.declared_classes.insert(place, (prefix, is_made));
        }
        let (prefix, _) = &self.declared_classes[&place];
        format!("{prefix}Component | {prefix}Directives")
    }

    /// Declares an element's `#name`: the component, or what `value` names in `exportAs`, or else the element itself.
    fn reference(&mut self, element: &Element, name: Span, value: Option<Span>) {
        if !self.options.has(Options::FULL)
            && (value.is_some() || is_own_name(element.tag.text(self.source)))
        {
            self.write_name(name);
            self.code.push(" = {} as any;\n");
            return;
        }
        let tag = element.tag.text(self.source);
        let classes = self.referred(element);
        // One that is `any` keeps its type for the cursor, see `Adapter`.
        let is_element = self.options.has(Options::ELEMENTS);
        let is_any = !self.options.has(Options::FULL)
            || !is_element
                && exported_name(self.source, value).is_none()
                // It can be a component with an attribute for a selector.
                && selected(self.source, element)
                    .iter()
                    .all(|(name, _)| is_native(self.source, element, name))
                && tag != "ng-template" && !tag.contains('-');
        let target = if let Some(exported) = exported_name(self.source, value) {
            let key = quoted(&exported);
            let tokens = union(&self.classes(element).tokens);
            let found = |kind| {
                format!(
                    "__VLS_Types.__VLS_Found<{}, {tokens}>",
                    quoted(&interface(kind, &exported))
                )
            };
            let (hosted, others) = (found("Hosted"), found("Export"));
            format!(
                "__VLS_Types.__VLS_Exporting<{classes}, {key}> | __VLS_Types.__VLS_Hosted<{hosted}, {classes}> | {others}, any"
            )
        } else {
            let own = match tag {
                "ng-template" => "__VLS_Types.__VLS_TemplateRef".to_string(),
                // It can be a component whose selector is not known here.
                _ if tag.contains('-') && (tag != "ng-container" || !is_element) => {
                    "any".to_string()
                }
                _ => format!("__VLS_Types.__VLS_Dom<{}>", quoted(tag)),
            };
            format!("__VLS_Types.__VLS_Components<{classes}>, {own}")
        };
        self.write_name(name);
        // TypeScript has no hint for the type of an assertion.
        let (before, after) = if is_any { (QUIET, ")") } else { ("", "") };
        self.code.push(&format!(" = {before}__VLS_typed"));
        self.hidden(&format!("<__VLS_Types.__VLS_Reference<{target}>>"));
        self.code.push(&format!("(){after};\n"));
    }

    /// Writes what is in a view, an element, or the block `parent`.
    fn nodes(&mut self, nodes: &[Node], parent: &str) {
        self.check_blocks(nodes, parent);
        // The conditions before an `@else`.
        let mut chain: Vec<String> = Vec::new();
        // Those that it is in, for the values with a name.
        let mut blocks = 0;
        // The blocks of the `@error` before the node that are still open, for the next one.
        let mut open = 0;
        for node in nodes {
            if !matches!(node, Node::Block { name: "else" | "else if", .. }) {
                self.code.push(&"}\n".repeat(std::mem::take(&mut blocks)));
            }
            if let Node::Block { name: "boundary error", parameters, children, .. } = node {
                open += self.boundary_error(*parameters, children);
                continue;
            }
            self.code.push(&"}\n".repeat(std::mem::take(&mut open)));
            match node {
                Node::Interpolation(span) => self.statement(*span),
                Node::Text(_) => {}
                Node::Element(element) => self.element(element),
                // It is declared where the view starts.
                Node::Block { name: "let", parameters, .. } => self.after_let(*parameters),
                Node::Block { name, head, parameters, children, .. } => {
                    let scope = (self.reserved.len(), self.scopes.len());
                    let has_content = head.text(self.source).ends_with('{');
                    self.block(name, *parameters, children, has_content, &mut chain, &mut blocks);
                    self.reserved.truncate(scope.0);
                    self.scopes.truncate(scope.1);
                }
            }
        }
        self.code.push(&"}\n".repeat(blocks));
        self.code.push(&"}\n".repeat(open));
    }

    /// Writes `@error (let e = $error; when condition)` after `@boundary`, and returns how many blocks it leaves open: the
    /// next one is shown if the condition does not hold.
    ///
    /// shortcut: that one sees the names of this one, too, which matters if it uses one by mistake.
    fn boundary_error(&mut self, parameters: Option<Span>, children: &[Node]) -> usize {
        let declared = self.declared.len();
        let scopes = self.scopes.len();
        self.open_scope("boundary error");
        self.code.push("{\n");
        for (name, value) in BOUNDARY_VARIABLES {
            self.code.push(&format!("const {name} = {value};\n"));
            self.add_variable(name, false);
        }
        let mut condition = None;
        for part in self.statements_of(parameters) {
            let part = part.trimmed(self.source);
            let text = part.text(self.source);
            let after = |word| {
                let rest: &str = text.strip_prefix(word)?;
                rest.starts_with(char::is_whitespace)
                    .then(|| Span::new(part.end as usize - rest.len(), part.end as usize))
            };
            if let Some(value) = after("when") {
                condition = Some(value);
                continue;
            }
            for variable in split_top_level(self.source, after("let").unwrap_or(part), b',') {
                let text = variable.text(self.source);
                let (name, value) = text.split_once('=').unwrap_or((text, "$error"));
                let start = variable.start as usize;
                let name = Span::new(start, start + name.len()).trimmed(self.source);
                let is_known = BOUNDARY_VARIABLES.iter().any(|(name, _)| *name == value.trim());
                self.constant(name, if is_known { value.trim() } else { "{} as any" });
            }
        }
        if let Some(condition) = condition {
            self.code.push("if ");
            self.expression(condition);
            self.code.push(" ");
        }
        self.code.push("{\n");
        let start = self.code.len();
        self.view(children);
        self.end_view(start);
        self.code.push("}\n");
        self.declared.truncate(declared);
        self.scopes.truncate(scopes);
        if condition.is_none() {
            self.code.push("}\n");
            return 0;
        }
        self.code.push("else {\n");
        2
    }

    fn block(
        &mut self,
        name: &str,
        parameters: Option<Span>,
        children: &[Node],
        has_content: bool,
        chain: &mut Vec<String>,
        blocks: &mut usize,
    ) {
        let declared = self.declared.len();
        match name {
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
                self.open_scope(name);
                if condition.is_some() && !aliases.is_empty() {
                    self.code.push("if (__VLS_value) {\n");
                    self.aliases(&aliases, "__VLS_value");
                }
                self.open_view();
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
                for name in LOOP_VARIABLES {
                    if self.add_variable(name, name == "$index") {
                        let value = loop_variable(&name[1..]);
                        self.code.push(&format!("const {name} = {value};\n"));
                    }
                }
                let mut keys = Vec::new();
                // With the space at the end: after `track ` completion asks for what is still to be written.
                for part in parts.iter().skip(1) {
                    let part = Span { start: part.trimmed(self.source).start, ..*part };
                    let text = part.text(self.source);
                    if text.starts_with("let ") {
                        let list = Span { start: part.start + 4, end: part.end };
                        for declaration in split_top_level(self.source, list, b',') {
                            self.declaration(declaration);
                        }
                    } else if text.starts_with("track") {
                        keys.push(Span { start: part.start + 5, end: part.end });
                    }
                }
                let start = self.code.len();
                self.declarations(None, children);
                self.end_view(start);
                self.is_track = true;
                for key in keys {
                    // That there is none is a problem of its own.
                    self.key(key);
                }
                self.is_track = false;
                let start = self.code.len();
                self.nodes(children, "");
                self.end_view(start);
                self.code.push("}\n}\n}\n");
            }
            "switch" => {
                self.code.push("switch ");
                match parameters {
                    Some(span) => self.expression(span),
                    None => self.code.push("(0 as any)"),
                }
                self.code.push(" {\n");
                self.nodes(children, "switch");
                let last = children.iter().find_map(|node| match node {
                    Node::Block { name: "default never", parameters, .. } => Some(*parameters),
                    _ => None,
                });
                if let Some(value) = last {
                    self.no_other_case(parameters, value);
                }
                self.code.push("}\n");
            }
            "default never" => {}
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
                self.code.push(":\n");
                // The next case is for this one, too, if it has no content.
                if has_content {
                    self.code.push("{\n");
                    self.open_scope(name);
                    let start = self.code.len();
                    self.view(children);
                    self.end_view(start);
                    self.code.push("break;\n}\n");
                }
            }
            _ => {
                // `@defer (when condition; prefetch when condition)`
                for part in self.statements_of(parameters) {
                    let part = Span { start: part.trimmed(self.source).start, ..part };
                    let mut words = part.text(self.source).split_whitespace();
                    let mut first = words.next();
                    if matches!(first, Some("prefetch" | "hydrate")) {
                        first = words.next();
                    }
                    if first == Some("when")
                        && let Some(at) = part.text(self.source).find("when")
                    {
                        self.code.push("if ");
                        self.expression(Span::new(part.start as usize + at + 4, part.end as usize));
                        self.code.push(" {}\n");
                    }
                }
                self.code.push("{\n");
                self.open_scope(name);
                let start = self.code.len();
                self.view(children);
                // The parts of `@defer` are checked with what it is in.
                if matches!(name, "empty" | "boundary" | "content") {
                    self.end_view(start);
                }
                self.code.push("}\n");
            }
        }
        self.declared.truncate(declared);
    }

    /// Writes what `@default never;` or `@default never(value);` says: that no value is left after the other cases.
    fn no_other_case(&mut self, switched: Option<Span>, value: Option<Span>) {
        let Some(place) = value.or(switched) else {
            return;
        };
        self.code.push("default: { const ");
        self.code.mapped("__VLS_never", place.trimmed(self.source), Kind::ATOM, Feature::None);
        self.code.push(": never = ");
        if let Some(value) = value {
            self.statement(value);
        } else {
            // Its own problems are those of the `@switch`.
            let text = self.repeated(place).unwrap_or_else(|| "null! as never".to_string());
            let start = self.code.len();
            self.code.push(&text);
            self.expressions.push((start, self.code.len()));
            self.code.push(";\n");
        }
        // Without this it would be reported as not used, at what it is mapped to.
        self.code.push("__VLS_never;\n}\n");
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
        self.expression(condition);
        self.code.push(";\n");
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
            if is_identifier(name.text(self.source)) && self.declare(name, false) {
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
        if is_identifier(name.text(self.source)) && self.declare(name, value == "index") {
            self.code.push(&format!(" = {};\n", loop_variable(value)));
        }
    }

    /// Opens the two blocks of a loop over `item of list`.
    fn each(&mut self, head: Option<Span>) {
        self.code.push("{\n");
        let parts = head.and_then(|head| {
            let head = without_parentheses(self.source, head);
            let text = head.text(self.source);
            let length = text.find(|c| !is_word(c)).unwrap_or(text.len());
            let after = text[length..].trim_start();
            let list =
                after.strip_prefix("of").filter(|list| list.starts_with(char::is_whitespace))?;
            let start = head.start as usize;
            let item = Span::new(start, start + length);
            is_identifier(item.text(self.source))
                .then(|| (item, Span::new(head.end as usize - list.len(), head.end as usize)))
        });
        if let Some((item, list)) = parts {
            // The list is not about the item, which can have a name in it.
            self.code.push("const __VLS_list = ");
            self.expression(list);
            self.code.push("!;\n");
            self.open_scope("for");
            // TypeScript has no hint for a variable of the loop itself.
            self.code.push("for (const __VLS_item of ");
            // That it cannot be iterated is a problem of the whole list.
            // If nothing is known about the component, a pipe that gets a member of it returns `unknown`.
            let place = list.trimmed(self.source);
            let code = "__VLS_list as __VLS_List<typeof __VLS_list>";
            self.code.mapped(code, place, Kind::ATOM, Feature::None);
            self.code.push(") {\n");
            let start = self.code.text.len() + "const ".len();
            self.declare(item, true);
            let name = self.code.text[start..].trim().to_string();
            self.code.push("= __VLS_item;\n");
            // For TypeScript a variable of a loop can be without a use if its name starts like this.
            if name.starts_with('_') {
                self.code.push(&format!("void {name};\n"));
            }
        } else {
            if let Some(head) = head {
                self.statement(head);
            }
            self.open_scope("for");
            self.code.push("{\n");
        }
        self.code.push("{\n");
    }

    /// Opens the blocks of `*ngIf="..."`, `*ngFor="..."` and the like, and returns how many.
    fn structural(&mut self, name: Span, value: Option<Span>) -> usize {
        let source = self.source;
        let directive = &name.text(source)[1..];
        let Microsyntax { inputs, variables, .. } = microsyntax(source, directive, value);
        let is_written = |value: Span| !value.text(source).trim().is_empty();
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
                let condition = find("").map(|i| inputs[i].1);
                let Some(condition) = condition.filter(|&condition| is_written(condition)) else {
                    self.code.push("{\n");
                    for &(_, value) in &inputs {
                        self.key(value);
                    }
                    self.open_structural(&variables);
                    for variable in &variables {
                        self.constant(variable.name, "{} as any");
                    }
                    return 1;
                };
                // Like in Angular, they are not about the names or what the condition says.
                for &(_, value) in &inputs[1..] {
                    self.key(value);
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
                self.open_structural(&variables);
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
                let list = find("Of").filter(|&list| is_written(inputs[list].1));
                if let Some(list) = list {
                    self.code.push("const __VLS_list = ");
                    self.statement(inputs[list].1);
                }
                for (i, &(_, value)) in inputs.iter().enumerate() {
                    if Some(i) != list {
                        self.key(value);
                    }
                }
                self.open_structural(&variables);
                let mut items = variables.iter().filter(|variable| variable.member == "$implicit");
                let item = items.next().filter(|v| is_identifier(v.name.text(source)));
                if let Some(item) = item
                    && list.is_some()
                {
                    self.code.push("for (");
                    self.declare(item.name, false);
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
        let mut host = vec!["ng-template".to_string()];
        host.extend(names.iter().map(|name| angular_selector::attribute(name, "")));
        let classes: Vec<_> =
            names.iter().flat_map(|name| self.directives_of(name, &host)).collect();
        let names = names.join(" ");
        let name = interface("Directive", &names);
        let types = format!("{name}_class");
        self.share(format!(
            "type {types} = __VLS_Types.__VLS_Or<__VLS_Types.__VLS_Found<{}, {}>, any>;\n",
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
        self.make(&made, &types, (!given.is_empty()).then_some(&*given));
        for (input, value) in inputs {
            self.accept(
                &format!("__VLS_Types.__VLS_Input<never, {made}, {}>", quoted(input)),
                *value,
                "\"\"",
            );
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
        self.open_structural(variables);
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
                "const __VLS_context = {quiet}{name}_infer(null! as __VLS_Types.__VLS_Instance<{made}>));\n"
            ));
        }
        // What is known in the template is not after it.
        self.code.push("if (__VLS_shown) {\n");
        let has_conditions = !conditions.is_empty();
        for (input, text) in conditions {
            let stop = format!("{}_stop", interface("Directive", &format!("{names} {input}")));
            let input = quoted(input);
            self.share(format!(
                "declare const {stop}: __VLS_Types.__VLS_Stop<{types}, {input}>;\n"
            ));
            self.share(format!("const {stop}_is = __VLS_guard<{types}, {input}>();\n"));
            let guard = format!(
                "if (!({text}\n)) {stop}();\nif (!{stop}_is(null! as __VLS_Types.__VLS_Instance<{made}>, ({text}\n))) __VLS_never();\n"
            );
            let start = self.code.len();
            self.code.push(&guard);
            self.expressions.push((start, self.code.len()));
            self.guards.push((guard, self.declared.len()));
        }
        // The conditions are not about the variables.
        self.code.push(if has_conditions { "{\n" } else { "" });
        let start = self.code.len();
        for Variable { name, member, key, .. } in variables {
            if !is_identifier(name.text(source)) {
                continue;
            }
            if !self.declare(*name, false) {
                continue;
            }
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
        if is_identifier(name.text(self.source)) && self.declare(name, false) {
            self.code.push(&format!(" = {value};\n"));
        }
    }

    fn element(&mut self, element: &Element) {
        let source = self.source;
        let tag = element.tag.text(source);
        let depth = self.guards.len();
        let scope = (self.declared.len(), self.reserved.len(), self.scopes.len());
        let structural =
            element.attributes.iter().find(|(name, _)| name.text(source).starts_with('*'));
        let mut blocks = if let Some(&(name, value)) = structural {
            self.structural(name, value)
        } else {
            self.code.push("{\n");
            1
        };
        let start = self.code.len();
        let is_view = structural.is_some() || matches!(tag, "ng-template" | "ng-content");
        if structural.is_some() && tag == "ng-template" {
            // What is in it is a view of its own, inside of this one.
            self.declarations(Some(element), &[]);
        } else if structural.is_some() {
            self.declarations(Some(element), element.bound_children());
        }
        if tag == "ng-container" {
            // As in Angular's language server: it is no element, and has the type of those without one of their own.
            let start = self.code.len();
            self.code.push("globalThis.");
            self.code.mapped("HTMLElement", element.tag, Kind::ATOM, Feature::Definition);
            self.code.push(".");
            self.code.mapped("prototype", element.tag, Kind::ATOM, Feature::TypeDefinition);
            self.code.push(";\n");
            // There can be no types of the DOM.
            self.code.unchecked.push(start..self.code.len());
        } else if is_own_name(tag) {
            let start = self.code.len();
            // `svg:rect` has none: there it is an element of the browser.
            let own = (!self.own.is_empty()).then(|| self.classes(element).component);
            let own = own.and_then(|own| own.into_iter().next());
            let component = own.unwrap_or_else(|| interface("Component", tag));
            self.code.push(&format!("({{}} as __VLS_Types.__VLS_Lookup<\"{component}\">)."));
            self.code.mapped("tag", element.tag, Kind::ATOM, LINK);
            self.code.push(";\n");
            self.hide(start);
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
            self.nodes(element.bound_children(), "");
            return;
        }
        if structural.is_none() || tag == "ng-template" {
            // The variables are not those that its own attributes can have.
            self.code.push("{\n");
            blocks += 1;
            self.open_scope(tag);
            if tag == "ng-template" {
                self.template_variables(element);
            }
            let start = self.code.len();
            self.view(element.bound_children());
            if tag == "ng-template" {
                self.end_view(start);
            }
        } else {
            self.nodes(element.bound_children(), "");
        }
        if structural.is_some() {
            self.end_view(start);
        }
        self.code.push(&"}\n".repeat(blocks));
        self.guards.truncate(depth);
        self.declared.truncate(scope.0);
        self.reserved.truncate(scope.1);
        self.scopes.truncate(scope.2);
    }

    /// Declares the variables of `<ng-template let-name="key">`.
    fn template_variables(&mut self, element: &Element) {
        let mut variables = Vec::new();
        for &(name, value) in &element.attributes {
            if name.text(self.source).starts_with("let-") {
                let end = value.filter(|value| value.start > name.end).map_or(name.end, |value| {
                    let quote = self.source[value.end as usize..].starts_with(['"', '\'']);
                    value.end + u32::from(quote)
                });
                variables.push(Variable {
                    name: Span { start: name.start + 4, end: name.end },
                    member: String::new(),
                    key: None,
                    whole: Span { start: name.start, end },
                });
            }
        }
        self.check_variables(&variables);
        for variable in variables {
            self.constant(variable.name, "{} as any");
        }
    }

    /// Starts the view of a structural directive.
    fn open_structural(&mut self, variables: &[Variable]) {
        self.open_scope("*");
        self.check_variables(variables);
    }

    /// Refers to the member of a component or directive that an attribute in brackets names. `classes` is the type of
    /// those on the element, see `hosts`.
    fn member(&mut self, classes: &str, attribute: Span, brackets: u32) {
        let name = Span { start: attribute.start + brackets, end: attribute.end - brackets };
        if name.start < name.end && is_identifier(name.text(self.source)) {
            let start = self.code.len();
            self.code.push(&format!("({{}} as __VLS_Types.__VLS_Members<{classes}>)."));
            self.code.copy(self.source, name, LINK);
            self.code.push(";\n");
            self.hide(start);
        }
    }

    /// The code of a value that an input is given, see `Given`.
    fn given_value(&mut self, value: Span) -> Option<Given> {
        if self.circular.contains(&value.start) {
            return Some(Given::Circular);
        }
        let code = self.repeated(value)?;
        if self.is_reference(value.text(self.source).trim()) {
            return Some(Given::Reference(code));
        }
        let end = if self.keeps_null(value) { "" } else { "!" };
        Some(Given::Code(format!("({code}\n){end}")))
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
    fn make(&mut self, name: &str, classes: &str, given: Option<&[(String, Given)]>) {
        let Some(given) = given else {
            self.hidden(&format!("type {name} = {classes};\n"));
            return;
        };
        // Only types are hidden: after a mistake, the code around it decides where the parser goes on.
        self.hidden(&format!("type {name}_of = {classes};\n"));
        self.code.push(&format!("const {name}_made = __VLS_make"));
        self.hidden(&format!("<{name}_of>"));
        self.code.push("()({ ");
        self.hidden(&format!("...__VLS_unset<{name}_of>(), "));
        let is_bound = |value: &Given| !matches!(value, Given::Code(code) if code.starts_with('"'));
        let bound = given.iter().filter(|(_, value)| is_bound(value)).count();
        for (key, value) in given {
            let entry = self.code.len();
            self.code.push(&format!("{}: ", quoted(key)));
            let start = self.code.len();
            match value {
                Given::Code(code) => {
                    self.code.push(code);
                    self.expressions.push((start, self.code.len()));
                }
                // One that is not known has `any` for the parameters, like the type that Angular has for it.
                Given::Circular => {
                    self.code.push(&format!(
                        "null! as __VLS_Types.__VLS_InputOf<{name}_of, {}>",
                        quoted(key)
                    ));
                }
                Given::Reference(code) => {
                    let code = code.trim();
                    // If another value tells the same parameter something else, the checker takes the first of the two,
                    // and that is not always the one that it takes for Angular. So only an element or a template tells
                    // something then.
                    let known = if bound > 1 {
                        "{ nodeType: any } | { createEmbeddedView: any }"
                    } else {
                        "unknown"
                    };
                    let any = format!("__VLS_Types.__VLS_InputOf<{name}_of, {}>", quoted(key));
                    self.code.push(&format!(
                        "null! as (__VLS_Types.__VLS_Any<typeof {code}> extends true ? {any} : typeof {code} extends {known} ? typeof {code} : {any})"
                    ));
                }
            }
            self.code.push(", ");
            if !matches!(value, Given::Code(_)) || !is_bound(value) {
                self.hide(entry);
            }
        }
        self.code.push("});\n");
        self.hidden(&format!(
            "type {name} = __VLS_Types.__VLS_Typed<{name}_of, typeof {name}_made>;\n"
        ));
    }

    /// The global interfaces that a name on an element leads to, where `known` has the classes of the project.
    fn interfaces(&self, token: &str, known: String, tokens: &[String]) -> Vec<String> {
        let own: Vec<&OwnClass> = self.own.iter().filter(|own| own.has(token, tokens)).collect();
        // shortcut: a template that also imports the one of the project has less to check and to rename; if tests do that,
        // the names of the imports have to lead to their classes here.
        let is_known = !own.iter().any(|own| own.stands_in(token, tokens));
        // The element's name only leads to what is its component. The others are on it, too.
        let is_wanted = |own: &&OwnClass| {
            !is_element(token) || own.is_component || own.stands_in(token, tokens)
        };
        let own = own.into_iter().filter(is_wanted).map(|own| own.interface.clone());
        own.chain(is_known.then_some(known)).collect()
    }

    fn directives_of(&self, name: &str, tokens: &[String]) -> Vec<String> {
        let token = angular_selector::attribute(name, "");
        self.interfaces(&token, interface("Directive", name), tokens)
    }

    fn classes(&self, element: &Element) -> Classes {
        let source = self.source;
        let selected = selected(source, element);
        let tag = local_name(element.tag.text(source));
        let mut directives = vec![any_element(), interface("Element", tag)];
        let mut component = Vec::new();
        let tokens = tokens(source, element, &selected);
        let own = if is_own_name(tag) { &mut component } else { &mut directives };
        own.extend(self.interfaces(tag, interface("Component", tag), &tokens));
        let mut native = Vec::new();
        for (name, _) in &selected {
            let found = self.directives_of(name, &tokens);
            if is_native(source, element, name) {
                native.extend(found.iter().cloned());
            }
            directives.extend(found);
        }
        // Those that no name leads to: `.wide`, `:not(p)`.
        for own in self.own.iter().filter(|own| own.matches(&tokens).next().is_some()) {
            if !component.contains(&own.interface) && !directives.contains(&own.interface) {
                directives.push(own.interface.clone());
            }
        }
        // Of the attributes that lead to directives, those without brackets have strings, which tell little.
        let is_telling = selected.iter().any(|(name, _)| {
            let mut names = element.attributes.iter().map(|(name, _)| name.text(source));
            names.any(|text| bound(text).is_some_and(|(key, _)| key == *name))
        });
        Classes {
            component,
            directives,
            native,
            tokens,
            is_telling,
            is_text_telling: selected.iter().any(|(name, _)| {
                let mut names = element.attributes.iter().map(|(name, _)| name.text(source));
                !is_native(source, element, name) && names.any(|text| text == *name)
            }),
        }
    }

    /// The values that tell the type parameters of the classes, see `given`. The generated code of every template stays in
    /// memory, so it has no call that can tell nothing.
    fn given_to(&mut self, element: &Element, classes: &Classes) -> Vec<(String, Given)> {
        if classes.is_telling || !classes.component.is_empty() {
            self.given(element)
        } else {
            Vec::new()
        }
    }

    /// Declares the types `Host`, `Component` and `Directives` of an element, with `prefix` before the names.
    fn declare_classes(
        &mut self,
        prefix: &str,
        classes: &Classes,
        given: Option<&[(String, Given)]>,
    ) {
        self.hidden(&format!("type {prefix}Host = {};\n", union(&classes.tokens)));
        let found = |names: &[String]| {
            format!(
                "__VLS_Types.__VLS_With<__VLS_Types.__VLS_Found<{}, {prefix}Host>>",
                union(names)
            )
        };
        let own = given.filter(|_| !classes.component.is_empty());
        self.make(&format!("{prefix}Component"), &found(&classes.component), own);
        let own = given.filter(|given| classes.is_telling && !given.is_empty());
        self.make(&format!("{prefix}Directives"), &found(&classes.directives), own);
    }

    /// Declares the classes of everything that can be on the element, once for all of its attributes. Returns the
    /// directives whose inputs can be attributes without brackets.
    fn hosts(&mut self, element: &Element) -> Option<&'static str> {
        let source = self.source;
        let names = || element.attributes.iter().map(|(name, _)| name.text(source));
        let selected = selected(source, element);
        let tag = local_name(element.tag.text(source));
        let has_text = tag != "ng-content"
            && (is_own_name(tag)
                || selected.iter().any(|(name, _)| !is_native(source, element, name)))
            && names().any(is_text);
        if !has_text && !names().any(|name| name.starts_with(['[', '(']) || name.starts_with("on-"))
        {
            return None;
        }
        let mut classes = self.classes(element);
        let declared = self.declared_classes.get(&element.tag.start).cloned();
        let (prefix, is_made) = if let Some((prefix, is_made)) = declared {
            for name in ["Host", "Component", "Directives"] {
                self.hidden(&format!("type __VLS_{name} = {prefix}{name};\n"));
            }
            (prefix, is_made)
        } else {
            let given = self.given_to(element, &classes);
            let own = (!given.is_empty()).then_some(&*given);
            self.declare_classes("__VLS_", &classes, own);
            ("__VLS_".to_string(), classes.is_telling && !given.is_empty())
        };
        if !has_text {
            return None;
        }
        if classes.native.is_empty() {
            return Some("__VLS_Directives");
        }
        classes.directives.retain(|directive| !classes.native.contains(directive));
        let rest = format!(
            "__VLS_Types.__VLS_With<__VLS_Types.__VLS_Found<{}, __VLS_Host>>",
            union(&classes.directives)
        );
        let rest = if is_made {
            format!("__VLS_Types.__VLS_Typed<{rest}, typeof {prefix}Directives_made>")
        } else {
            rest
        };
        self.hidden(&format!("type __VLS_OfText = {rest};\n"));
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
        if is_own_name(tag) && !matches!(key, "class" | "id" | "style" | "slot" | "ngProjectAs") {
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
        self.code.push(&format!(
            " __VLS_Types.__VLS_Input<__VLS_Component, {directives}, {}>);\n",
            quoted(key)
        ));
        self.hide(start);
        // The type is still good for completion.
        if !is_checked || !self.options.has(Options::INPUTS) {
            self.code.unchecked.push(start..self.code.len());
        }
    }

    /// `[name]="value"`, `[(name)]="value"`
    fn input(&mut self, element: &Element, name: Span, value: Span) {
        let text = name.text(self.source);
        let (inner, brackets, check) = if let Some(inner) =
            text.strip_prefix("[(").and_then(|text| text.strip_suffix(")]"))
        {
            (inner, 2, "__VLS_Types.__VLS_TwoWay")
        } else if let Some(inner) = text.strip_prefix('[').and_then(|text| text.strip_suffix(']')) {
            (inner, 1, "__VLS_Types.__VLS_Input")
        } else {
            ("", 0, "")
        };
        let is_empty = value.text(self.source).trim().is_empty();
        let is_input = !inner.is_empty()
            && !inner.starts_with('@')
            && !["attr.", "class.", "style.", "animate."].iter().any(|p| inner.starts_with(p));
        if !is_input || is_empty && brackets == 2 {
            if is_empty && brackets != 2 {
                self.empty(value);
            } else {
                self.statement(value);
            }
            return;
        }
        let tag = element.tag.text(self.source);
        let classes = if is_own_name(tag) {
            "__VLS_Component".to_string()
        } else {
            let found = if self.own.is_empty() {
                vec![interface("Directive", inner)]
            } else {
                let selected = selected(self.source, element);
                self.directives_of(inner, &tokens(self.source, element, &selected))
            };
            format!("__VLS_Types.__VLS_Found<{}, __VLS_Host>", union(&found))
        };
        self.member(&classes, name, brackets);
        self.access(Span { start: name.start + brackets, end: name.end - brackets });
        self.accept(
            &format!("{check}<__VLS_Component, __VLS_Directives, {}>", quoted(inner)),
            value,
            if self.options.has(Options::NULLS) { "undefined" } else { "undefined!" },
        );
    }

    /// Whether Angular checks a value for an input as it is, without `!`: `null` has to fit, or the value is an object or
    /// array, whose parts have their problems then. `[a][0]` is taken for an array, too.
    fn keeps_null(&self, value: Span) -> bool {
        self.options.has(Options::NULLS)
            || value.text(self.source).trim_start().starts_with(['{', '['])
    }

    /// Writes a value that has to fit the type of an input. `nothing` is what the input gets without a value.
    fn accept(&mut self, input: &str, value: Span, nothing: &str) {
        let is_checked = self.options.has(Options::INPUTS);
        let accept = if is_checked { "__VLS_accept" } else { "__VLS_suggest" };
        // Without its name, `(a?)` would be the parameters of an arrow function.
        self.code.push(accept);
        self.hidden(&format!("<{input}>"));
        if value.text(self.source).trim().is_empty() {
            self.code.push("(");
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

    /// Assigns something to the member that is the input `name`: that member can be `private` or `readonly`.
    fn access(&mut self, name: Span) {
        let key = quoted(name.text(self.source));
        if self.options.has(Options::ACCESS) && is_identifier(name.text(self.source)) {
            self.code.push(&format!(
                "({{}} as __VLS_Types.__VLS_Or<__VLS_Types.__VLS_Held<__VLS_Component, {key}>, __VLS_Types.__VLS_Or<__VLS_Types.__VLS_Held<__VLS_Directives, {key}>, any>>)."
            ));
            self.code.copy(self.source, name, Feature::None);
            self.code.push(" = null!;\n");
        }
    }

    /// Writes the value of a key in `*ngIf="...; key value"`, which can be without one.
    fn key(&mut self, value: Span) {
        if value.text(self.source).trim().is_empty() {
            self.empty(value);
        } else {
            self.statement(value);
        }
    }

    /// The place of a value that is not there, which completion needs. It is no mistake.
    fn empty(&mut self, value: Span) {
        self.code.push("this.");
        self.code.copy(self.source, value, Feature::All);
        // A name keeps the syntax right. That there is no such member is nobody's problem.
        self.code.push("\n__VLS_nothing;\n");
    }

    /// Writes the function for an event whose `$event` is a `kind`. The target is a `target`, if that is known.
    fn handler(&mut self, kind: &str, name: Option<Span>, target: Option<&str>, value: Span) {
        self.code.push("__VLS_handler");
        self.hidden(&format!("<{kind}>"));
        self.code.push("(($event");
        if let Some(name) = name {
            self.type_hint(name);
        }
        self.code.push(") => {\n");
        if let Some(target) = target {
            self.hidden(&format!("__VLS_target<{target}>($event.target);\n"));
        }
        for (guard, at) in self.guards.clone() {
            if is_hidden(&guard, &self.declared[at..]) {
                continue;
            }
            let start = self.code.len();
            self.code.push(&guard);
            self.expressions.push((start, self.code.len()));
        }
        self.is_handler = true;
        self.content_with(value, false);
        self.is_handler = false;
        self.end(value, "}");
        self.code.push(");\n");
    }

    /// The class of a pipe, which in a test can be one of the same file.
    fn pipe_type(&self, name: &str) -> String {
        match self.own.iter().find(|own| own.pipe.as_deref() == Some(name)) {
            Some(own) => format!("__VLS_Types.__VLS_Lookup<{}>", quoted(&own.interface)),
            None => lookup("Pipe", name),
        }
    }

    /// The type of an event that is not the output of a class.
    fn event(&self, event: &str, tag: &str, is_for_cursor: bool) -> String {
        if event.starts_with("animate.") {
            return "__VLS_Types.__VLS_AnimationEvent".to_string();
        }
        if event.starts_with('@') {
            let is_checked = self.options.has(Options::OUTPUTS);
            let known = "import(\"@angular/animations\").AnimationEvent";
            return if is_checked { known } else { "any" }.to_string();
        }
        if !self.options.has(Options::EVENTS) && !is_for_cursor {
            return "any".to_string();
        }
        let (target, name) = event.split_once(':').unwrap_or(("", event));
        let events = event_map(target, tag);
        // For Angular `keyup.enter` is no `keyup`, but an event that it does not know.
        let known = format!(
            "__VLS_Types.__VLS_Event<{}, {events}, __VLS_Component | __VLS_Directives, __VLS_Host>",
            quoted(name)
        );
        // An element with a name of its own can have outputs that are not known here.
        if is_own_name(tag) {
            return format!("[__VLS_Component] extends [never] ? any : {known}");
        }
        known
    }

    /// Leads the name of an event to its type in the DOM, unless it is an output. Angular's language server goes to
    /// `addEventListener`, whose references are all events and all calls of it.
    fn event_name(&mut self, event: Span, tag: &str) {
        let text = event.text(self.source);
        let (target, name) = text.split_once(':').unwrap_or(("", text));
        let start = event.end as usize - name.len();
        // `keydown.enter`
        let key = name.split_once('.').filter(|(name, _)| matches!(*name, "keydown" | "keyup"));
        let listened = key.map_or(name, |(name, _)| name);
        // Those of the DOM have no capitals, and most outputs do: a type for each of these has its cost.
        if listened.is_empty() || !listened.bytes().all(|c| c.is_ascii_lowercase()) {
            return;
        }
        let from = self.code.len();
        self.code.push(&format!(
            "({{}} as __VLS_Types.__VLS_Unclaimed<__VLS_Component | __VLS_Directives, {}, {}>).",
            quoted(name),
            event_map(target, tag)
        ));
        let features = Feature::Definition | Feature::TypeDefinition | Feature::References;
        self.code.copy(self.source, Span::new(start, start + listened.len()), features);
        self.code.push(";\n");
        // The DOM does not know all events.
        self.code.unchecked.push(from..self.code.len());
    }

    fn attribute(&mut self, element: &Element, name: Span, value: Span) {
        let source = self.source;
        let text = name.text(source);
        if text.starts_with(['*', '#']) || reference_name(text).is_some() {
            return;
        }
        let event = text
            .strip_prefix('(')
            .and_then(|event| event.strip_suffix(')'))
            .or_else(|| text.strip_prefix("on-"));
        if let Some(event) = event {
            // In `(window:resize)` it is an output of the element's classes, too.
            let (elsewhere, public) = event.split_once(':').unwrap_or(("", event));
            let output = quoted(public);
            // Without content it can only be what listens. Angular knows that since 20.2.
            let tag = element.tag.text(source);
            // One that has the type `any` whatever it is keeps its type for the cursor, see `Adapter`.
            let is_own = is_own_name(tag);
            let is_any = !self.options.has(Options::OUTPUTS)
                && (is_own || !self.options.has(Options::EVENTS));
            let has_target = is_void(tag) && mentions(value.text(source), "target");
            let is_custom = is_own;
            let target = match elsewhere {
                "window" => "Window & typeof globalThis".to_string(),
                "document" => "Document".to_string(),
                _ => format!("HTMLElementTagNameMap[{}]", quoted(&tag.to_ascii_lowercase())),
            };
            let mut own = self.event(event, tag, is_any);
            if is_any && has_target {
                own = format!("({own}) & {{ target: {target} }}");
            }
            let output_type = if is_any {
                "__VLS_Types.__VLS_AnyEvent"
            } else if self.options.has(Options::OUTPUTS) {
                "__VLS_Types.__VLS_Output"
            } else {
                "__VLS_Types.__VLS_AnyOutput"
            };
            // `(name)` or `on-name`
            let (before, after) = if text.starts_with('(') { (1, 1) } else { ("on-".len(), 0) };
            let name = Span::new(name.start as usize + before, name.end as usize - after);
            if is_custom {
                self.member("__VLS_Component", name, 0);
            }
            self.event_name(name, tag);
            let kind = format!("{output_type}<__VLS_Component, __VLS_Directives, {output}, {own}>");
            self.handler(
                &kind,
                Some(name),
                (has_target && !is_any && self.options.has(Options::EVENTS)).then_some(&*target),
                value,
            );
        } else if text.starts_with('[') || text.starts_with("bind-") {
            // An animation can be named without a state.
            if !value.text(source).trim().is_empty() || !text.starts_with("[@") {
                self.input(element, name, value);
            }
        } else {
            // `title="{{ name }}"`
            for expression in interpolations(source, value) {
                self.statement(expression);
            }
        }
    }
}

/// The type with the events of what listens.
fn event_map(target: &str, tag: &str) -> &'static str {
    match (target, tag) {
        ("window", _) => "WindowEventMap",
        ("document", _) => "DocumentEventMap",
        (_, "video") => "HTMLVideoElementEventMap",
        (_, "audio") => "HTMLMediaElementEventMap",
        (_, "body") => "HTMLBodyElementEventMap",
        _ => "HTMLElementEventMap",
    }
}

/// The head of a loop, which Angular lets one write in parentheses.
fn without_parentheses(source: &str, head: Span) -> Span {
    let mut head = head.trimmed(source);
    while let text = head.text(source)
        && text.starts_with('(')
        && text.ends_with(')')
        && text.len() > 1
    {
        head = Span { start: head.start + 1, end: head.end - 1 }.trimmed(source);
    }
    head
}

/// Whether an attribute of this name is no binding, declaration or note for translators.
fn is_text(name: &str) -> bool {
    !name.starts_with(['[', '(', '*', '#', '@'])
        && name != "i18n"
        && !["bind-", "bindon-", "on-", "let-", "ref-", "i18n-"]
            .iter()
            .any(|prefix| name.starts_with(prefix))
}

fn is_html_attribute(name: &str) -> bool {
    HTML_ATTRIBUTES.contains(&name) || MORE_ATTRIBUTES.contains(&name)
}

/// Whether an attribute of an element is one that HTML has, too. The directive that it leads to may not be in scope.
fn is_native(source: &str, element: &Element, name: &str) -> bool {
    is_html_attribute(name)
        && element.attributes.iter().any(|(written, _)| written.text(source) == name)
}

/// Whether an element's name is not one of HTML, so that only a component or directive tells what it has: `<app-card>` and
/// `<markdown>`.
fn is_own_name(tag: &str) -> bool {
    tag.contains('-') || !is_native_tag(tag) && !is_native_tag(&tag.to_ascii_lowercase())
}

/// The name in `#name` and `ref-name`.
fn reference_name(attribute: &str) -> Option<&str> {
    let name = attribute.strip_prefix('#').or_else(|| attribute.strip_prefix("ref-"))?;
    is_identifier(name).then_some(name)
}

/// The name in the value of `#name="exported"`.
fn exported_name(source: &str, value: Option<Span>) -> Option<Cow<'_, str>> {
    let text = value?.text(source);
    // With an interpolation it is already decoded.
    let name = if text.contains("{{") { text.into() } else { decoded(text) };
    (!name.trim().is_empty()).then_some(name)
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
fn selected<'a>(source: &'a str, element: &Element) -> Vec<(Cow<'a, str>, Cow<'a, str>)> {
    let tag = element.tag.text(source);
    let mut written: Vec<(Cow<str>, Cow<str>)> = Vec::new();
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
            || name.starts_with("ref-")
            || tag == "ng-template" && name.starts_with("let-"))
        {
            let value = value.map_or("", |value| value.text(source));
            let name = local_name(name);
            if value.contains("{{") {
                bound.push(name.into());
            } else {
                // The last one counts.
                written.retain(|(other, _)| other != name);
                written.push((name.into(), decoded(value)));
            }
        }
    }
    written.retain(|(name, _)| !bound.contains(name));
    written.extend(bound.into_iter().map(|name| (name, "".into())));
    written
}

/// What selectors see of an element with these attributes, see `angular_selector`.
fn tokens(source: &str, element: &Element, selected: &[(Cow<str>, Cow<str>)]) -> Vec<String> {
    let mut tokens = vec![local_name(element.tag.text(source)).to_string()];
    for (name, value) in selected {
        tokens.push(angular_selector::attribute(name, ""));
        if value.is_empty() {
            continue;
        }
        tokens.push(angular_selector::attribute(name, value));
        if name.eq_ignore_ascii_case("class") {
            tokens.extend(value.split_whitespace().map(angular_selector::class));
        }
    }
    tokens
}

/// What the names of elements, inputs and outputs are good for. They complete as HTML.
const LINK: Feature = Feature::All.difference(Feature::Completion);

/// What `@error` knows after `@boundary`.
const BOUNDARY_VARIABLES: [(&str, &str); 2] =
    [("$error", "{} as Error"), ("$reset", "(() => {}) as () => void")];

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
            let mut is_escaped = false;
            let end = text[pos + 1..].find(|c| {
                let is_end = c == first && !is_escaped;
                is_escaped = c == '\\' && !is_escaped;
                is_end
            });
            pos += end.map_or(text.len() - pos, |n| n + 2);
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
fn names_of_pipes(source: &str, span: Span) -> Vec<Span> {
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
            result.variables.push(Variable { name, member: input, key: None, whole: name });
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
    /// The keys with the inputs that they stand for.
    keys: Vec<(Span, String)>,
    variables: Vec<Variable>,
}

/// A name for a member of the directive's context, and where the template names the member.
struct Variable {
    name: Span,
    member: String,
    key: Option<Span>,
    /// All that declares it: `let name = key`.
    whole: Span,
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
        let start = scanner.pos;
        if scanner.word("let") {
            let name = scanner.key();
            scanner.space();
            let key = (scanner.peek() == Some(b'=')).then(|| {
                scanner.pos += 1;
                scanner.key()
            });
            let member = key.map_or("$implicit", |key| key.text(source)).to_string();
            // For Angular it goes on until the next one.
            while scanner
                .peek()
                .is_some_and(|byte| byte.is_ascii_whitespace() || b";,".contains(&byte))
            {
                scanner.pos += 1;
            }
            let whole = Span::new(start, scanner.pos);
            result.variables.push(Variable { name, member, key, whole });
            continue;
        }
        let key = scanner.key();
        let text = key.text(source);
        if text.is_empty() {
            // A mistake, or something still being written.
            scanner.pos += scanner.rest().chars().next().map_or(1, char::len_utf8);
        } else if scanner.word("as") {
            let name = scanner.key();
            let whole = Span { start: key.start, end: name.end };
            result.variables.push(Variable {
                name,
                member: text.to_string(),
                key: Some(key),
                whole,
            });
        } else {
            let input = format!("{directive}{}", capitalize(text));
            result.keys.push((key, input.clone()));
            scanner.binding(input, &mut result);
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
