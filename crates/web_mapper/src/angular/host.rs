//! The bindings of the element that a component or directive is on: `host: { '(click)': 'close()' }`, `@HostListener()` and
//! `@HostBinding()`.
//!
//! Angular checks them like those in a template (`packages/compiler/src/typecheck/host_bindings.ts`), by default since
//! version 21. They are strings in a script, so one generated file has those of all classes that a script exports.

use tsrs_ast as ast;

use super::*;
use crate::angular_html::{Strings, parse};

const HOST_HELPERS: &str = "\
type __VLS_HostEvent<M, K, U> = K extends keyof M ? M[K] : U;
";

/// A class with bindings that can have a mistake.
struct Host {
    name: &'static str,
    /// `import("./button.js").Button`
    class: String,
    /// The type with the events of the element.
    events: &'static str,
    /// Its own outputs and their members, which come before the events of the element. None if some names are unknown.
    outputs: Option<Vec<(String, &'static str)>>,
    /// What the global interfaces have about the class, if it can have outputs of others.
    inherits: Option<String>,
    /// Whether an event with an unknown name can be an output that is not known here.
    is_open: bool,
    /// How many type parameters it has.
    parameters: usize,
    bindings: Vec<Binding>,
}

enum Binding {
    /// `'[name]': 'value'`
    Value(Span),
    /// `'(name)': 'handler'`
    Event(&'static str, Span),
    /// `@HostListener('name', ['argument'])` before a method. Of an argument that is not a string nothing is known.
    Listener(&'static str, P<SyntaxNode>, Vec<Result<Span, Span>>),
    /// `@HostBinding()` before a property that is `private`, the only mistake there can be.
    Property(P<SyntaxNode>),
}

/// Where the expressions of the bindings are in a script.
pub fn expressions(file: P<SourceFile>) -> Vec<Span> {
    let (hosts, strings) = hosts(file).unwrap_or_else(|| (Vec::new(), parse("", 0)));
    let bindings = hosts.iter().flat_map(|host| &host.bindings);
    let spans = bindings.flat_map(Binding::expressions);
    spans.map(|span| strings.to_source(span)).collect()
}

/// The names in a script that stand for `name: name` in the objects of expressions.
pub fn shorthands(file_name: &str, source: &str) -> Vec<Span> {
    if !has_bindings(source) {
        return Vec::new();
    }
    with_syntax_tree(file_name, source, "", ScriptKind::TS, |file| {
        let mut names = Vec::new();
        let (hosts, strings) = hosts(file).unwrap_or_else(|| (Vec::new(), parse("", 0)));
        for binding in hosts.iter().flat_map(|host| &host.bindings) {
            for span in binding.expressions() {
                let text = span.text(&strings.text);
                // In parentheses `{ a: 1 }` is no block.
                let is_block = matches!(binding, Binding::Event(..));
                let text = if is_block { format!(" {text} ") } else { format!("({text})") };
                with_syntax_tree(file_name, &text, "", ScriptKind::TS, |file| {
                    add_shorthands(file, file.statements().nodes(), &mut |name| {
                        let from = span.start as usize - 1;
                        let name = Span::new(from + name.start as usize, from + name.end as usize);
                        names.push(strings.to_source(name));
                    });
                });
            }
        }
        names
    })
}

fn add_shorthands(file: P<SourceFile>, nodes: &[P<SyntaxNode>], found: &mut dyn FnMut(Span)) {
    for &node in nodes {
        if node.kind() == SyntaxKind::ShorthandPropertyAssignment
            && let Some(name) = node.name()
        {
            found(span_of(file, name));
        }
        node.for_each_child(&mut |child| {
            add_shorthands(file, &[child], found);
            false
        });
    }
}

pub fn generate(file: P<SourceFile>, options: Options) -> Option<Output> {
    let (hosts, strings) = hosts(file)?;
    let mut writer = Writer::new(&strings.text, options);
    writer.code.push(HOST_HELPERS);
    let helpers = writer.helpers();
    writer.hide(0);
    let start = writer.code.len();
    let is_checked = options.has(Options::HOST);
    let mut unfinished = Vec::new();
    for (i, host) in hosts.iter().enumerate() {
        let class = if options.has(Options::GENERICS) || host.parameters == 0 {
            format!("__VLS_ClassOf<typeof {}>", host.class)
        } else {
            format!("abstract new () => {}", host.instance())
        };
        let _ = write!(
            writer.code.text,
            "declare const __VLS_Class{i}: {class};\n\
             abstract class {}Host extends __VLS_Class{i} {{\n__VLS_template() {{\n",
            host.name
        );
        for binding in &host.bindings {
            match binding {
                Binding::Value(span) => {
                    writer.code.push("(");
                    writer.host_value(*span);
                    writer.end(*span, ")");
                    writer.code.push(";\n");
                }
                Binding::Event(name, span) => {
                    writer.handler(&host.event(name, options), None, None, *span);
                }
                Binding::Listener(name, member, arguments) => {
                    let event = host.event(name, options);
                    writer.code.push(&format!("(($event: {event}) => {{\n"));
                    writer.member_of_class(file, *member);
                    writer.code.push("(");
                    for argument in arguments {
                        match argument {
                            Ok(span) => {
                                writer.host_value(*span);
                                writer.end(*span, ",");
                                // Unlike in `host`, Angular only looks for mistakes in the syntax along with others.
                                unfinished.extend((!is_checked).then(|| strings.to_source(*span)));
                            }
                            Err(node) => {
                                writer.code.mapped(
                                    "null! as never",
                                    *node,
                                    Kind::ATOM,
                                    Feature::None,
                                );
                                writer.code.push(",");
                            }
                        }
                    }
                    writer.code.push(");\n});\n");
                }
                Binding::Property(member) => {
                    writer.member_of_class(file, *member);
                    writer.code.push(";\n");
                }
            }
        }
        writer.code.push("}\n}\n");
    }
    if !is_checked {
        writer.code.unchecked.push(start..writer.code.len());
    }
    writer.code.push("export {};\n");
    let mut output = finish(file.file_name(), &strings, writer, helpers);
    output.code.unfinished.append(&mut unfinished);
    Some(output)
}

impl Writer<'_> {
    /// Writes an expression, which can be empty.
    fn host_value(&mut self, span: Span) {
        self.content_with(span, false);
        if span.text(self.source).trim().is_empty() {
            // A name keeps the syntax right, see `empty`.
            self.code.push("\n__VLS_nothing");
        }
    }

    /// Writes `this.name`. The name is that of the declaration, which is found and renamed without this.
    fn member_of_class(&mut self, file: P<SourceFile>, name: P<SyntaxNode>) {
        let span = span_of(file, name);
        if name.kind() == SyntaxKind::Identifier && self.options.has(Options::PRIVATE) {
            self.code.push("this.");
            self.code.mapped(span.text(self.source), span, Kind::ATOM, Feature::None);
        } else {
            // In this form it can be `private`.
            let member = format!("this[{}]", quoted(name.text()));
            self.code.mapped(&member, span, Kind::ATOM, Feature::None);
        }
    }
}

impl Binding {
    fn expressions(&self) -> Vec<Span> {
        match self {
            Binding::Value(span) | Binding::Event(_, span) => vec![*span],
            Binding::Listener(_, _, arguments) => arguments.iter().flatten().copied().collect(),
            Binding::Property(_) => Vec::new(),
        }
    }
}

impl Host {
    /// The type of the class's instances, with `any` for its type parameters.
    fn instance(&self) -> String {
        if self.parameters == 0 {
            return format!("InstanceType<typeof {}>", self.class);
        }
        format!("{}<{}>", self.class, vec!["any"; self.parameters].join(", "))
    }

    /// The type of `$event`.
    fn event(&self, name: &str, options: Options) -> String {
        // Callbacks of animations have a type with any options.
        if name.starts_with("animate.") {
            return "import(\"@angular/core\").AnimationCallbackEvent".to_string();
        }
        let (target, public) = target_of(name);
        // Any event can be an output whose name is unknown.
        let Some(outputs) = &self.outputs else {
            return "any".to_string();
        };
        let output = outputs.iter().find(|(output, _)| output == public);
        let has_outputs = options.has(Options::OUTPUTS);
        // Animations of the older kind go with the outputs.
        if !has_outputs && (name.starts_with('@') || output.is_some()) {
            return "any".to_string();
        }
        if name.starts_with('@') {
            return "import(\"@angular/animations\").AnimationEvent".to_string();
        }
        if let Some((_, member)) = output {
            return format!(
                // Angular does not know the type parameters here.
                "__VLS_Types.__VLS_Emitted<{}[{}]>",
                self.instance(),
                quoted(member)
            );
        }
        let events = match target {
            Some("window") => "WindowEventMap",
            Some("document") => "DocumentEventMap",
            _ => self.events,
        };
        let name = quoted(public);
        // For Angular, `keydown.enter` is an unknown name, too.
        let unknown = if self.is_open && !name.contains('.') { "any" } else { "Event" };
        let event = if options.has(Options::EVENTS) {
            format!("__VLS_HostEvent<{events}, {name}, {unknown}>")
        } else {
            "any".to_string()
        };
        match &self.inherits {
            Some(class) if has_outputs => {
                format!(
                    "__VLS_Types.__VLS_Or<__VLS_Types.__VLS_OutputOf<__VLS_Types.__VLS_With<{class}>, {name}>, {event}>"
                )
            }
            Some(class) => format!("__VLS_Types.__VLS_AnyOutput<{class}, never, {name}, {event}>"),
            None => event,
        }
    }
}

/// `window` and `resize` of `window:resize`.
fn target_of(name: &str) -> (Option<&str>, &str) {
    match name.split_once(':') {
        Some((target, name)) => (Some(target.trim()), name.trim()),
        None => (None, name),
    }
}

fn span_of(file: P<SourceFile>, node: P<SyntaxNode>) -> Span {
    let end = node.end().source_offset().unwrap_or_default() as usize;
    Span::new(get_token_pos_of_node(node, file, false) as usize, end)
}

/// Whether there can be bindings in a script.
fn has_bindings(source: &str) -> bool {
    let has = |text: &str| memchr::memmem::find(source.as_bytes(), text.as_bytes()).is_some();
    has("@angular/core") && (has("host") || has("HostListener") || has("HostBinding"))
}

/// The classes with bindings, and the text of these.
fn hosts(file: P<SourceFile>) -> Option<(Vec<Host>, Template<'static>)> {
    let source = file.text();
    if file.is_declaration_file() || !has_bindings(source) {
        return None;
    }
    let base = tspath::get_base_file_name(file.file_name());
    let module = quoted(&format!("./{}.js", base.strip_suffix(".ts")?));
    let exports = angular_types::exports(file);
    let mut strings = Strings::new(source);
    let mut hosts = Vec::new();
    for class in angular_types::classes(file) {
        let decorators = class.modifier_nodes().iter();
        let decorator = decorators
            .filter_map(|&node| angular_types::decorator(node))
            .find(|(name, _)| matches!(*name, "Component" | "Directive"));
        let (Some((_, call)), Some(name)) = (decorator, class.name()) else {
            continue;
        };
        // Nothing outside of the module can name it.
        let Some(exported) = angular_types::exported(class, name, &exports) else {
            continue;
        };
        let options = call.arguments().first().copied();
        let mut bindings = Vec::new();
        if let Some(options) = options {
            literal(file, options, &mut strings, &mut bindings);
        }
        decorated(file, class, &mut strings, &mut bindings);
        if bindings.is_empty() {
            continue;
        }
        let has_events =
            bindings.iter().any(|b| matches!(b, Binding::Event(..) | Binding::Listener(..)));
        let is_heir = ast::get_class_extends_heritage_element(class).is_some();
        let selector =
            options.and_then(|options| angular_types::string_option(options, "selector"));
        let selectors = angular_selector::parse(selector.unwrap_or_default());
        let mut tags = selectors.iter().flat_map(|selector| &selector.tokens);
        let tag = tags.find(|token| angular_selector::is_element(token)).map(String::as_str);
        let is_open = is_heir
            || options.is_some_and(|options| {
                angular_types::property(options, "hostDirectives").is_some()
            });
        hosts.push(Host {
            name: name.text(),
            class: format!("import({module}).{exported}"),
            events: match tag {
                Some("video") if selectors.len() == 1 => "HTMLVideoElementEventMap",
                Some("audio") if selectors.len() == 1 => "HTMLMediaElementEventMap",
                Some("body") if selectors.len() == 1 => "HTMLBodyElementEventMap",
                _ => "HTMLElementEventMap",
            },
            outputs: if has_events {
                angular_types::outputs(file, class, options)
            } else {
                Some(Vec::new())
            },
            inherits: (is_open && has_events).then(|| angular_types::entry(file, class, name)),
            is_open,
            parameters: class.type_parameters().len(),
            bindings,
        });
    }
    (!hosts.is_empty()).then(|| (hosts, strings.finish()))
}

/// The names of the properties that the bindings of each class set, where they are and with their brackets.
pub fn properties(file: P<SourceFile>) -> Vec<(&'static str, Vec<(Span, &'static str)>)> {
    let source = file.text();
    if file.is_declaration_file() || !has_bindings(source) {
        return Vec::new();
    }
    let mut result = Vec::new();
    for class in angular_types::classes(file) {
        let mut decorators =
            class.modifier_nodes().iter().filter_map(|&n| angular_types::decorator(n));
        let call = decorators.find(|(name, _)| matches!(*name, "Component" | "Directive"));
        let (Some((_, call)), Some(name)) = (call, class.name()) else {
            continue;
        };
        let mut names = Vec::new();
        let mut add = |node: P<SyntaxNode>, open: &str, close: &str| {
            if ast::is_unterminated_literal(node) {
                return;
            }
            let mut span = span_of(file, node);
            if ast::is_string_literal_like(node) {
                span = Span { start: span.start + 1, end: span.end - 1 };
            }
            // One with an escape is not what the script has there.
            let name = Some(node.text()).filter(|name| *name == span.text(source));
            let name = name.and_then(|name| name.strip_prefix(open)?.strip_suffix(close));
            names.extend(name.filter(|name| is_property(name)).map(|name| (span, name)));
        };
        if let Some(&options) = call.arguments().first() {
            // Which elements it is on is not known.
            if angular_types::property(options, "selector").is_some()
                && angular_types::string_option(options, "selector").is_none()
            {
                continue;
            }
            let host = angular_types::option(options, "host");
            let host = host.filter(|host| host.kind() == SyntaxKind::ObjectLiteralExpression);
            for property in host.iter().flat_map(|host| host.properties()) {
                if let Some(name) =
                    property.name().filter(|&name| ast::is_string_literal_like(name))
                    && property.initializer().is_some_and(ast::is_string_literal_like)
                {
                    add(name, "[", "]");
                }
            }
        }
        let is_static = |member: &&P<SyntaxNode>| {
            member.modifier_nodes().iter().any(|own| own.kind() == SyntaxKind::StaticKeyword)
        };
        for member in class.members().iter().filter(|member| !is_static(member)) {
            let decorators = member.modifier_nodes().iter();
            for (decorator, call) in decorators.filter_map(|&node| angular_types::decorator(node)) {
                if decorator != "HostBinding" || member.kind() != SyntaxKind::PropertyDeclaration {
                    continue;
                }
                let name = call.arguments().first().copied().or(member.name());
                let is_name = |node: &P<SyntaxNode>| {
                    node.kind() == SyntaxKind::Identifier && call.arguments().is_empty()
                        || ast::is_string_literal_like(*node)
                };
                if let Some(name) = name.filter(is_name) {
                    add(name, "", "");
                }
            }
        }
        if !names.is_empty() {
            result.push((name.text(), names));
        }
    }
    result
}

/// The bindings in `host: { ... }`. Like Angular, only those whose name and value are strings.
fn literal(
    file: P<SourceFile>,
    options: P<SyntaxNode>,
    strings: &mut Strings,
    bindings: &mut Vec<Binding>,
) {
    let host = angular_types::option(options, "host");
    let Some(host) = host.filter(|host| host.kind() == SyntaxKind::ObjectLiteralExpression) else {
        return;
    };
    for property in host.properties() {
        if property.kind() != SyntaxKind::PropertyAssignment {
            continue;
        }
        let name = property.name().filter(|&name| ast::is_string_literal_like(name));
        let (Some(name), Some(value)) = (name, property.initializer()) else {
            continue;
        };
        let name = name.text();
        let inside = |open, close| name.strip_prefix(open)?.strip_suffix(close);
        let event = inside('(', ')');
        if event.is_none() && inside('[', ']').is_none() {
            continue;
        }
        if let Some(value) = string(file, value, strings) {
            bindings.push(match event {
                Some(event) => Binding::Event(event.trim(), value),
                None => Binding::Value(value),
            });
        }
    }
}

/// The bindings that the decorators of members make.
fn decorated(
    file: P<SourceFile>,
    class: P<SyntaxNode>,
    strings: &mut Strings,
    bindings: &mut Vec<Binding>,
) {
    for member in class.members() {
        let has = |kind| member.modifier_nodes().iter().any(|node| node.kind() == kind);
        let is_name = |name: &P<SyntaxNode>| angular_types::name_text(*name).is_some();
        let Some(name) = member.name().filter(is_name) else {
            continue;
        };
        if has(SyntaxKind::StaticKeyword) {
            continue;
        }
        let is_private = has(SyntaxKind::PrivateKeyword);
        let decorators = member.modifier_nodes().iter();
        for (decorator, call) in decorators.filter_map(|&node| angular_types::decorator(node)) {
            match (decorator, member.kind(), call.arguments()) {
                ("HostBinding", SyntaxKind::PropertyDeclaration, _) if is_private => {
                    bindings.push(Binding::Property(name));
                }
                ("HostListener", SyntaxKind::MethodDeclaration, [event, rest @ ..])
                    if ast::is_string_literal_like(*event) =>
                {
                    let arguments = rest
                        .first()
                        .filter(|list| list.kind() == SyntaxKind::ArrayLiteralExpression)
                        .map_or(&[][..], |list| list.elements());
                    // Without arguments and parameters the call is right.
                    if arguments.is_empty() && member.parameters().is_empty() && !is_private {
                        continue;
                    }
                    // Angular takes no such value. A problem of the script can be at all of it, where one of the
                    // generated code would be.
                    let is_made = |node: &P<SyntaxNode>| {
                        matches!(
                            node.kind(),
                            SyntaxKind::NewExpression | SyntaxKind::TaggedTemplateExpression
                        )
                    };
                    if arguments.iter().any(is_made) {
                        continue;
                    }
                    let arguments = arguments.iter().map(|&argument| {
                        string(file, argument, strings).ok_or_else(|| span_of(file, argument))
                    });
                    let arguments = arguments.collect();
                    bindings.push(Binding::Listener(event.text(), name, arguments));
                }
                _ => {}
            }
        }
    }
}

/// The expression that a string has. None for one that is still being written.
fn string(file: P<SourceFile>, node: P<SyntaxNode>, strings: &mut Strings) -> Option<Span> {
    if !ast::is_string_literal_like(node) || ast::is_unterminated_literal(node) {
        return None;
    }
    let Span { start, end } = span_of(file, node);
    strings.read(Span { start: start + 1, end: end - 1 })
}
