//! What the templates of a project know about its Angular components, directives and pipes.
//!
//! A template names them by their selectors, which are no part of their types. So each module that declares some also
//! gets a file that adds them to global interfaces, one for each selector, and the code generated for a template looks
//! them up there. The checker connects the two, whichever file changes. A template in a file of its own finds its class
//! in the same way, by its path.

use std::borrow::Cow;
use std::fmt::Write as _;

use rustc_hash::FxHashMap;
use tsrs_ast::{self as ast, Kind as SyntaxKind, Node as SyntaxNode, SourceFile};
use tsrs_core::{P, tspath};
use tsrs_scanner::get_token_pos_of_node;
use tsrs_spanmap::{Feature, Kind};

use crate::Output;
use crate::angular::mentions;
use crate::angular_selector::{Selector, attribute_name, is_element, parse};
use crate::code::{Code, Span};
use crate::expression::{is_identifier, quoted};

/// Types for the generated code of a template. None uses `keyof __VLS_Angular`: with packages it has hundreds of names,
/// and the checker would build that union again after every edit. `T` is one of the global interfaces, or `any` for an
/// unknown selector. `C` and `D` are the classes whose selectors match an element, of those that `__VLS_Found` gets the
/// interfaces of, known or not: the component that its name leads to, and the others. `H` is what the element has, see
/// `angular_selector`. Which directives are in scope is not known. So the type of a component's input decides, then that
/// of any of the directives, and an event of the DOM that is also the output of a directive can be either. `E` are classes,
/// too, those for a structural directive: the variables have types if all of them say which, and one that narrows is enough.
/// `__VLS_Of` has the member that a class, or the nearest of those it extends, has for the public name `K`. A class is
/// found by its name and type, so one that adds nothing to what it extends finds itself, too: `S` has the classes that
/// were seen. A value of the type `any` tells no type parameter. If that leaves the context as it is without any values,
/// `__VLS_told` has the one with `any` for the parameters instead, like in Angular.
const HELPERS: &str = "\
declare global { interface __VLS_Angular {} }
type __VLS_Lookup<K extends string> = __VLS_Angular extends { [P in K]: infer V } ? V : any;
type __VLS_Entry<T> = __VLS_Any<T> extends true ? any : T[Exclude<keyof T, \"tag\">];
type __VLS_InstanceOf<E> = __VLS_Any<E> extends true ? any : E extends { type: abstract new (...args: any) => infer I } ? I : any;
type __VLS_Members<E> = __VLS_Public<__VLS_InstanceOf<__VLS_Or<E, any>>> & { [name: string]: any };
type __VLS_Public<T> = { [P in keyof T]: T[P] };
type __VLS_On<N extends string> = N extends unknown ? __VLS_Angular extends { [P in N]: infer V } ? V : never : never;
type __VLS_Each<T> = T extends unknown ? T[Exclude<keyof T, \"tag\">] : never;
type __VLS_Fits<S, H> = S extends [infer A, infer N] ? [A] extends [H] ? [Extract<N, [H]>] extends [never] ? true : never : never : never;
type __VLS_Match<E, H> = E extends { on: infer S } ? [__VLS_Fits<S, H>] extends [never] ? never : E : E;
type __VLS_Found<N extends string, H> = __VLS_Match<__VLS_Each<__VLS_On<N>>, H>;
type __VLS_Or<T, D> = [T] extends [never] ? D : T;
type __VLS_Accepted<V> = __VLS_Any<V> extends true ? any : V extends import(\"@angular/core\").InputSignalWithTransform<any, infer W> ? W : V;
type __VLS_Same<E, S> = E extends { statics: infer T } ? __VLS_Any<T> extends true ? never : [T, S] extends [S, T] ? E : never : never;
type __VLS_Parent<E, S> = E extends { parent: infer P } ? P extends { named: infer N; statics: infer T } ? __VLS_Any<T> extends true ? never : Exclude<__VLS_Same<__VLS_Each<N>, T>, { name: S }> : P : never;
type __VLS_Named<M, K extends string> = M extends { [Q in K]: infer N extends string } ? N : never;
type __VLS_Of<E, L extends string, K extends string, S = never> = E extends { [P in L]: infer M } & { name: infer Q } ? __VLS_Or<__VLS_Named<M, K>, Exclude<__VLS_Of<__VLS_Parent<E, S | Q>, L, K, S | Q>, M[keyof M]>> : never;
type __VLS_Unclear<E, S = never> = E extends { unclear: infer U; inputs: infer M; name: infer Q } ? U | Exclude<__VLS_Unclear<__VLS_Parent<E, S | Q>, S | Q>, M[keyof M]> : never;
type __VLS_Taken<E, I, M> = M extends string ? E extends { accepted: { [P in M]: infer A } } ? A : M extends __VLS_Unclear<E> ? never : E extends { statics: { [P in `ngAcceptInputType_${M}`]: infer A } } ? A : M extends keyof I ? E extends { probe: infer O } ? M extends keyof O ? [__VLS_Accepted<O[M]>] extends [__VLS_Accepted<I[M]>] ? __VLS_Accepted<I[M]> : any : any : __VLS_Accepted<I[M]> : any : never;
type __VLS_InputOf<E, K extends string> = E extends { type: abstract new (...args: any) => infer I } ? __VLS_Taken<E, I, __VLS_Of<E, \"inputs\", K>> : never;
type __VLS_Input<C, D, K extends string> = __VLS_Or<__VLS_InputOf<C, K>, __VLS_Or<__VLS_InputOf<D, K>, any>>;
type __VLS_TwoWay<C, D, K extends string> = __VLS_Input<C, D, K> | import(\"@angular/core\").Signal<__VLS_Input<C, D, K>>;
type __VLS_Emitted<V> = __VLS_Any<V> extends true ? any : V extends { emit(value?: infer E): void } ? E : V extends { subscribe(next: (value: infer E) => void): any } ? E : any;
type __VLS_Given<E, I, M> = M extends __VLS_Unclear<E> ? never : M extends keyof I ? __VLS_Emitted<I[M]> : any;
type __VLS_OutputOf<E, K extends string> = E extends { type: abstract new (...args: any) => infer I } ? __VLS_Given<E, I, __VLS_Of<E, \"outputs\", K>> : never;
type __VLS_Emits<O, K, E> = [O] extends [never] ? E : K extends keyof HTMLElementEventMap ? any : O;
type __VLS_Output<C, D, K extends string, E> = __VLS_Or<__VLS_OutputOf<C, K>, __VLS_Emits<__VLS_OutputOf<D, K>, K, E>>;
type __VLS_Transform<T> = __VLS_Any<T> extends true ? any : __VLS_InstanceOf<__VLS_Entry<T>> extends { transform: infer F } ? F : any;
declare function __VLS_accept<T>(value: T): void;
type __VLS_Statics<E> = E extends { statics: infer S } ? S : E extends { type: infer S } ? S : any;
type __VLS_ContextInputs<E> = __VLS_Any<E> extends true ? {} : E extends { context: infer M } ? M : {};
declare function __VLS_contextGuard<E>(): __VLS_Any<E> extends true ? (directive: any, context: any) => context is any : [E] extends [{ context: object }] ? __VLS_Statics<E> extends { ngTemplateContextGuard: infer G } ? G : (directive: any, context: any) => context is any : (directive: any, context: any) => context is any;
declare function __VLS_contextOf<E>(): <D, X>(guard: (directive: D, context: any) => context is X) => (inputs: { [P in keyof __VLS_ContextInputs<E>]: __VLS_ContextInputs<E>[P] extends keyof D ? __VLS_Accepted<D[__VLS_ContextInputs<E>[P]]> : any }) => X;
declare function __VLS_inputs<E>(): { [P in keyof __VLS_ContextInputs<E>]: any };
declare function __VLS_contextWithout<E>(): <X>(guard: (directive: E extends { all: infer I } ? I : __VLS_InstanceOf<E>, context: any) => context is X) => X;
declare function __VLS_told<V, U, A>(values: V, untold: U, all: A): <X>(context: X) => __VLS_Any<V[keyof V]> extends true ? [X, U] extends [U, X] ? A : X : X;
type __VLS_GuardOf<S, K extends string> = S extends { [P in `ngTemplateGuard_${K}`]: infer G } ? G : never;
type __VLS_Stop<E, K extends string> = __VLS_Any<E> extends true ? () => void : \"binding\" extends __VLS_GuardOf<__VLS_Statics<E>, K> ? () => never : () => void;
declare function __VLS_guard<E, K extends string>(): __VLS_Any<E> extends true ? (directive: any, value: any) => boolean : __VLS_Or<Extract<__VLS_GuardOf<__VLS_Statics<E>, K>, (...args: any) => any>, (directive: any, value: any) => boolean>;
declare function __VLS_never(): never;
declare const __VLS_shown: boolean;
";

/// The interface with those of all selectors, and the one that a template has instead if it can use classes that only its
/// own file has.
const ROOT: &str = "__VLS_Angular";
const OWN: &str = "__VLS_Own";

/// The types above, for a template with `OWN` or without.
pub fn helpers(has_own: bool) -> Cow<'static, str> {
    if has_own {
        Cow::Owned(HELPERS.replace(&format!("{ROOT} extends"), &format!("{OWN} extends")))
    } else {
        Cow::Borrowed(HELPERS)
    }
}

/// The type a template has for a selector. A name that is not declared would be slower: the checker compares it to every
/// global name, to suggest a similar one.
pub fn lookup(kind: &str, name: &str) -> String {
    format!("__VLS_Lookup<\"{}\">", interface(kind, name))
}

/// The global interface for a template file, to which the script of its component adds the class. It is not a member of
/// `__VLS_Angular`: a project has a thousand of them, and the checker would go through all after every edit.
pub fn template_interface(template: &str) -> String {
    interface("Template", template)
}

/// The template files that a class at the top of a script names in its decorator.
fn templates_of(file: P<SourceFile>, class: P<SyntaxNode>) -> Vec<String> {
    // The component of a test only borrows a template.
    if class.kind() != SyntaxKind::ClassDeclaration || file.file_name().ends_with(".spec.ts") {
        return Vec::new();
    }
    let directory = tspath::get_directory_path(file.file_name());
    let decorators = class.modifier_nodes().iter().filter_map(|&node| decorator(node));
    decorators
        .filter(|(name, _)| *name == "Component")
        .filter_map(|(_, call)| string_option(*call.arguments().first()?, "templateUrl"))
        // Which directory `/` is depends on the build.
        .filter(|url| !url.starts_with('/') && url.strip_suffix(".html").is_some())
        .map(|url| tspath::resolve_path(&directory, &[url]))
        .collect()
}

pub fn templates(file: P<SourceFile>) -> Vec<String> {
    file.statements().nodes().iter().flat_map(|&class| templates_of(file, class)).collect()
}

/// The classes with names and a decorator of Angular. A test can declare one in a function.
pub fn classes(file: P<SourceFile>) -> Vec<P<SyntaxNode>> {
    fn visit(node: P<SyntaxNode>, classes: &mut Vec<P<SyntaxNode>>) {
        classes.extend(is_declared(node).then_some(node));
        node.for_each_child(&mut |child| {
            visit(child, classes);
            false
        });
    }
    fn is_declared(node: P<SyntaxNode>) -> bool {
        let is_angular = |&node: &P<SyntaxNode>| {
            decorator(node).is_some_and(|(name, _)| DECORATORS.contains(&name))
        };
        node.kind() == SyntaxKind::ClassDeclaration
            && node.name().is_some()
            && node.modifier_nodes().iter().any(is_angular)
    }
    let statements = file.statements().nodes();
    let mut classes: Vec<_> =
        statements.iter().copied().filter(|&node| is_declared(node)).collect();
    // Few files have one in a function, and the others need not be read for it.
    let written = DECORATORS
        .iter()
        .map(|name| memchr::memmem::find_iter(file.text().as_bytes(), &format!("@{name}")).count());
    if written.sum::<usize>() > classes.len() {
        classes.clear();
        for &node in statements {
            visit(node, &mut classes);
        }
    }
    classes
}

/// The global interface for a selector: `kind` is `Component`, `Directive`, `Element` or `Pipe`. That of a file is a `Template`.
pub fn interface(kind: &str, name: &str) -> String {
    let mut result = format!("__VLS_{kind}_");
    for c in name.chars() {
        match c {
            '-' => result.push('_'),
            c if c.is_alphanumeric() => result.push(c),
            c => {
                let _ = write!(result, "${:x}$", c as u32);
            }
        }
    }
    result
}

const DECORATORS: [&str; 4] = ["Component", "Directive", "Pipe", "NgModule"];

/// The names of members in a template and in the class.
#[derive(Default)]
struct Members {
    inputs: Vec<(String, &'static str)>,
    outputs: Vec<(String, &'static str)>,
    /// Those of the class whose type is not the one that Angular checks.
    unclear: Vec<&'static str>,
    /// What inputs take that is not the type of the property, as members of a type.
    accepted: String,
}

/// What a class adds to the global interfaces.
struct Class {
    name: P<SyntaxNode>,
    /// Those that its selector leads to, see `interfaces_of`.
    interfaces: Vec<(String, Vec<String>)>,
    /// The members that say what it is. None if its module does not export it, so that only a class of the same file
    /// can lead to it.
    types: Option<String>,
    /// None for a pipe.
    members: Option<Members>,
    /// The class it extends, see `parent`.
    parent: Option<Parent>,
    /// Whether the inputs and outputs are those of a template's element, not only of the classes that extend it.
    is_known: bool,
}

struct Parent {
    text: String,
    /// The global interfaces where it is, if another file declares it. The file of a class that extends it declares them,
    /// too, so that they always exist: with a list of all classes for that, each edit took longer.
    interfaces: Vec<String>,
}

pub fn declarations(file: P<SourceFile>) -> Option<Output> {
    let source = file.text();
    memchr::memmem::find(source.as_bytes(), b"@angular/core")?;
    let base = &*tspath::get_base_file_name(file.file_name());
    let mut code = Code::default();
    if file.is_declaration_file() {
        compiled(file, base, &mut code)?;
    } else {
        decorated(file, base.strip_suffix(".ts")?, &mut code);
    }
    if code.is_empty() {
        return None;
    }
    code.push("}\nexport {};\n");
    Some(Output { code, extension: ".ts", is_checked: false, scripts: Vec::new() })
}

/// The classes of the project's own modules, from their decorators.
fn decorated(file: P<SourceFile>, module: &str, code: &mut Code) {
    // See `angular::translate`.
    let module = quoted(&format!("./{module}.js"));
    for &class in file.statements().nodes() {
        let has_modifier = |kind| {
            class.modifiers().is_some_and(|list| list.nodes().iter().any(|m| m.kind() == kind))
        };
        for template in templates_of(file, class) {
            let name = match class.name() {
                _ if has_modifier(SyntaxKind::DefaultKeyword) => "default",
                Some(name) => name.text(),
                None => continue,
            };
            // Of several components with the template, the one in `x.ts` is the owner of `x.html`. Among others the
            // first declaration of the property has its type.
            let is_own = template.strip_suffix(".html") == file.file_name().strip_suffix(".ts");
            let interface = template_interface(&template);
            let class = format!("typeof import({module}).{name}");
            let owner = match (has_modifier(SyntaxKind::ExportKeyword), is_own) {
                // Nothing outside of the module can name it.
                (false, _) => String::new(),
                (true, true) => format!("own: {class}; "),
                (true, false) => format!("other: {class}; "),
            };
            code.push(if code.is_empty() { "declare global {\n" } else { "" });
            // The program is only built again if the imports of a file change, so the template is one.
            let _ = writeln!(
                code.text,
                "interface {interface} {{ {owner}file: import({}) }}",
                quoted(&template),
            );
        }
    }
    let exports = exports(file);
    for class in top_level(file) {
        let Some(name) = class.name() else {
            continue;
        };
        let class_type =
            exported(class, name, &exports).map(|exported| format!("import({module}).{exported}"));
        push_decorated(code, file, class, ROOT, class_type.as_deref());
    }
}

fn decorators(class: P<SyntaxNode>) -> impl Iterator<Item = (&'static str, P<SyntaxNode>)> {
    class.modifier_nodes().iter().filter_map(|&node| decorator(node))
}

fn is_directive(class: P<SyntaxNode>) -> bool {
    decorators(class).any(|(name, _)| matches!(name, "Component" | "Directive"))
}

/// Adds a class with a name to the interfaces of its selectors, see `push_class`. `class_type` is the type of the class,
/// if something else can name it.
fn push_decorated(
    code: &mut Code,
    file: P<SourceFile>,
    class: P<SyntaxNode>,
    root: &str,
    class_type: Option<&str>,
) {
    let Some(name) = class.name() else {
        return;
    };
    let types = class_type.map(|class_type| format!("type: typeof {class_type}; "));
    for (decorator, call) in decorators(class) {
        let options = call.arguments().first().copied();
        let text = |name| string_option(options?, name);
        let class = match decorator {
            "Component" | "Directive" => {
                let members = members(file, class, class_type);
                let context = context(class, || members.inputs.clone());
                Class {
                    name,
                    interfaces: interfaces_of(
                        &parse(text("selector").unwrap_or_default()),
                        decorator == "Component",
                    ),
                    types: types.as_ref().zip(class_type).map(|(types, class_type)| {
                        let all = match class.type_parameters().len() {
                            0 => String::new(),
                            count => {
                                let any = vec!["any"; count].join(", ");
                                format!("all: {class_type}<{any}>; ")
                            }
                        };
                        format!("{types}{all}statics: typeof {class_type}; {context}")
                    }),
                    members: Some(members),
                    parent: parent(file, class, &is_directive),
                    // The types of a generic class depend on what the template passes to it.
                    is_known: class.type_parameters().is_empty(),
                }
            }
            "Pipe" => Class {
                name,
                interfaces: text("name")
                    .map(|name| (interface("Pipe", name), Vec::new()))
                    .into_iter()
                    .collect(),
                types: types.clone(),
                members: None,
                parent: None,
                is_known: false,
            },
            _ => continue,
        };
        push_class(code, file, root, &class);
    }
}

/// The classes of the file that the template of a component can use and that other files cannot name.
pub fn own_classes(
    file: P<SourceFile>,
    component: P<SyntaxNode>,
    classes: &[P<SyntaxNode>],
) -> Vec<P<SyntaxNode>> {
    let is_exported = |class: P<SyntaxNode>| {
        class.modifier_nodes().iter().any(|node| node.kind() == SyntaxKind::ExportKeyword)
    };
    if classes.iter().all(|&class| is_exported(class)) {
        return Vec::new();
    }
    let value = |name| option(options_of(component, "Component")?, name);
    let mut names = Vec::new();
    let mut is_any = false;
    if let Some(imports) = value("imports") {
        identifiers(imports, &mut names);
    } else if value("standalone").is_none_or(|value| value.kind() != SyntaxKind::TrueKeyword) {
        if let Some(scope) = component.parent() {
            declared_with(scope, component, &mut names);
        }
        // Something else can declare it. Without `standalone`, which version of Angular it is says whether that can be.
        let can_be_declared =
            value("standalone").is_some() || !is_exported(component) && !is_listed(file, component);
        is_any = names.is_empty() && can_be_declared;
    }
    // Where the template can name classes of the file, from the nearest.
    let scopes = || std::iter::successors(component.parent(), |node| node.parent());
    let mut at = 0;
    while let Some(&name) = names.get(at) {
        at += 1;
        let mut more = Vec::new();
        if let Some(list) = scopes().find_map(|scope| list_of(scope, name)) {
            identifiers(list, &mut more);
        }
        more.retain(|name| !names.contains(name));
        names.append(&mut more);
    }
    let mut own: Vec<P<SyntaxNode>> = Vec::new();
    for scope in scopes() {
        for &class in classes.iter().filter(|class| class.parent() == Some(scope)) {
            let name = class.name().map_or("", |name| name.text());
            let is_usable = class == component || is_any || names.contains(&name);
            let is_hidden =
                own.iter().any(|own| own.name().is_some_and(|other| other.text() == name));
            if is_usable && !is_hidden && options_of(class, "NgModule").is_none() {
                own.push(class);
            }
        }
    }
    own.retain(|&class| !is_exported(class));
    // Few templates have their own component in them.
    if own == [component] && !has_own_selector(file, component) {
        own.clear();
    }
    own
}

/// The object in the decorator of a class.
fn options_of(class: P<SyntaxNode>, name: &str) -> Option<P<SyntaxNode>> {
    let mut decorators = class.modifier_nodes().iter().filter_map(|&node| decorator(node));
    decorators.find(|(own, _)| *own == name)?.1.arguments().first().copied()
}

/// Whether the selector of a component is anywhere else in the file.
fn has_own_selector(file: P<SourceFile>, component: P<SyntaxNode>) -> bool {
    let selector =
        options_of(component, "Component").and_then(|own| string_option(own, "selector"));
    selector.unwrap_or_default().split(',').any(|part| {
        let name = part.trim().trim_matches(['[', ']']);
        !name.is_empty() && file.text().matches(name).count() > 1
    })
}

/// Whether the file exports a class in a list: `export { Host }`.
fn is_listed(file: P<SourceFile>, class: P<SyntaxNode>) -> bool {
    file.statements().nodes().iter().any(|statement| {
        statement.kind() == SyntaxKind::ExportDeclaration
            && statement.module_specifier().is_none()
            && statement.as_export_declaration().export_clause.is_some_and(|clause| {
                clause.kind() == SyntaxKind::NamedExports
                    && clause.elements().iter().any(|own| {
                        let name = own.property_name().or(own.name());
                        name.and_then(name_text) == class.name().and_then(name_text)
                    })
            })
    })
}

/// What a name in `imports` stands for, if `scope` declares it: the `exports` of a module, or a constant.
fn list_of(scope: P<SyntaxNode>, name: &str) -> Option<P<SyntaxNode>> {
    let is_name = |node: P<SyntaxNode>| node.name().and_then(name_text) == Some(name);
    let mut found = None;
    scope.for_each_child(&mut |node| {
        if node.kind() == SyntaxKind::ClassDeclaration && is_name(node) {
            found = options_of(node, "NgModule").and_then(|options| option(options, "exports"));
        } else if node.kind() == SyntaxKind::VariableStatement {
            let list = node.as_variable_statement().declaration_list;
            let declared = list.as_variable_declaration_list().declarations.nodes();
            let declared = declared.iter().find(|&&declared| is_name(declared));
            found = declared.and_then(|declared| declared.initializer());
        }
        found.is_some()
    });
    found
}

/// The names in a list: `[A, ui.B, forwardRef(() => C)]` has `A`, `ui` and `C`, as `B` is not a name of the file.
fn identifiers(node: P<SyntaxNode>, names: &mut Vec<&'static str>) {
    match node.kind() {
        SyntaxKind::Identifier => names.push(node.text()),
        SyntaxKind::PropertyAccessExpression => {
            if let Some(object) = node.expression() {
                identifiers(object, names);
            }
        }
        _ => {
            node.for_each_child(&mut |child| {
                identifiers(child, names);
                false
            });
        }
    }
}

/// The names in `declarations` and `imports` of the modules and test beds that declare a component.
fn declared_with(node: P<SyntaxNode>, component: P<SyntaxNode>, names: &mut Vec<&'static str>) {
    if node.kind() == SyntaxKind::ObjectLiteralExpression
        && let Some(declarations) = option(node, "declarations")
    {
        let mut own = Vec::new();
        identifiers(declarations, &mut own);
        if component.name().is_some_and(|name| own.contains(&name.text())) {
            names.append(&mut own);
            if let Some(imports) = option(node, "imports") {
                identifiers(imports, names);
            }
        }
    }
    node.for_each_child(&mut |child| {
        declared_with(child, component, names);
        false
    });
}

/// Declares `OWN`: `ROOT`, but with the classes of `own_classes` in place of those that have the same selectors. The text
/// has each by the name that `own_name` gives its position.
pub fn push_own(code: &mut Code, file: P<SourceFile>, classes: &[P<SyntaxNode>]) {
    code.push(&format!("interface {OWN} extends {ROOT} {{}}\n"));
    for (i, &class) in classes.iter().enumerate() {
        push_decorated(code, file, class, OWN, Some(&own_name(i)));
    }
}

pub fn own_name(position: usize) -> String {
    format!("{OWN}{position}")
}

fn top_level(file: P<SourceFile>) -> impl Iterator<Item = P<SyntaxNode>> {
    file.statements().nodes().iter().copied().filter(|s| s.kind() == SyntaxKind::ClassDeclaration)
}

/// Names in the module and outside of it: `export { MatTable as M }`.
fn exports(file: P<SourceFile>) -> FxHashMap<&'static str, &'static str> {
    let mut exports = FxHashMap::default();
    for &statement in file.statements().nodes() {
        if statement.kind() == SyntaxKind::ExportDeclaration
            && statement.module_specifier().is_none()
            && let Some(clause) = statement.as_export_declaration().export_clause
            && clause.kind() == SyntaxKind::NamedExports
        {
            for specifier in clause.elements() {
                let name = specifier.name().filter(|name| name.kind() == SyntaxKind::Identifier);
                if let Some(name) = name {
                    exports.insert(specifier.property_name().unwrap_or(name).text(), name.text());
                }
            }
        }
    }
    exports
}

/// The name that a class has outside of its module.
fn exported(
    class: P<SyntaxNode>,
    name: P<SyntaxNode>,
    exports: &FxHashMap<&'static str, &'static str>,
) -> Option<&'static str> {
    let has = |kind| class.modifier_nodes().iter().any(|m| m.kind() == kind);
    if has(SyntaxKind::DefaultKeyword) {
        Some("default")
    } else if has(SyntaxKind::ExportKeyword) {
        Some(name.text())
    } else {
        exports.get(name.text()).copied()
    }
}

/// The type of what a class extends, if that can have inputs: the class itself if the file declares it, or how to find
/// it among those with its name. Like for Angular, one without a decorator ends the search.
fn parent(
    file: P<SourceFile>,
    class: P<SyntaxNode>,
    is_directive: &dyn Fn(P<SyntaxNode>) -> bool,
) -> Option<Parent> {
    let extended = ast::get_class_extends_heritage_element(class)?.expression()?;
    let (local, member) = match extended.kind() {
        SyntaxKind::Identifier => (extended, None),
        SyntaxKind::PropertyAccessExpression => (extended.expression()?, extended.name()),
        _ => return None,
    };
    if local.kind() != SyntaxKind::Identifier {
        return None;
    }
    let local = local.text();
    if let Some(own) =
        top_level(file).find(|class| class.name().is_some_and(|name| name.text() == local))
    {
        return (member.is_none() && is_directive(own)).then(|| Parent {
            interfaces: Vec::new(),
            text: format!("{}[{}]", class_interface(own), key(file, local)),
        });
    }
    file.statements().nodes().iter().find_map(|statement| {
        if statement.kind() != SyntaxKind::ImportDeclaration {
            return None;
        }
        let clause = statement.import_clause()?.as_import_clause();
        let imported = match (clause.named_bindings, member) {
            (Some(bindings), Some(member)) if bindings.kind() == SyntaxKind::NamespaceImport => {
                bindings.name().filter(|name| name.text() == local).map(|_| member.text())
            }
            (Some(bindings), None) if bindings.kind() == SyntaxKind::NamedImports => {
                let mut specifiers = bindings.elements().iter();
                specifiers.find_map(|specifier| {
                    let name = specifier.name().filter(|name| name.text() == local)?;
                    Some(specifier.property_name().unwrap_or(name).text())
                })
            }
            _ => None,
        };
        let is_default =
            || clause.name.is_some_and(|name| member.is_none() && name.text() == local);
        let imported = imported.or_else(|| is_default().then_some("default"))?;
        // A bundler can have made the imported name shorter than the class's. That of a default export is not known.
        let mut interfaces = vec![interface("Class", imported)];
        if imported != "default" && imported != local {
            interfaces.push(interface("Class", local));
        }
        // Either can still be being written.
        let module =
            statement.module_specifier().filter(|&name| ast::is_string_literal_like(name))?;
        let module = quoted(module.text());
        is_identifier(imported).then(|| Parent {
            text: format!(
                "{{ named: {}; statics: typeof import({module}).{imported} }}",
                interfaces.join(" | ")
            ),
            interfaces,
        })
    })
}

/// The global interface for the name that classes that extend this one find it by.
fn class_interface(class: P<SyntaxNode>) -> String {
    let is_default = class.modifier_nodes().iter().any(|m| m.kind() == SyntaxKind::DefaultKeyword);
    let name = class.name().map_or("", |name| name.text());
    interface("Class", if is_default { "default" } else { name })
}

/// The classes of a package, from what the Angular compiler writes into its types:
/// `static ɵcmp: i0.ɵɵComponentDeclaration<Class<any>, "selector", exportAs, { inputs }, { outputs }, ...>`.
fn compiled(file: P<SourceFile>, base: &str, code: &mut Code) -> Option<()> {
    let source = file.text().as_bytes();
    if memchr::memmem::find(source, "ɵɵComponentDeclaration<".as_bytes()).is_none()
        && memchr::memmem::find(source, "ɵɵDirectiveDeclaration<".as_bytes()).is_none()
    {
        return None;
    }
    let module = match base.strip_suffix(".d.mts") {
        Some(module) => format!("./{module}.mjs"),
        None => format!("./{}.js", base.strip_suffix(".d.ts")?),
    };
    let module = quoted(&module);
    let exports = exports(file);
    for class in top_level(file) {
        let (Some(name), Some(arguments)) = (class.name(), compiled_arguments(class)) else {
            continue;
        };
        let [_, selector, _, inputs, outputs, ..] = arguments else {
            continue;
        };
        let mut selectors = parse(string_type(*selector).unwrap_or_default());
        // Plain elements match these, too, and the directive may not be in scope.
        selectors.retain(|selector| !selector.tokens.iter().all(|token| is_html(token)));
        let (inputs, outputs) = (compiled_members(*inputs), compiled_members(*outputs));
        let signals = inputs.iter().map(|&(_, member, is_signal)| (member, is_signal));
        let all = signals.chain(outputs.iter().map(|&(_, member, _)| (member, true)));
        let unclear = unclear(file, class, all);
        let names = |members: Vec<(String, &'static str, bool)>| -> Vec<_> {
            members.into_iter().map(|(public, member, _)| (public, member)).collect()
        };
        let inputs = names(inputs);
        let context = context(class, || {
            inputs.iter().filter(|(_, member)| !is_accepting(class, member)).cloned().collect()
        });
        // Angular does not check the value of one that the class only lists, such as one of a class it extends.
        let is_listed = |member: &str| {
            let accepted = format!("ngAcceptInputType_{member}");
            let mut names = class.members().iter().filter_map(|member| member.name());
            !names
                .any(|name| name_text(name).is_some_and(|name| name == member || name == accepted))
        };
        let mut accepted = String::new();
        for (_, member) in inputs.iter().filter(|(_, member)| is_listed(member)) {
            let _ = write!(accepted, "{}: any; ", quoted(member));
        }
        let members = Members { unclear, inputs, outputs: names(outputs), accepted };
        // The template does not say what the parameters of a generic class are.
        let count = class.type_parameters().len();
        let types = exported(class, name, &exports).map(|exported| {
            let class = format!("import({module}).{exported}");
            let made = match count {
                0 => class.clone(),
                _ => format!("{class}<{}>", vec!["any"; count].join(", ")),
            };
            // With `any` a conditional type can take less than with any other type. `__VLS_Taken` compares it to the
            // one with the constraints, or `unknown`.
            let probe = match count {
                0 => String::new(),
                _ => format!("probe: InstanceType<typeof {class}>; "),
            };
            format!("type: abstract new () => {made}; {probe}statics: typeof {class}; {context}")
        });
        let mut names = class.members().iter().filter_map(|member| member.name());
        let is_component = names.any(|name| name_text(name) == Some("ɵcmp"));
        let class = Class {
            name,
            interfaces: interfaces_of(&selectors, is_component),
            types,
            members: Some(members),
            parent: parent(file, class, &|class| compiled_arguments(class).is_some()),
            is_known: true,
        };
        push_class(code, file, ROOT, &class);
    }
    Some(())
}

/// Whether an input takes other types than the member has.
fn is_accepting(class: P<SyntaxNode>, member: &str) -> bool {
    let accepted = format!("ngAcceptInputType_{member}");
    class.members().iter().any(|node| node.name().and_then(name_text) == Some(accepted.as_str()))
}

/// The type arguments of a class's `ɵcmp` or `ɵdir`.
fn compiled_arguments(class: P<SyntaxNode>) -> Option<&'static [P<SyntaxNode>]> {
    class.members().iter().find_map(|member| {
        let name = member.name().filter(|_| member.kind() == SyntaxKind::PropertyDeclaration)?;
        if name.kind() != SyntaxKind::Identifier || !matches!(name.text(), "ɵcmp" | "ɵdir") {
            return None;
        }
        let declared = member.type_node().filter(|t| t.kind() == SyntaxKind::TypeReference)?;
        Some(declared.type_arguments())
    })
}

/// Attributes of HTML that a selector could name.
pub const HTML_ATTRIBUTES: [&str; 42] = [
    "action",
    "align",
    "alt",
    "autocomplete",
    "autofocus",
    "checked",
    "class",
    "content",
    "data",
    "dir",
    "disabled",
    "download",
    "draggable",
    "for",
    "form",
    "headers",
    "height",
    "hidden",
    "href",
    "id",
    "label",
    "lang",
    "list",
    "max",
    "min",
    "multiple",
    "name",
    "open",
    "pattern",
    "placeholder",
    "readonly",
    "required",
    "role",
    "selected",
    "size",
    "src",
    "style",
    "tabindex",
    "title",
    "translate",
    "type",
    "value",
];

/// `{ "member": { "alias": "name"; "required": false; } }`, or `{ "member": "name" }` before Angular 16. With whether
/// the member is a signal.
fn compiled_members(map: P<SyntaxNode>) -> Vec<(String, &'static str, bool)> {
    if map.kind() != SyntaxKind::TypeLiteral {
        return Vec::new();
    }
    let property = |member: P<SyntaxNode>| {
        let name = member.name().filter(|_| member.kind() == SyntaxKind::PropertySignature)?;
        Some((name_text(name)?, member.type_node()?))
    };
    let members = map.members().iter().filter_map(|&member| {
        let (name, value) = property(member)?;
        if value.kind() != SyntaxKind::TypeLiteral {
            return Some((string_type(value)?.to_string(), name, false));
        }
        let option = |name| {
            let mut options = value.members().iter().filter_map(|&option| property(option));
            options.find_map(|(key, value)| (key == name).then_some(value))
        };
        let is_signal = option("isSignal").is_some_and(|value| {
            value.kind() == SyntaxKind::LiteralType
                && value.as_literal_type_node().literal.kind() == SyntaxKind::TrueKeyword
        });
        Some((string_type(option("alias")?)?.to_string(), name, is_signal))
    });
    members.collect()
}

fn string_type(node: P<SyntaxNode>) -> Option<&'static str> {
    if node.kind() != SyntaxKind::LiteralType {
        return None;
    }
    let literal = node.as_literal_type_node().literal;
    ast::is_string_literal_like(literal).then(|| literal.text())
}

fn name_text(name: P<SyntaxNode>) -> Option<&'static str> {
    (name.kind() == SyntaxKind::Identifier || ast::is_string_literal_like(name))
        .then(|| name.text())
}

/// Those of the members, with whether each is a signal, that `has_known_type` is not true for. And the setters that the
/// class has instead of those of its parent.
fn unclear(
    file: P<SourceFile>,
    class: P<SyntaxNode>,
    members: impl Iterator<Item = (&'static str, bool)>,
) -> Vec<&'static str> {
    let setters = class.members().iter().filter(|node| node.kind() == SyntaxKind::SetAccessor);
    let setters = setters.filter_map(|node| Some((name_text(node.name()?)?, true)));
    let all = members.chain(setters);
    all.filter(|&(member, is_signal)| !has_known_type(file, class, member, is_signal))
        .map(|(member, _)| member)
        .collect()
}

/// Whether the declared type of an input or output is the one that Angular checks.
fn has_known_type(
    file: P<SourceFile>,
    class: P<SyntaxNode>,
    member: &str,
    is_signal: bool,
) -> bool {
    let text = |node| text_of(file, node);
    let accepted = format!("ngAcceptInputType_{member}");
    let mut declared = None;
    let mut setter = None;
    for &node in class.members() {
        let name = node.name().and_then(name_text);
        if name == Some(accepted.as_str()) {
            return true;
        }
        if name == Some(member) {
            if node.kind() == SyntaxKind::SetAccessor {
                setter = node.parameters().first().and_then(|value| value.type_node()).map(text);
            } else {
                declared = node.type_node().map(text);
            }
        }
    }
    // The type of the property is the getter's, and only `ngAcceptInputType_name` would tell what the setter takes.
    if let (Some(getter), Some(setter)) = (declared, setter)
        && getter != setter
    {
        return false;
    }
    let declared = declared.or(setter).unwrap_or_default();
    // With `any` for a parameter these are narrower than `any`: `keyof any` is `string | number | symbol`.
    let is_computed = !class.type_parameters().is_empty()
        && (declared.contains("keyof ") || declared.contains(" extends "));
    // An input that is not a signal can take one.
    let takes_signal =
        !is_signal && (declared.contains("InputSignal") || declared.contains("ModelSignal"));
    !is_computed && !takes_signal
}

fn text_of(file: P<SourceFile>, node: P<SyntaxNode>) -> &'static str {
    let end = node.end().source_offset().unwrap_or_default() as usize;
    &file.text()[get_token_pos_of_node(node, file, false) as usize..end]
}

/// What an input of the project takes, if that is not the type of its property.
fn accepted_type(
    file: P<SourceFile>,
    class: P<SyntaxNode>,
    member: &str,
    class_type: &str,
) -> Option<String> {
    let accepted = format!("ngAcceptInputType_{member}");
    let mut getter = None;
    let mut setter = None;
    for &node in class.members() {
        let Some(name) = node.name().and_then(name_text) else {
            continue;
        };
        if name == accepted {
            return Some(format!("(typeof {class_type})[{}]", quoted(name)));
        }
        if name == member && node.kind() == SyntaxKind::SetAccessor {
            setter = node.parameters().first().and_then(|value| value.type_node());
        } else if name == member && node.kind() == SyntaxKind::GetAccessor {
            getter = node.type_node();
        }
    }
    let (getter, setter) = (getter?, setter?);
    if is_closed(setter) {
        return Some(text_of(file, setter).to_string());
    }
    let parts = |node: P<SyntaxNode>| match node.kind() {
        SyntaxKind::UnionType => node.as_union_type_node().types().nodes().to_vec(),
        _ => vec![node],
    };
    let known: Vec<_> = parts(getter).into_iter().map(|part| text_of(file, part)).collect();
    let mut accepted = format!("{class_type}[{}]", quoted(member));
    for part in parts(setter) {
        let text = text_of(file, part);
        if known.contains(&text) {
            continue;
        }
        if is_closed(part) {
            let _ = write!(accepted, " | ({text})");
        } else if !is_object(part) {
            // A name is only known in its module, and can stand for strings.
            accepted.push_str(" | string");
        }
    }
    Some(accepted)
}

/// Whether no string is of this type.
fn is_object(node: P<SyntaxNode>) -> bool {
    match node.kind() {
        SyntaxKind::ArrayType
        | SyntaxKind::TupleType
        | SyntaxKind::TypeLiteral
        | SyntaxKind::FunctionType => true,
        SyntaxKind::TypeOperator => {
            node.as_type_operator_node().operator == SyntaxKind::ReadonlyKeyword
        }
        SyntaxKind::TypeReference => {
            is_array_name(node.as_type_reference_node().type_name().text())
        }
        _ => false,
    }
}

fn is_array_name(name: &str) -> bool {
    matches!(name, "Array" | "ReadonlyArray")
}

/// Whether a type has no names but those of arrays, so that it means the same in another module.
fn is_closed(node: P<SyntaxNode>) -> bool {
    let is_known = match node.kind() {
        SyntaxKind::Identifier => is_array_name(node.text()),
        kind => matches!(
            kind,
            SyntaxKind::StringKeyword
                | SyntaxKind::NumberKeyword
                | SyntaxKind::BooleanKeyword
                | SyntaxKind::BigIntKeyword
                | SyntaxKind::ObjectKeyword
                | SyntaxKind::SymbolKeyword
                | SyntaxKind::UndefinedKeyword
                | SyntaxKind::UnknownKeyword
                | SyntaxKind::AnyKeyword
                | SyntaxKind::NullKeyword
                | SyntaxKind::TrueKeyword
                | SyntaxKind::FalseKeyword
                | SyntaxKind::StringLiteral
                | SyntaxKind::NumericLiteral
                | SyntaxKind::LiteralType
                | SyntaxKind::UnionType
                | SyntaxKind::ParenthesizedType
                | SyntaxKind::ArrayType
                | SyntaxKind::TypeOperator
                | SyntaxKind::TypeReference
        ),
    };
    is_known && !node.for_each_child(&mut |child| !is_closed(child))
}

/// Whether elements can have what a token stands for without any directive.
fn is_html(token: &str) -> bool {
    match token.strip_prefix('[') {
        Some(rest) => HTML_ATTRIBUTES.contains(&rest.split(['=', ']']).next().unwrap_or_default()),
        None => token.starts_with('.') || !token.contains('-'),
    }
}

/// The global interface for the alternatives of a selector that no attribute and no element's name lead to.
pub fn any_element() -> String {
    interface("Component", "*")
}

/// The global interfaces for the alternatives of a selector, each with the types of what else they ask of an element:
/// `[needed, [excluded] | [excluded]]`. There are none if one of the alternatives asks for nothing else.
fn interfaces_of(selectors: &[Selector], is_component: bool) -> Vec<(String, Vec<String>)> {
    let mut interfaces: Vec<(String, Vec<String>)> = Vec::new();
    for Selector { tokens, excluded } in selectors {
        // One that few elements have: the tag of a component, else an attribute, so that a tag leads to its component only.
        let find =
            |is_wanted: &dyn Fn(&String) -> bool| tokens.iter().find(|token| is_wanted(token));
        let is_attribute = |token: &String| attribute_name(token).is_some();
        let is_own_tag = |token: &String| is_element(token) && !is_html(token);
        let found = find(&|token| is_component && is_own_tag(token))
            .or_else(|| find(&|token| is_attribute(token) && !is_html(token)))
            .or_else(|| find(&is_own_tag))
            .or_else(|| find(&is_attribute))
            .or_else(|| find(&|token| is_element(token)));
        let needed = tokens.iter().filter(|token| Some(*token) != found);
        let has_condition = tokens.len() > usize::from(found.is_some()) || !excluded.is_empty();
        let name = match found {
            None => any_element(),
            Some(token) => match attribute_name(token) {
                Some(name) => interface("Directive", name),
                // Next to the component of that name.
                None if has_condition && !is_component => interface("Element", token),
                None => interface("Component", token),
            },
        };
        let condition = if has_condition {
            let excluded = excluded.iter().map(|tokens| format!("[{}]", union(tokens)));
            let excluded: Vec<String> = excluded.collect();
            let excluded =
                if excluded.is_empty() { "never".to_string() } else { excluded.join(" | ") };
            vec![format!("[{}, {excluded}]", union(needed))]
        } else {
            Vec::new()
        };
        match interfaces.iter_mut().find(|(other, _)| *other == name) {
            Some((_, conditions)) if conditions.is_empty() || condition.is_empty() => {
                conditions.clear();
            }
            Some((_, conditions)) => conditions.extend(condition),
            None => interfaces.push((name, condition)),
        }
    }
    interfaces
}

/// The type for any of the strings.
pub fn union(texts: impl IntoIterator<Item = impl AsRef<str>>) -> String {
    let texts: Vec<String> = texts.into_iter().map(|text| quoted(text.as_ref())).collect();
    if texts.is_empty() { "never".to_string() } else { texts.join(" | ") }
}

/// What the class of a file has as its name in the global interfaces, where others can have the same name.
fn key(file: P<SourceFile>, class: &str) -> String {
    quoted(&format!("{}#{class}", file.file_name()))
}

/// Declares a global interface that another file can have members for, so that its name is known without one. In the
/// module of a template it must not hide the global one.
fn global(root: &str, interface: &str) -> String {
    let declared = format!("interface {interface} {{}}");
    if root == ROOT { declared + "\n" } else { format!("declare global {{ {declared} }}\n") }
}

/// Adds a class to the interfaces of its selectors, those to the interface `root`, and the class to one for its name, where those that extend it find it.
fn push_class(code: &mut Code, file: P<SourceFile>, root: &str, class: &Class) {
    let name = class.name.text();
    let key = key(file, name);
    code.push(if code.is_empty() { "declare global {\n" } else { "" });
    let mut types = format!("{{ {}}}", class.types.as_deref().unwrap_or_default());
    if let Some(members) = &class.members {
        let own = class.name.parent().map_or_else(String::new, class_interface);
        for interface in class.parent.iter().flat_map(|parent| &parent.interfaces) {
            code.push(&global(root, interface));
        }
        let _ = write!(
            code.text,
            "interface {own} {{ {key}: {{ name: {key}; {}inputs: {{",
            class.types.as_deref().unwrap_or_default()
        );
        push_members(&mut code.text, &members.inputs);
        code.push(" }; outputs: {");
        push_members(&mut code.text, &members.outputs);
        let _ = write!(code.text, " }}; unclear: {}", union(&members.unclear));
        if !members.accepted.is_empty() {
            let _ = write!(code.text, "; accepted: {{ {}}}", members.accepted);
        }
        if let Some(parent) = &class.parent {
            let _ = write!(code.text, "; parent: {}", parent.text);
        }
        code.push(" } }\n");
        if class.is_known {
            types = format!("{own}[{key}]");
        }
    }
    if class.types.is_none() {
        return;
    }
    let end = class.name.end().source_offset().unwrap_or_default() as usize;
    let span = Span::new(end - name.len().min(end), end);
    for (interface, conditions) in &class.interfaces {
        let mut extended = String::new();
        // A class with another selector that is found by no name, or by that of an element, can be in the same one.
        if root != ROOT && (*interface == any_element() || interface.starts_with("__VLS_Element_"))
        {
            code.push(&global(root, interface));
            extended = format!(" extends globalThis.{interface}");
        }
        let _ = write!(
            code.text,
            "interface {root} {{ {interface}: {interface} }}\ninterface {interface}{extended} {{\n"
        );
        // Every declaration has this one, so that the selector leads to all of them.
        code.mapped("tag", span, Kind::ATOM, Feature::Definition);
        let _ = write!(code.text, ": true;\n{key}: ");
        if !conditions.is_empty() {
            let _ = write!(code.text, "{{ on: {} }} & ", conditions.join(" | "));
        }
        let _ = write!(code.text, "{types};\n}}\n");
    }
}

fn push_members(text: &mut String, members: &[(String, &'static str)]) {
    for (name, member) in members {
        let _ = write!(text, " {}: {};", quoted(name), quoted(member));
    }
}

/// The name and call of `@name(...)`.
pub fn decorator(node: P<SyntaxNode>) -> Option<(&'static str, P<SyntaxNode>)> {
    if node.kind() != SyntaxKind::Decorator {
        return None;
    }
    let call = node.as_decorator().expression;
    if call.kind() != SyntaxKind::CallExpression {
        return None;
    }
    let callee = call.expression().filter(|callee| callee.kind() == SyntaxKind::Identifier)?;
    Some((callee.text(), call))
}

/// Whether the argument of `@Input()` has a `transform`, or can have one that is declared elsewhere.
fn can_transform(argument: P<SyntaxNode>) -> bool {
    if argument.kind() != SyntaxKind::ObjectLiteralExpression {
        return !ast::is_string_literal_like(argument);
    }
    let mut names =
        argument.properties().iter().map(|property| property.name().and_then(name_text));
    names.any(|name| name.is_none_or(|name| name == "transform"))
}

pub fn option(options: P<SyntaxNode>, name: &str) -> Option<P<SyntaxNode>> {
    property(options, name)
        .filter(|property| property.kind() == SyntaxKind::PropertyAssignment)?
        .initializer()
}

/// Can be `{ name }`, too, whose value is written elsewhere.
fn property(options: P<SyntaxNode>, name: &str) -> Option<P<SyntaxNode>> {
    if options.kind() != SyntaxKind::ObjectLiteralExpression {
        return None;
    }
    let mut properties = options.properties().iter().copied();
    properties.find(|property| property.name().and_then(name_text) == Some(name))
}

pub fn string_option(options: P<SyntaxNode>, name: &str) -> Option<&'static str> {
    option(options, name)
        .map(bare)
        .filter(|&value| ast::is_string_literal_like(value))
        .map(|v| v.text())
}

/// A member with the inputs that the context of a structural directive can depend on, if its class says which type that
/// has. Nothing, too, if there can be a type parameter that the inputs known here do not tell: one of a base class, or
/// one that no input is about. Inputs with a transform tell none, in Angular either.
fn context(class: P<SyntaxNode>, inputs: impl FnOnce() -> Vec<(String, &'static str)>) -> String {
    let has_guard = class.members().iter().any(|member| {
        member.kind() == SyntaxKind::MethodDeclaration
            && member.name().is_some_and(|name| {
                name.kind() == SyntaxKind::Identifier && name.text() == "ngTemplateContextGuard"
            })
    });
    if !has_guard {
        return String::new();
    }
    let inputs = inputs();
    let is_told = |parameter: &str| {
        class.members().iter().any(|&member| {
            let is_input = member
                .name()
                .and_then(ast::try_get_text_of_property_name)
                .is_some_and(|name| inputs.iter().any(|&(_, input)| input == name));
            is_input
                && ast::get_source_file_of_node(member).is_some_and(|file| {
                    let start = get_token_pos_of_node(member, file, false) as usize;
                    let end = member.end().source_offset().unwrap_or_default() as usize;
                    mentions(&file.text()[start..end], parameter)
                })
        })
    };
    let is_known = class.type_parameters().is_empty()
        || ast::get_class_extends_heritage_element(class).is_none()
            && class
                .type_parameters()
                .iter()
                .all(|parameter| parameter.name().is_some_and(|name| is_told(name.text())));
    let mut result = String::new();
    if is_known {
        result.push_str("context: {");
        push_members(&mut result, &inputs);
        result.push_str(" }; ");
    }
    result
}

/// Without parentheses and `as const`.
fn bare(node: P<SyntaxNode>) -> P<SyntaxNode> {
    ast::skip_outer_expressions(node, ast::OuterExpressionKinds::All)
}

/// The name for templates, unless the options give one that is not written there.
fn public_name(options: Option<P<SyntaxNode>>, name: &'static str) -> Option<&'static str> {
    match options.filter(|&options| property(options, "alias").is_some()) {
        Some(options) => string_option(options, "alias"),
        None => Some(name),
    }
}

fn members(file: P<SourceFile>, class: P<SyntaxNode>, class_type: Option<&str>) -> Members {
    let mut result = Members::default();
    for &member in class.members() {
        let is_property = matches!(
            member.kind(),
            SyntaxKind::PropertyDeclaration | SyntaxKind::GetAccessor | SyntaxKind::SetAccessor
        );
        let Some(name) = member.name().filter(|_| is_property).and_then(name_text) else {
            continue;
        };
        for (decorator, call) in member.modifier_nodes().iter().filter_map(|&node| decorator(node))
        {
            let argument = call.arguments().first().copied().map(bare);
            let public = match argument.filter(|&argument| ast::is_string_literal_like(argument)) {
                Some(alias) => Some(alias.text()),
                None => public_name(argument, name),
            };
            let Some(public) = public.map(str::to_string) else {
                continue;
            };
            match decorator {
                // A transform takes other types than the member has.
                "Input" => {
                    // One that takes a signal itself looks like `input()`.
                    if argument.is_some_and(can_transform)
                        || !has_known_type(file, class, name, false)
                    {
                        result.unclear.push(name);
                    }
                    let is_written = argument.is_none_or(|argument| {
                        ast::is_string_literal_like(argument)
                            || argument.kind() == SyntaxKind::ObjectLiteralExpression
                                && argument
                                    .properties()
                                    .iter()
                                    .all(|property| property.kind() != SyntaxKind::SpreadAssignment)
                    });
                    let accepted = match argument.and_then(|a| property(a, "transform")) {
                        // A transform takes other types than the member has.
                        Some(_) => {
                            let declared = argument
                                .and_then(|argument| option(argument, "transform"))
                                .filter(|value| value.kind() == SyntaxKind::ArrowFunction)
                                .and_then(|value| value.parameters().first()?.type_node())
                                .filter(|&declared| is_closed(declared));
                            Some(declared.map_or("any", |node| text_of(file, node)).to_string())
                        }
                        None if is_written => class_type
                            .and_then(|class_type| accepted_type(file, class, name, class_type)),
                        // Options from elsewhere can have a transform.
                        None => Some("any".to_string()),
                    };
                    if let Some(accepted) = accepted {
                        let key = quoted(name);
                        let _ = write!(result.accepted, "{key}: {accepted}; ");
                    }
                    result.inputs.push((public, name));
                }
                "Output" => result.outputs.push((public, name)),
                _ => {}
            }
        }
        // `input()`, `input.required()`
        let initializer = (member.kind() == SyntaxKind::PropertyDeclaration)
            .then(|| member.initializer())
            .flatten()
            .filter(|value| value.kind() == SyntaxKind::CallExpression);
        let Some(call) = initializer else {
            continue;
        };
        let Some(mut callee) = call.expression() else {
            continue;
        };
        if callee.kind() == SyntaxKind::PropertyAccessExpression
            && callee.name().is_some_and(|name| name.text() == "required")
            && let Some(object) = callee.expression()
        {
            callee = object;
        }
        if callee.kind() != SyntaxKind::Identifier {
            continue;
        }
        let Some(public) = public_name(call.arguments().last().copied(), name) else {
            continue;
        };
        match callee.text() {
            "input" => result.inputs.push((public.to_string(), name)),
            "model" => {
                result.inputs.push((public.to_string(), name));
                result.outputs.push((format!("{public}Change"), name));
            }
            "output" | "outputFromObservable" => result.outputs.push((public.to_string(), name)),
            _ => {}
        }
    }
    let all = result.inputs.iter().chain(&result.outputs).map(|&(_, member)| (member, true));
    let unclear = unclear(file, class, all);
    result.unclear.extend(unclear);
    result
}
