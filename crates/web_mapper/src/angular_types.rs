//! What the templates of a project know about its Angular components, directives and pipes.
//!
//! A template names them by their selectors, which are no part of their types. So each module that declares some also
//! gets a file that adds them to global interfaces, one for each selector, and the code generated for a template looks
//! them up there. The checker connects the two, whichever file changes. A template in a file of its own finds its class
//! in the same way, by its path.

use std::fmt::Write as _;
use std::sync::LazyLock;

use rustc_hash::FxHashMap;
use tsrs_ast::{self as ast, Kind as SyntaxKind, Node as SyntaxNode, SourceFile};
use tsrs_core::{P, tspath};
use tsrs_scanner::get_token_pos_of_node;
use tsrs_spanmap::{Feature, Kind};

use crate::angular_facts::{strings, variables};
use crate::angular_selector::{Selector, attribute_name, is_element, parse};
use crate::code::{Code, Span};
use crate::expression::{is_identifier, quoted};
use crate::vue::markup::is_native;
use crate::{Options, Output};

/// Types for the generated code of a template. They are once in a project, as `__VLS_Types` in the module `@angular/core`:
/// every edit checks the template's own code again, but not these. Without that module, or if it is somewhere else
/// (`Options::SHARED`), the code of each template has them. None uses `keyof __VLS_Angular`:
/// with packages it has hundreds of names, and the checker would build that union again after every edit. So `__VLS_On`
/// adds `never` for every other name. `T` is one of the global interfaces, or `any` for an unknown selector. `C` and `D`
/// are the classes whose selectors match an element, of those that `__VLS_Found` gets the interfaces of, known or not: the
/// component that its name leads to, and the others. `H` is what the element has, see `angular_selector`. Which directives
/// are in scope is not known. So the type of a component's input decides, then those of the directives, each of which a
/// value has to fit (`__VLS_Every`), unless no value would, and an event of the DOM that is also the output of a directive
/// can be either. `E` are classes, too, those for a structural directive: the variables have types if all of them say
/// which, and one that narrows is enough.
/// `__VLS_Held` is what has the input `K` as a member, if a value is assigned to that and it has the same name.
/// `__VLS_Of` has the member that a class, or the nearest of those it extends, has for the public name `K`. A class is
/// found by its name and type, so one that adds nothing to what it extends finds itself, too: `S` has the classes that
/// were seen. It does not use `Exclude`: if `T` or `never` is the result, the checker first compares `T` with `U` to
/// simplify the type, which for a type that refers to itself does not end if the class is a type parameter.
///
/// `__VLS_With` adds what the host directives of the classes give the element. `inputs` and `outputs` of such an entry lead
/// to the public names of the class `via`, which is `never` if it is not found. One that is on the element by its own
/// selector, too, only has its own names, like in Angular. TypeScript finds one more conditional type that refers to
/// itself in `__VLS_InputOf` too deep, and has `any` for it then.
///
/// `__VLS_make` is the function that makes an instance of a generic class from the values of its inputs, like the one that
/// Angular checks: the checker infers the type parameters. `__VLS_unset` has `any` for the inputs without a value. The
/// class then has that instance, too, as `made`. Of several generic classes with one selector none is made. Its
/// members that are `computed` from a type parameter are not known then. It takes `__VLS_Inputs`, what the inputs that the
/// entry `E` knows have in its instance `I`. One that is only `listed` tells type parameters, but takes anything. So do an
/// input that is not known and an attribute that is no input: the checker writes the message of a problem in the call
/// after every edit, though it is not shown, and infers again.
///
/// `__VLS_Reference` is what `#name` stands for: the one of the classes `E`, which are the components of the element or
/// those that export `K`, or `D` without one. Of several only some can be in scope, so that is `any`. A host directive
/// without a selector is only on the elements of the classes `O` that name it (`__VLS_Hosted`).
const HELPERS: &str = "\
type __VLS_One<F> = [F] extends [never] ? (inputs: any) => any : (F extends unknown ? (f: F) => void : never) extends (f: infer G) => void ? [F] extends [G] ? F : (inputs: any) => any : never;
type __VLS_Typed<E, I> = __VLS_Any<I> extends true ? E : E extends { make: any } ? E & { made: I } : E;
type __VLS_Instance<E> = E extends { made: infer I } ? I : __VLS_InstanceOf<E>;
type __VLS_On<N extends string> = (__VLS_Angular & { [name: string]: never })[N];
type __VLS_Lookup<K extends string> = __VLS_Or<__VLS_On<K>, any>;
type __VLS_Entry<T> = __VLS_Any<T> extends true ? any : T[Exclude<keyof T, \"tag\">];
type __VLS_Members<E> = __VLS_Public<__VLS_InstanceOf<__VLS_Or<E, any>>> & { [name: string]: any };
type __VLS_Public<T> = { [P in keyof T]: T[P] };
type __VLS_Fits<S, H> = S extends [infer A, infer N] ? [A] extends [H] ? [Extract<N, [H]>] extends [never] ? true : never : never : never;
type __VLS_Match<E, H> = E extends { on: infer S } ? [__VLS_Fits<S, H>] extends [never] ? never : E : E;
type __VLS_Found<N extends string, H> = __VLS_Match<__VLS_Each<__VLS_On<N>>, H>;
type __VLS_With<E> = E | __VLS_Without<__VLS_Bring<E>, E extends { name: infer Q } ? Q : never>;
type __VLS_Without<B, N> = B extends { via: infer V } ? [V] extends [never] ? B : V extends { name: N } ? never : B : never;
type __VLS_Bring<E, S = never> = E extends { hosts: any } | { parent: any } ? E extends { name: infer Q } ? [Q] extends [S] ? never : __VLS_Brought<E, S | Q> | __VLS_Bring<__VLS_Parent<E, S | Q>, S | Q> : never : never;
type __VLS_Brought<E, S> = E extends { hosts: infer H } ? H extends { inputs: infer I; outputs: infer O } ? { via: __VLS_HostClass<H>; name: \"\"; inputs: I; outputs: O } | __VLS_Bring<__VLS_HostClass<H>, S> : never : never;
type __VLS_HostClass<H> = H extends { of: infer P } ? P extends { named: infer N; statics: infer T } ? __VLS_Any<T> extends true ? never : __VLS_Same<__VLS_Each<N>, T> : P : never;
type __VLS_InputOf<E, K extends string> = E extends { via: infer V } ? __VLS_InputBy<V, __VLS_Of<V, \"inputs\", __VLS_Of<E, \"inputs\", K>>> : __VLS_InputBy<E, __VLS_Of<E, \"inputs\", K>>;
type __VLS_InputBy<E, M> = E extends { type: any } ? __VLS_Taken<E, __VLS_Instance<E>, __VLS_Known<E, M>, __VLS_InstanceOf<E>> : never;
type __VLS_Known<E, M> = E extends { computed: any } ? E extends { made: any } ? M : Exclude<M, __VLS_Computed<E>> : M;
type __VLS_Computed<E, S = never> = E extends { inputs: infer M; name: infer Q } ? (E extends { computed: infer U } ? U : never) | Exclude<__VLS_Computed<__VLS_Parent<E, S | Q>, S | Q>, M[keyof M]> : never;
type __VLS_Input<C, D, K extends string> = __VLS_Or<__VLS_InputOf<C, K>, __VLS_Every<__VLS_Or<__VLS_InputOf<D, K>, any>, D, K>>;
type __VLS_Every<V, D, K extends string> = __VLS_Any<V> extends true ? any : (D extends unknown ? [__VLS_InputOf<D, K>] extends [never] ? never : (value: __VLS_InputOf<D, K>) => void : never) extends (value: infer W) => void ? __VLS_Or<W, V> : V;
type __VLS_TwoWay<C, D, K extends string> = __VLS_Input<C, D, K> | import(\"@angular/core\").Signal<__VLS_Input<C, D, K>>;
type __VLS_Emitted<V> = __VLS_Any<V> extends true ? any : V extends { emit(value?: infer E): void } ? [E] extends [undefined] ? V extends import(\"@angular/core\").EventEmitter<infer F> ? F : E : E : V extends { subscribe(next: (value: infer E) => void): any } ? E : any;
type __VLS_Given<E, I, M> = M extends __VLS_Unclear<E> ? never : M extends keyof I ? __VLS_Emitted<I[M]> : __VLS_Emitted<__VLS_Hidden<I, M>>;
type __VLS_OutputOf<E, K extends string> = E extends { via: infer V } ? __VLS_OutputBy<V, __VLS_Of<V, \"outputs\", __VLS_Of<E, \"outputs\", K>>> : __VLS_OutputBy<E, __VLS_Of<E, \"outputs\", K>>;
type __VLS_OutputBy<E, M> = E extends { type: any } ? __VLS_Given<E, __VLS_Instance<E>, __VLS_Known<E, M>> : never;
type __VLS_Emits<O, K, E> = [O] extends [never] ? E : K extends keyof HTMLElementEventMap ? any : O;
type __VLS_Unclaimed<E, K extends string, V> = [__VLS_Of<E, \"outputs\", K>] extends [never] ? V : any;
type __VLS_Output<C, D, K extends string, E> = __VLS_Or<__VLS_OutputOf<C, K>, __VLS_Emits<__VLS_OutputOf<D, K>, K, __VLS_Unclaimed<C | D, K, E>>>;
type __VLS_AnyEvent<C, D, K extends string, E> = __VLS_Output<C, D, K, E>;
type __VLS_AnyOutput<C, D, K extends string, E> = __VLS_Unclaimed<C | D, K, E>;
type __VLS_Coerced<M extends string> = { accepted: { [P in M]: any } } | { statics: { [P in `ngAcceptInputType_${M}`]: any } };
type __VLS_Restricted<E, I, M> = M extends string ? M extends __VLS_Unclear<E> ? any : E extends __VLS_Coerced<M> ? any : M extends keyof I ? I[M] extends import(\"@angular/core\").InputSignalWithTransform<any, any> ? any : I : I : never;
type __VLS_Held<E, K extends string> = E extends { type: abstract new (...args: any) => infer I } ? __VLS_Restricted<E, I, Extract<__VLS_Of<E, \"inputs\", K>, K>> : never;
type __VLS_Transform<T> = __VLS_Any<T> extends true ? any : __VLS_InstanceOf<__VLS_Entry<T>> extends { transform: infer F } ? F : any;
type __VLS_Statics<E> = E extends { statics: infer S } ? S : E extends { type: infer S } ? S : any;
type __VLS_AnyContext = (directive: any, context: any) => context is any;
type __VLS_GuardOf<S, K extends string> = S extends { [P in `ngTemplateGuard_${K}`]: infer G } ? G : never;
type __VLS_Stop<E, K extends string> = __VLS_Any<E> extends true ? () => void : \"binding\" extends __VLS_GuardOf<__VLS_Statics<E>, K> ? () => never : () => void;
type __VLS_Components<E> = E extends { component: true } ? E : never;
type __VLS_Exporting<E, K extends string> = E extends { exported: infer N } ? K extends N ? E : never : never;
type __VLS_HostsOf<E> = E extends { hosts: { name: infer H extends string } } ? H : never;
type __VLS_Hosted<E, O> = E extends { name: `${string}#${__VLS_HostsOf<O>}` } ? E : never;
type __VLS_Only<N, U = N> = N extends unknown ? [U] extends [N] ? N : never : never;
type __VLS_Reference<E, D> = [E] extends [never] ? D : [__VLS_Only<E extends { name: infer N } ? N : never>] extends [never] ? any : __VLS_Instance<E>;
type __VLS_Event<K extends string, M, E, H> = K extends keyof M ? M[K] : true extends __VLS_Open<E> ? any : __VLS_Unclaimed<__VLS_Found<\"__VLS_Plain_all\", H>, K, Event>;
type __VLS_Open<E, S = never> = E extends { via: infer V } ? [V] extends [never] ? true : never : E extends { open: true } ? true : E extends { parent: any; name: infer Q } ? [__VLS_Parent<E, S | Q>] extends [never] ? true : __VLS_Open<__VLS_Parent<E, S | Q>, S | Q> : never;
type __VLS_Dom<K extends string> = K extends keyof HTMLElementTagNameMap ? HTMLElementTagNameMap[K] : K extends keyof HTMLElementDeprecatedTagNameMap ? HTMLElementDeprecatedTagNameMap[K] : HTMLElement;
type __VLS_Pipe<C> = C extends new (...args: any) => { transform: infer F } ? F : any;
type __VLS_Written<T> = T extends import(\"@angular/core\").WritableSignal<infer V> ? V : T;
type __VLS_Target<T> = typeof import(\"@angular/core\") extends { ɵassertType: any } ? T : unknown;
type __VLS_TemplateRef = import(\"@angular/core\").TemplateRef<any>;
type __VLS_AnimationEvent = import(\"@angular/core\").AnimationCallbackEvent;
";

/// Those that the file with the classes needs, too, for `__VLS_Inputs`.
const CLASS_HELPERS: &str = "\
type __VLS_Any<T> = 0 extends 1 & T ? true : false;
type __VLS_InstanceOf<E> = __VLS_Any<E> extends true ? any : E extends { type: abstract new (...args: any) => infer I } ? I : any;
type __VLS_Each<T> = T extends unknown ? T[Exclude<keyof T, \"tag\">] : never;
type __VLS_Or<T, D> = [T] extends [never] ? D : T;
type __VLS_Accepted<V> = __VLS_Any<V> extends true ? any : V extends import(\"@angular/core\").InputSignalWithTransform<any, infer W> ? W : V;
type __VLS_Same<E, S> = E extends { statics: infer T } ? __VLS_Any<T> extends true ? never : [T, S] extends [S, T] ? E : never : never;
type __VLS_Parent<E, S> = E extends { parent: infer P } ? P extends { named: infer N; statics: infer T } ? __VLS_Any<T> extends true ? never : Exclude<__VLS_Same<__VLS_Each<N>, T>, { name: S }> : P : never;
type __VLS_Named<M, K> = K extends string ? M extends { [Q in K]: infer N extends string } ? N : never : never;
type __VLS_Of<E, L extends string, K, S = never> = E extends { [P in L]: infer M } & { name: infer Q } ? __VLS_Or<__VLS_Named<M, K>, __VLS_Less<__VLS_Of<__VLS_Parent<E, S | Q>, L, K, S | Q>, M[keyof M]>> : never;
type __VLS_Less<T, U> = T extends U ? never : T & string;
type __VLS_Unclear<E, S = never> = E extends { unclear: infer U; inputs: infer M; name: infer Q } ? U | Exclude<__VLS_Unclear<__VLS_Parent<E, S | Q>, S | Q>, M[keyof M]> : never;
type __VLS_Taken<E, I, M, A> = M extends string ? E extends { accepted: { [P in M]: infer A } } ? A : E extends { statics: { [P in `ngAcceptInputType_${M}`]: infer A } } ? A : M extends __VLS_Unclear<E> ? __VLS_Passed<E, M> : M extends keyof I & keyof A ? __VLS_Kept<A[M], I[M]> : __VLS_Accepted<__VLS_Hidden<I, M>> : never;
type __VLS_Hidden<I, M> = unknown extends I[M] ? any : I[M];
type __VLS_Passed<E, M extends string, S = never> = E extends { accepted: { [P in M]: infer A } } ? A : E extends { unclear: infer U; name: infer Q } ? M extends U ? never : __VLS_Passed<__VLS_Parent<E, S | Q>, M, S | Q> : never;
type __VLS_Kept<A, V> = __VLS_Any<A> extends true ? V : [A] extends [import(\"@angular/core\").InputSignalWithTransform<any, any>] ? __VLS_Accepted<V> : V;
type __VLS_Names<E, S = never> = E extends { inputs: infer M; name: infer Q } ? keyof M | __VLS_Names<__VLS_Parent<E, S | Q>, S | Q> : never;
type __VLS_Told<E, I, M, A> = E extends { listed: infer L } ? M extends L & keyof I & keyof A ? __VLS_Kept<A[M], I[M]> : __VLS_Taken<E, I, M, A> : __VLS_Taken<E, I, M, A>;
type __VLS_Inputs<E, I> = { [P in __VLS_Names<E> & string]: [__VLS_Told<E, any, __VLS_Of<E, \"inputs\", P>, any>] extends [never] ? any : __VLS_Told<E, I, __VLS_Of<E, \"inputs\", P>, __VLS_InstanceOf<E>> } & { [name: string]: any };
";

/// How a file with `Options::SHARED` gets those of the `@angular/core` that it imports. They are always written as
/// `__VLS_Types.__VLS_Or`: by an alias of its own the checker would make each of them again.
const IMPORT: &str = "import type { __VLS_Types } from \"@angular/core\";\n";

/// What the code of a template needs of the types above.
pub fn helpers(options: Options) -> &'static str {
    static OWN: LazyLock<String> = LazyLock::new(|| {
        let types = namespace(&[HELPERS, CLASS_HELPERS]);
        format!("declare global {{ interface __VLS_Angular {{}} }}\n{types}")
    });
    if options.has(Options::SHARED) { IMPORT } else { &OWN }
}

/// The last line has the name, too, for `Code::without_unused`.
fn namespace(types: &[&str]) -> String {
    format!("declare namespace __VLS_Types {{\n{}}} // __VLS_Types\n", types.concat())
}

/// Where the types of `@angular/core` are since Angular 12, 13 and 21.
pub const CORE: [&str; 3] = [
    "node_modules/@angular/core/core.d.ts",
    "node_modules/@angular/core/index.d.ts",
    "node_modules/@angular/core/types/core.d.ts",
];

/// The global interface with only this class, if its file is a test: only templates in the same file can have it. Often it
/// stands in for one of the project that has the same selector.
pub fn own_interface(file_name: &str, class: &str) -> Option<String> {
    file_name.ends_with(".spec.ts").then(|| interface("Own", &format!("{file_name}#{class}")))
}

/// The type a template has for a selector. A name that is not declared would be slower: the checker compares it to every
/// global name, to suggest a similar one.
pub fn lookup(kind: &str, name: &str) -> String {
    format!("__VLS_Types.__VLS_Lookup<\"{}\">", interface(kind, name))
}

/// The global interface for a template file, to which the script of its component adds the class. It is not a member of
/// `__VLS_Angular`: a project has a thousand of them, and the checker would go through all after every edit.
pub fn template_interface(template: &str) -> String {
    interface("Template", template)
}

/// The template files that a class at the top of a script names in its decorator.
pub fn templates_of(file: P<SourceFile>, class: P<SyntaxNode>) -> Vec<String> {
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

/// The global interface for a selector: `kind` is `Component`, `Directive`, `Element` or `Pipe`. That of a file is a
/// `Template`, and that of an `exportAs` an `Export` or `Hosted`, see `exports_of`.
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

/// The names of members in a template and in the class.
#[derive(Default)]
pub struct Members {
    pub inputs: Vec<(String, &'static str)>,
    pub outputs: Vec<(String, &'static str)>,
    /// The names in templates of the inputs that every element needs.
    pub required: Vec<String>,
    /// Whether the class can have inputs whose names are not written in it.
    pub is_open: bool,
    /// Whether it can have outputs with other names than those here.
    pub has_open_outputs: bool,
    /// Those of the class whose type is not the one that Angular checks.
    unclear: Vec<&'static str>,
    /// What inputs take that is not the type of the property, as members of a type.
    accepted: String,
    /// Those that only the decorator names. Angular does not check their values.
    listed: Vec<&'static str>,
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
    is_component: bool,
    /// The names in `exportAs`.
    exported: Vec<&'static str>,
    hosts: Vec<Host>,
    /// The class it extends, see `parent`.
    parent: Option<Parent>,
}

struct Parent {
    text: String,
    /// The global interfaces where it is, if another file declares it. The file of a class that extends it declares them,
    /// too, so that they always exist: with a list of all classes for that, each edit took longer.
    interfaces: Vec<String>,
}

pub fn declarations(file: P<SourceFile>, options: Options) -> Option<Output> {
    if CORE.iter().any(|path| file.file_name().ends_with(path)) {
        let base = tspath::get_base_file_name(file.file_name());
        let module = quoted(&format!("./{}.js", base.strip_suffix(".d.ts")?));
        let mut code = Code::default();
        code.push(&format!(
            "declare global {{ interface __VLS_Angular {{}} }}\ndeclare module {module} {{\nexport namespace __VLS_Types {{\n{HELPERS}{CLASS_HELPERS}}}\n}}\nexport {{}};\n"
        ));
        return Some(Output { code, extension: ".ts", is_checked: false, scripts: Vec::new() });
    }
    let source = file.text();
    memchr::memmem::find(source.as_bytes(), b"@angular/core")?;
    let base = &*tspath::get_base_file_name(file.file_name());
    let mut code = Code::default();
    if file.is_declaration_file() {
        compiled(file, base, &mut code)?;
    } else {
        decorated(file, base.strip_suffix(".ts")?, options, &mut code);
    }
    if code.is_empty() {
        return None;
    }
    code.push("}\n");
    if code.text.contains("; make: ") {
        if options.has(Options::SHARED) {
            code.push(IMPORT);
        } else {
            code.push(&namespace(&[CLASS_HELPERS]));
        }
    }
    code.push("export {};\n");
    Some(Output { code, extension: ".ts", is_checked: false, scripts: Vec::new() })
}

/// The members that say what a class is: its type, and for a generic one `make`, see `HELPERS`. Without an instance the
/// type parameters are `any`, like those that no input tells in Angular.
fn types_of(
    file: P<SourceFile>,
    module: &str,
    class: P<SyntaxNode>,
    exports: &FxHashMap<&'static str, &'static str>,
    class_type: &str,
) -> String {
    let parameters = class.type_parameters();
    if parameters.is_empty() {
        // Its constructor can be `protected`, which would not match in `__VLS_InstanceOf`.
        return format!("type: abstract new () => {class_type}; statics: typeof {class_type}; ");
    }
    let names: Vec<&'static str> =
        parameters.iter().map(|node| node.name().map_or("", |name| name.text())).collect();
    let computed: Vec<_> = class
        .members()
        .iter()
        .filter(|member| {
            matches!(
                member.kind(),
                SyntaxKind::PropertyDeclaration | SyntaxKind::GetAccessor | SyntaxKind::SetAccessor
            ) && is_computed(**member, &names)
        })
        .filter_map(|member| member.name().and_then(name_text))
        .collect();
    // An inherited member can be, too.
    let computed =
        if computed.is_empty() && ast::get_class_extends_heritage_element(class).is_none() {
            String::new()
        } else {
            format!("computed: {}; ", union(&computed))
        };
    let any = format!(
        "type: abstract new () => {class_type}<{}>; statics: typeof {class_type}; {computed}",
        vec!["any"; names.len()].join(", ")
    );
    let declared: Option<Vec<String>> = parameters
        .iter()
        .zip(&names)
        .map(|(node, name)| {
            let declaration = node.as_type_parameter_declaration();
            let outside = |node| outside(file, module, exports, &names, node);
            let constraint = match declaration.constraint {
                Some(node) => format!(" extends {}", outside(node)?),
                None => String::new(),
            };
            let default = declaration.default_type.and_then(outside);
            let is_const =
                node.modifier_nodes().iter().any(|node| node.kind() == SyntaxKind::ConstKeyword);
            Some(format!(
                "{}{name}{constraint} = {}",
                if is_const { "const " } else { "" },
                default.as_deref().unwrap_or("any")
            ))
        })
        .collect();
    // Without a constraint the checker would infer something else.
    let Some(declared) = declared else {
        return any;
    };
    let own = class_interface(class);
    let key = key(file, class.name().map_or("", |name| name.text()));
    let instance = format!("{class_type}<{}>", names.join(", "));
    format!(
        "{any}make: <{}>(inputs: __VLS_Types.__VLS_Inputs<{own}[{key}], {instance}>) => {instance}; ",
        declared.join(", ")
    )
}

/// Whether a type is computed from a type parameter: with `any` for that, `keyof T` is not `any`.
fn is_computed(node: P<SyntaxNode>, parameters: &[&'static str]) -> bool {
    let is_operation = match node.kind() {
        SyntaxKind::ConditionalType => true,
        SyntaxKind::TypeOperator => {
            node.as_type_operator_node().operator == SyntaxKind::KeyOfKeyword
        }
        _ => false,
    };
    let mut names = Vec::new();
    if is_operation {
        type_names(node, &mut names, &mut Vec::new());
    }
    names.iter().any(|name| parameters.contains(&name.text()))
        || node.for_each_child(&mut |child| is_computed(child, parameters))
}

/// How another module can name a class and the types of its module.
pub struct Known<'a> {
    class_type: &'a str,
    module: &'a str,
    exports: &'a FxHashMap<&'static str, &'static str>,
    /// Whether Angular reports values for inputs that are `readonly`, whatever they are.
    has_access: bool,
}

impl Known<'_> {
    /// The text of a type in the class for other modules. None if it is about a type parameter of the class, too.
    fn outside(
        &self,
        file: P<SourceFile>,
        class: P<SyntaxNode>,
        node: P<SyntaxNode>,
    ) -> Option<String> {
        let mut names = Vec::new();
        type_names(node, &mut names, &mut Vec::new());
        let parameters = class.type_parameters();
        let is_parameter = |name: &P<SyntaxNode>| {
            let mut own = parameters.iter().filter_map(|node| node.name());
            own.any(|own| own.text() == name.text())
        };
        if names.iter().any(is_parameter) {
            return None;
        }
        outside(file, self.module, self.exports, &[], node)
    }
}

/// The text of a type for other modules, where the names in it need an import. None if one is not exported.
fn outside(
    file: P<SourceFile>,
    module: &str,
    exports: &FxHashMap<&'static str, &'static str>,
    parameters: &[&'static str],
    node: P<SyntaxNode>,
) -> Option<String> {
    let mut names = Vec::new();
    let mut own = parameters.to_vec();
    if !type_names(node, &mut names, &mut own) {
        return None;
    }
    let start = get_token_pos_of_node(node, file, false) as usize;
    let mut text = text_of(file, node).to_string();
    for name in names.into_iter().rev().filter(|name| !own.contains(&name.text())) {
        let local = name.text();
        let mut statements = file.statements().nodes().iter();
        let declaration = statements.find(|statement| {
            statement.kind() != SyntaxKind::ImportDeclaration
                && statement.name().is_some_and(|name| name.text() == local)
        });
        let imported = match declaration {
            Some(&declaration) => {
                format!("import({module}).{}", exported(declaration, name, exports)?)
            }
            None => match imported(file, local) {
                Some((module, Some(name))) => format!("import({module}).{name}"),
                Some((module, None)) => format!("import({module})"),
                // One that is known everywhere.
                None => continue,
            },
        };
        let end = name.end().source_offset().unwrap_or_default() as usize;
        let from = get_token_pos_of_node(name, file, false) as usize;
        text.replace_range(from - start..end - start, &imported);
    }
    Some(text)
}

/// Finds the names that a type refers to, in the order of the text, and those that it declares. False if it refers to
/// values.
fn type_names(
    node: P<SyntaxNode>,
    names: &mut Vec<P<SyntaxNode>>,
    own: &mut Vec<&'static str>,
) -> bool {
    match node.kind() {
        SyntaxKind::TypeQuery | SyntaxKind::ImportType | SyntaxKind::ThisType => return false,
        SyntaxKind::TypeParameter => own.extend(node.name().map(|name| name.text())),
        SyntaxKind::TypeReference => {
            let mut name = node.as_type_reference_node().type_name();
            while name.kind() == SyntaxKind::QualifiedName {
                name = name.as_qualified_name().left();
            }
            names.push(name);
        }
        _ => {}
    }
    !node.for_each_child(&mut |child| !type_names(child, names, own))
}

/// The module that a name is imported from, and its name there. None for a whole module.
fn imported(file: P<SourceFile>, local: &str) -> Option<(String, Option<&'static str>)> {
    file.statements().nodes().iter().find_map(|statement| {
        if statement.kind() != SyntaxKind::ImportDeclaration {
            return None;
        }
        let clause = statement.import_clause()?.as_import_clause();
        let is_local = |name: Option<P<SyntaxNode>>| name.is_some_and(|name| name.text() == local);
        let named = clause.named_bindings.and_then(|bindings| match bindings.kind() {
            SyntaxKind::NamespaceImport => is_local(bindings.name()).then_some(None),
            SyntaxKind::NamedImports => {
                let specifier = bindings.elements().iter().find(|node| is_local(node.name()))?;
                Some(Some(specifier.property_name().or(specifier.name())?.text()))
            }
            _ => None,
        });
        let name = named.or_else(|| is_local(clause.name).then_some(Some("default")))?;
        // It can still be being written.
        let module =
            statement.module_specifier().filter(|&name| ast::is_string_literal_like(name))?;
        name.is_none_or(is_identifier).then(|| (quoted(module.text()), name))
    })
}

/// The classes of the project's own modules, from their decorators.
fn decorated(file: P<SourceFile>, module: &str, options: Options, code: &mut Code) {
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
            let parameters = class.type_parameters().len();
            let class = if parameters == 0 || options.has(Options::GENERICS) {
                format!("typeof import({module}).{name}")
            } else {
                let parameters = vec!["any"; parameters].join(", ");
                format!("abstract new () => import({module}).{name}<{parameters}>")
            };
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
    let decorators = |class: P<SyntaxNode>| {
        class.modifier_nodes().iter().filter_map(|&node| decorator(node)).collect::<Vec<_>>()
    };
    let is_directive = |class| {
        decorators(class).iter().any(|(name, _)| matches!(*name, "Component" | "Directive"))
    };
    for class in classes(file) {
        let Some(name) = class.name() else {
            continue;
        };
        // Only templates in the file of a test look up what that declares, so others do not see what is not exported.
        let is_test = own_interface(file.file_name(), name.text()).is_some();
        let class_type = exported(class, name, &exports)
            .map(|exported| format!("import({module}).{exported}"))
            .or_else(|| is_test.then(|| own_name(name.text())));
        let known = class_type.as_deref().map(|class_type| Known {
            class_type,
            module: &module,
            exports: &exports,
            has_access: options.has(Options::ACCESS),
        });
        for (decorator, call) in decorators(class) {
            let options = call.arguments().first().copied();
            let text = |name| string_option(options?, name);
            let types = class_type
                .as_deref()
                .map(|class_type| types_of(file, &module, class, &exports, class_type));
            let class = match decorator {
                "Component" | "Directive" => {
                    let mut members = members(file, class, known.as_ref());
                    if let Some(options) = options {
                        list_members(file, class, known.as_ref(), options, &mut members);
                    }
                    let is_component = decorator == "Component";
                    let exported = text("exportAs").map_or_else(Vec::new, export_names);
                    let interfaces = match text("selector") {
                        Some(selector) => match own_interface(file.file_name(), name.text()) {
                            Some(own) => vec![(own, Vec::new())],
                            None => interfaces_of(&parse(selector), is_component),
                        },
                        // It can be on any element.
                        None if options.is_some_and(|own| property(own, "selector").is_some()) => {
                            exports_of("Plain", &["all"], &[])
                        }
                        None => exports_of("Hosted", &exported, &[]),
                    };
                    Class {
                        name,
                        interfaces,
                        types,
                        members: Some(members),
                        is_component,
                        exported,
                        hosts: options.map_or_else(Vec::new, |options| {
                            hosts_of(file, options, &is_directive)
                        }),
                        parent: parent(file, class, &is_directive),
                    }
                }
                "Pipe" => Class {
                    name,
                    interfaces: text("name")
                        .map(|pipe| {
                            let own = own_interface(file.file_name(), name.text());
                            (own.unwrap_or_else(|| interface("Pipe", pipe)), Vec::new())
                        })
                        .into_iter()
                        .collect(),
                    types,
                    members: None,
                    is_component: false,
                    exported: Vec::new(),
                    hosts: Vec::new(),
                    parent: None,
                },
                _ => continue,
            };
            push_class(code, file, &class);
        }
    }
}

/// The classes with names and a decorator of Angular. A test can declare one in a function.
pub fn all_classes(file: P<SourceFile>) -> Vec<P<SyntaxNode>> {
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

/// The names that the code for a file has for the classes that it declares and does not export.
pub fn own_names(file: P<SourceFile>) -> Vec<(String, P<SyntaxNode>)> {
    let exports = exports(file);
    let own = classes(file).filter_map(|class| {
        let name = class.name()?;
        exported(class, name, &exports).is_none().then(|| (own_name(name.text()), class))
    });
    own.collect()
}

const DECORATORS: [&str; 4] = ["Component", "Directive", "Pipe", "NgModule"];

fn own_name(class: &str) -> String {
    format!("__VLS_Own_{class}")
}

pub fn classes(file: P<SourceFile>) -> impl Iterator<Item = P<SyntaxNode>> {
    file.statements().nodes().iter().copied().filter(|s| s.kind() == SyntaxKind::ClassDeclaration)
}

/// Names in the module and outside of it: `export { MatTable as M }`.
pub fn exports(file: P<SourceFile>) -> FxHashMap<&'static str, &'static str> {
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
pub fn exported(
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
    let is_name = local.kind() == SyntaxKind::Identifier;
    is_name.then(|| entry_of(file, local, member, is_directive)).flatten()
}

/// The same for a name in the file, or the `member` of a module that is imported whole.
fn entry_of(
    file: P<SourceFile>,
    local: P<SyntaxNode>,
    member: Option<P<SyntaxNode>>,
    is_directive: &dyn Fn(P<SyntaxNode>) -> bool,
) -> Option<Parent> {
    let local = local.text();
    if let Some(own) =
        classes(file).find(|class| class.name().is_some_and(|name| name.text() == local))
    {
        return (member.is_none() && is_directive(own)).then(|| Parent {
            interfaces: Vec::new(),
            text: format!("{}[{}]", class_interface(own), key(file, local)),
        });
    }
    let (module, imported) = match (imported(file, local)?, member) {
        ((module, None), Some(member)) => (module, member.text()),
        ((module, Some(imported)), None) => (module, imported),
        _ => return None,
    };
    // A bundler can have made the imported name shorter than the class's. That of a default export is not known.
    let mut interfaces = vec![interface("Class", imported)];
    if imported != "default" && imported != local {
        interfaces.push(interface("Class", local));
    }
    Some(Parent {
        text: format!(
            "{{ named: {}; statics: typeof import({module}).{imported} }}",
            interfaces.join(" | ")
        ),
        interfaces,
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
    for class in classes(file) {
        let (Some(name), Some((kind, arguments))) = (class.name(), compiled_arguments(class))
        else {
            continue;
        };
        let [_, selector, export_as, inputs, outputs, ..] = arguments else {
            continue;
        };
        let names = compiled_exports(*export_as);
        let selectors = parse(string_type(*selector).unwrap_or_default());
        // Plain elements match these, too, and the directive may not be in scope.
        let (plain, selectors): (Vec<_>, Vec<_>) = selectors
            .into_iter()
            .partition(|selector| selector.tokens.iter().all(|token| is_html(token)));
        let mut interfaces = interfaces_of(&selectors, kind == "ɵcmp");
        if !plain.is_empty() {
            interfaces.extend(exports_of("Export", &names, &plain));
            // An event of a plain element can be an output of these.
            if !compiled_members(*outputs).is_empty() {
                interfaces.extend(exports_of("Plain", &["all"], &plain));
            }
        } else if selectors.is_empty() {
            interfaces.extend(exports_of("Hosted", &names, &[]));
        }
        let (inputs, outputs) = (compiled_members(*inputs), compiled_members(*outputs));
        let signals = inputs.iter().map(|input| (input.member, input.is_signal));
        let all = signals.chain(outputs.iter().map(|output| (output.member, true)));
        let mut unclear = unclear(file, class, all);
        let named = |members: Vec<Compiled>| -> Vec<_> {
            members.into_iter().map(|own| (own.public, own.member)).collect()
        };
        let inputs = named(inputs);
        let listed = list_inputs(class, inputs.iter().map(|(_, member)| *member));
        let class_type =
            exported(class, name, &exports).map(|exported| format!("import({module}).{exported}"));
        let known = class_type.as_deref().map(|class_type| Known {
            class_type,
            module: &module,
            exports: &exports,
            has_access: false,
        });
        let mut accepted = accept_any(&listed);
        for node in class.members().iter().filter(|node| node.kind() == SyntaxKind::SetAccessor) {
            let member = node.name().and_then(name_text).filter(|member| unclear.contains(member));
            let value = node.parameters().first().and_then(|value| value.type_node());
            if let (Some(member), Some(value), Some(known)) = (member, value, &known)
                && let Some(value) = known.outside(file, class, value)
            {
                let _ = write!(accepted, "{}: {value}; ", quoted(member));
            }
        }
        // One that is `protected` is no member for `extends`, but Angular takes its type.
        let is_hidden =
            |kind| matches!(kind, SyntaxKind::ProtectedKeyword | SyntaxKind::PrivateKeyword);
        for node in class.members() {
            let name = node.name().and_then(name_text).unwrap_or_default();
            if let Some(member) = name.strip_prefix("ngAcceptInputType_")
                && let Some(class_type) = &class_type
                && node.modifier_nodes().iter().any(|own| is_hidden(own.kind()))
            {
                let _ = write!(
                    accepted,
                    "{}: (typeof {class_type})[{}]; ",
                    quoted(member),
                    quoted(name)
                );
            }
        }
        unclear.extend(&listed);
        let members = Members {
            unclear,
            accepted,
            inputs,
            outputs: named(outputs),
            listed,
            ..Default::default()
        };
        let types = class_type
            .as_deref()
            .map(|class_type| types_of(file, &module, class, &exports, class_type));
        let is_directive = |class| {
            compiled_arguments(class).is_some_and(|(kind, _)| matches!(kind, "ɵcmp" | "ɵdir"))
        };
        let class = Class {
            name,
            interfaces,
            types,
            members: Some(members),
            is_component: kind == "ɵcmp",
            exported: names,
            hosts: compiled_hosts(file, arguments, &is_directive),
            parent: parent(file, class, &is_directive),
        };
        push_class(code, file, &class);
    }
    Some(())
}

/// Those of the inputs that the class does not declare, but has from one that it extends.
fn list_inputs(
    class: P<SyntaxNode>,
    inputs: impl Iterator<Item = &'static str>,
) -> Vec<&'static str> {
    let is_declared = |input: &str| {
        let accepted = format!("ngAcceptInputType_{input}");
        let mut names =
            class.members().iter().filter_map(|member| member.name().and_then(name_text));
        names.any(|name| name == input || name == accepted)
    };
    inputs.filter(|input| !is_declared(input)).collect()
}

fn accept_any(members: &[&str]) -> String {
    members.iter().map(|member| format!("{}: any; ", quoted(member))).collect::<Vec<_>>().concat()
}

/// Adds the inputs and outputs that the options of a class's decorator name: `inputs: ["member: name"]`.
pub fn list_members(
    file: P<SourceFile>,
    class: P<SyntaxNode>,
    known: Option<&Known>,
    options: P<SyntaxNode>,
    members: &mut Members,
) {
    let listed = |name| {
        let list = value(options, name);
        let list = list.filter(|list| list.kind() == SyntaxKind::ArrayLiteralExpression);
        list.map_or_else(Vec::new, |list| list.elements().to_vec()).into_iter().map(bare)
    };
    let text = |node: P<SyntaxNode>| ast::is_string_literal_like(node).then(|| node.text());
    let parts = |text: &'static str| match text.split_once(':') {
        Some((member, public)) => (public.trim().to_string(), member.trim()),
        None => (text.trim().to_string(), text.trim()),
    };
    let mut inputs = Vec::new();
    for input in listed("inputs") {
        if let Some(text) = text(input) {
            let (public, member) = parts(text);
            inputs.push((public, member, None));
        } else if let Some(name) = string_option(input, "name")
            && let Some(public) = public_name(Some(input), name)
        {
            members.is_open |= has_spread(input);
            if is_required(input) {
                members.required.push(public.to_string());
            }
            inputs.push((public.to_string(), name, Some(input)));
        }
    }
    let count = property(options, "inputs").map_or(0, |_| {
        let list = value(options, "inputs");
        let list = list.filter(|list| list.kind() == SyntaxKind::ArrayLiteralExpression);
        list.map_or(usize::MAX, |list| list.elements().len())
    });
    members.is_open |= inputs.len() < count;
    let only_listed = list_inputs(class, inputs.iter().map(|input| input.1));
    for &(_, member, options) in inputs.iter().filter(|input| !only_listed.contains(&input.1)) {
        let accepted = taken(file, class, member, known, options);
        // A class that extends this one looks for the type here then.
        if accepted.is_some()
            || options.is_some_and(can_transform)
            || !has_known_type(file, class, member, false)
        {
            members.unclear.push(member);
        }
        if let Some(accepted) = accepted {
            let _ = write!(members.accepted, "{}: {accepted}; ", quoted(member));
        }
    }
    members.unclear.extend(&only_listed);
    members.accepted.push_str(&accept_any(&only_listed));
    members.listed = only_listed;
    members.inputs.extend(inputs.into_iter().map(|(public, member, _)| (public, member)));
    let count = members.outputs.len();
    members.outputs.extend(listed("outputs").filter_map(text).map(parts));
    let is_all = value(options, "outputs").is_none_or(|list| {
        list.kind() == SyntaxKind::ArrayLiteralExpression
            && list.elements().len() == members.outputs.len() - count
    });
    members.has_open_outputs |= !is_all;
}

/// The names of a class's own outputs, and its members. None if some names are written elsewhere.
pub fn outputs(
    file: P<SourceFile>,
    class: P<SyntaxNode>,
    options: Option<P<SyntaxNode>>,
) -> Option<Vec<(String, &'static str)>> {
    let mut members = members(file, class, None);
    if let Some(options) = options {
        list_members(file, class, None, options, &mut members);
    }
    (!members.has_open_outputs).then_some(members.outputs)
}

/// The type of what the global interfaces have about a class.
pub fn entry(file: P<SourceFile>, class: P<SyntaxNode>, name: P<SyntaxNode>) -> String {
    format!("{}[{}]", class_interface(class), key(file, name.text()))
}

/// The type arguments of a class's `ɵcmp` or `ɵdir`.
pub fn compiled_arguments(
    class: P<SyntaxNode>,
) -> Option<(&'static str, &'static [P<SyntaxNode>])> {
    class.members().iter().find_map(|member| {
        let name = member.name().filter(|_| member.kind() == SyntaxKind::PropertyDeclaration)?;
        let kind = name_text(name)?;
        if !matches!(kind, "ɵcmp" | "ɵdir" | "ɵpipe" | "ɵmod") {
            return None;
        }
        let declared = member.type_node().filter(|t| t.kind() == SyntaxKind::TypeReference)?;
        Some((kind, declared.type_arguments()))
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

/// An input or output in the types of a package.
pub struct Compiled {
    pub public: String,
    pub member: &'static str,
    is_signal: bool,
    pub is_required: bool,
}

/// `{ "member": { "alias": "name"; "required": false; } }`, or `{ "member": "name" }` before Angular 16.
pub fn compiled_members(map: P<SyntaxNode>) -> Vec<Compiled> {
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
            let public = string_type(value)?.to_string();
            return Some(Compiled { public, member: name, is_signal: false, is_required: false });
        }
        let option = |name| {
            let mut options = value.members().iter().filter_map(|&option| property(option));
            options.find_map(|(key, value)| (key == name).then_some(value))
        };
        let is_true = |name| {
            option(name).is_some_and(|value| {
                value.kind() == SyntaxKind::LiteralType
                    && value.as_literal_type_node().literal.kind() == SyntaxKind::TrueKeyword
            })
        };
        Some(Compiled {
            public: string_type(option("alias")?)?.to_string(),
            member: name,
            is_signal: is_true("isSignal"),
            is_required: is_true("required"),
        })
    });
    members.collect()
}

pub fn string_type(node: P<SyntaxNode>) -> Option<&'static str> {
    if node.kind() != SyntaxKind::LiteralType {
        return None;
    }
    let literal = node.as_literal_type_node().literal;
    ast::is_string_literal_like(literal).then(|| literal.text())
}

pub fn name_text(name: P<SyntaxNode>) -> Option<&'static str> {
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
    // An input that is not a signal can take one.
    let takes_signal =
        !is_signal && (declared.contains("InputSignal") || declared.contains("ModelSignal"));
    !takes_signal
}

pub fn text_of(file: P<SourceFile>, node: P<SyntaxNode>) -> &'static str {
    let end = node.end().source_offset().unwrap_or_default() as usize;
    &file.text()[get_token_pos_of_node(node, file, false) as usize..end]
}

/// What an input of the project takes, if that is not the type of its property.
fn accepted_type(
    file: P<SourceFile>,
    class: P<SyntaxNode>,
    member: &str,
    known: &Known,
) -> Option<String> {
    let class_type = known.class_type;
    let accepted = format!("ngAcceptInputType_{member}");
    let mut getter = None;
    let mut setter = None;
    let mut is_hidden = false;
    for &node in class.members() {
        let Some(name) = node.name().and_then(name_text) else {
            continue;
        };
        if name == accepted {
            return Some(format!("(typeof {class_type})[{}]", quoted(name)));
        }
        is_hidden |= name == member
            && node.modifier_nodes().iter().any(|own| {
                matches!(own.kind(), SyntaxKind::ProtectedKeyword | SyntaxKind::PrivateKeyword)
            });
        if name == member && node.kind() == SyntaxKind::SetAccessor {
            setter = node.parameters().first().and_then(|value| value.type_node());
        } else if name == member && node.kind() == SyntaxKind::GetAccessor {
            getter = node.type_node();
        }
    }
    if !known.has_access
        && let Some(widened) = class
            .members()
            .iter()
            .filter(|node| node.name().and_then(name_text) == Some(member))
            .find_map(|&node| widened(node))
    {
        // It has the type of its value, which can be an enum's.
        let own = format!("{class_type}[{}]", quoted(member));
        return Some(match widened {
            "" if class.type_parameters().is_empty() => {
                format!(
                    "({own} extends infer V ? V extends number ? number : V extends string ? string : V : never)"
                )
            }
            "" => "any".to_string(),
            _ => widened.to_string(),
        });
    }
    // Without a type of its own, a getter has that of the setter.
    let (getter, setter) = (getter?, setter?);
    let count = class.type_parameters().len();
    // The instance tells what a type parameter is.
    if count > 0 && text_of(file, getter) == text_of(file, setter) {
        return None;
    }
    // Angular does not assign to one that a template cannot use, but takes its type.
    if is_hidden && !known.has_access && count == 0 {
        return Some(format!("{class_type}[{}]", quoted(member)));
    }
    if let Some(setter) = known.outside(file, class, setter) {
        return Some(setter);
    }
    let parts = |node: P<SyntaxNode>| match node.kind() {
        SyntaxKind::UnionType => node.as_union_type_node().types().nodes().to_vec(),
        _ => vec![node],
    };
    let same: Vec<_> = parts(getter).into_iter().map(|part| text_of(file, part)).collect();
    let any =
        if count == 0 { String::new() } else { format!("<{}>", vec!["any"; count].join(", ")) };
    let mut accepted = format!("{class_type}{any}[{}]", quoted(member));
    for part in parts(setter) {
        let text = text_of(file, part);
        if same.contains(&text) {
            continue;
        }
        let writable = text.strip_prefix("readonly ").map(str::trim_start);
        if writable.is_some_and(|text| same.contains(&text)) {
            let _ = write!(accepted, " | Readonly<{class_type}{any}[{}]>", quoted(member));
            continue;
        }
        if is_closed(part) {
            let _ = write!(accepted, " | ({text})");
        } else if count > 0 {
            // It can be about a type parameter.
            return Some("any".to_string());
        } else if !is_object(part) {
            // A name is only known in its module, and can stand for strings.
            accepted.push_str(" | string");
        }
    }
    Some(accepted)
}

/// What Angular lets one give an input that is `readonly` and has the type of its first value: `boolean` for `false`.
/// Empty if the value does not say it.
fn widened(property: P<SyntaxNode>) -> Option<&'static str> {
    if property.kind() != SyntaxKind::PropertyDeclaration
        || property.type_node().is_some()
        || !property.modifier_nodes().iter().any(|m| m.kind() == SyntaxKind::ReadonlyKeyword)
    {
        return None;
    }
    let value = property.initializer()?;
    match value.kind() {
        SyntaxKind::TrueKeyword | SyntaxKind::FalseKeyword => Some("boolean"),
        SyntaxKind::NumericLiteral => Some("number"),
        SyntaxKind::StringLiteral | SyntaxKind::NoSubstitutionTemplateLiteral => Some("string"),
        SyntaxKind::PrefixUnaryExpression | SyntaxKind::PropertyAccessExpression => Some(""),
        _ => None,
    }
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
            let name = node.as_type_reference_node().type_name();
            name.kind() == SyntaxKind::Identifier && is_array_name(name.text())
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
        None => token.starts_with('.') || is_native(token),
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
        let condition = if has_condition { vec![condition(needed, excluded)] } else { Vec::new() };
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

/// The names in `exportAs: "one, two"`.
pub fn export_names(text: &'static str) -> Vec<&'static str> {
    text.split(',').map(str::trim).collect()
}

/// The same in the types of a package: `["one", "two"]`, or `never`.
pub fn compiled_exports(list: P<SyntaxNode>) -> Vec<&'static str> {
    if list.kind() != SyntaxKind::TupleType {
        return Vec::new();
    }
    list.elements().iter().filter_map(|&name| string_type(name)).collect()
}

/// A host directive as a member of the global interfaces: its name, where it is, see `parent`, and the names that it gives
/// inputs and outputs, with those that it has for them itself.
struct Host {
    text: String,
    interfaces: Vec<String>,
}

impl Host {
    fn new(
        file: P<SourceFile>,
        class: Option<(P<SyntaxNode>, Option<P<SyntaxNode>>)>,
        names: [Vec<(String, String)>; 2],
        is_directive: &dyn Fn(P<SyntaxNode>) -> bool,
    ) -> Host {
        let class = class.filter(|(local, _)| local.kind() == SyntaxKind::Identifier);
        let entry = class.and_then(|(local, member)| entry_of(file, local, member, is_directive));
        let name = class.map(|(local, member)| quoted(member.unwrap_or(local).text()));
        let mut text = format!(
            "{{ name: {}; of: {}; inputs: {{",
            name.as_deref().unwrap_or("never"),
            entry.as_ref().map_or("never", |entry| &entry.text)
        );
        let [inputs, outputs] = names;
        for (public, own) in inputs {
            let _ = write!(text, " {}: {};", quoted(&public), quoted(&own));
        }
        text.push_str(" }; outputs: {");
        for (public, own) in outputs {
            let _ = write!(text, " {}: {};", quoted(&public), quoted(&own));
        }
        text.push_str(" } }");
        Host { text, interfaces: entry.map_or_else(Vec::new, |entry| entry.interfaces) }
    }
}

/// The classes in `hostDirectives`. One without a name stands for what is not written there.
fn hosts_of(
    file: P<SourceFile>,
    options: P<SyntaxNode>,
    is_directive: &dyn Fn(P<SyntaxNode>) -> bool,
) -> Vec<Host> {
    if property(options, "hostDirectives").is_none() {
        return Vec::new();
    }
    let unknown = || Host::new(file, None, Default::default(), is_directive);
    let list = value(options, "hostDirectives");
    let Some(list) = list.filter(|list| list.kind() == SyntaxKind::ArrayLiteralExpression) else {
        return vec![unknown()];
    };
    let hosts = list.elements().iter().map(|&item| {
        let item = bare(item);
        let is_object = item.kind() == SyntaxKind::ObjectLiteralExpression;
        let class = if is_object { option(item, "directive").map(bare)? } else { item };
        let class = match class.kind() {
            SyntaxKind::PropertyAccessExpression => (class.expression()?, class.name()),
            _ => (class, None),
        };
        let names = |name| match property(item, name) {
            Some(_) => strings(option(item, name)?),
            None => Some(Vec::new()),
        };
        Some(Host::new(file, Some(class), [names("inputs")?, names("outputs")?], is_directive))
    });
    hosts.map(|host| host.unwrap_or_else(unknown)).collect()
}

/// The same in the types of a package: `[{ directive: typeof i1.Tip; inputs: {}; outputs: {}; }]`.
fn compiled_hosts(
    file: P<SourceFile>,
    arguments: &[P<SyntaxNode>],
    is_directive: &dyn Fn(P<SyntaxNode>) -> bool,
) -> Vec<Host> {
    let list = arguments.get(8).filter(|list| list.kind() == SyntaxKind::TupleType);
    let items = list.into_iter().flat_map(|list| list.elements());
    let hosts = items.filter(|item| item.kind() == SyntaxKind::TypeLiteral).map(|item| {
        let find = |name| {
            let mut members = item.members().iter();
            members.find(|own| own.name().and_then(name_text) == Some(name))?.type_node()
        };
        let class = find("directive").filter(|class| class.kind() == SyntaxKind::TypeQuery);
        let class = class.map(|class| class.as_type_query_node().expr_name());
        let class = class.map(|class| match class.kind() {
            SyntaxKind::QualifiedName => {
                let name = class.as_qualified_name();
                (name.left(), Some(name.right()))
            }
            _ => (class, None),
        });
        let names = |name| {
            let members = find(name).map_or_else(Vec::new, compiled_members).into_iter();
            members.map(|own| (own.public, own.member.to_string())).collect()
        };
        Host::new(file, class, [names("inputs"), names("outputs")], is_directive)
    });
    hosts.collect()
}

/// The global interfaces where `#name="exported"` finds a class that no attribute or tag leads to: one whose selector is
/// for plain elements, `form` (`Export`), or that is only a host directive and has none (`Hosted`).
fn exports_of(kind: &str, exported: &[&str], selectors: &[Selector]) -> Vec<(String, Vec<String>)> {
    let conditions = selectors.iter().map(|own| condition(own.tokens.iter(), &own.excluded));
    let conditions: Vec<String> = conditions.collect();
    exported.iter().map(|name| (interface(kind, name), conditions.clone())).collect()
}

/// What a selector asks for: `[needed, [excluded] | [excluded]]`
fn condition<'a>(needed: impl Iterator<Item = &'a String>, excluded: &[Vec<String>]) -> String {
    let excluded: Vec<String> =
        excluded.iter().map(|tokens| format!("[{}]", union(tokens))).collect();
    let excluded = if excluded.is_empty() { "never".to_string() } else { excluded.join(" | ") };
    format!("[{}, {excluded}]", union(needed))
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

/// Adds a class to the global interfaces of its selectors, and to one for its name, where those that extend it find it.
fn push_class(code: &mut Code, file: P<SourceFile>, class: &Class) {
    let name = class.name.text();
    let key = key(file, name);
    code.push(if code.is_empty() { "declare global {\n" } else { "" });
    let mut types = format!("{{ {}}}", class.types.as_deref().unwrap_or_default());
    if let Some(members) = &class.members {
        let own = class.name.parent().map_or_else(String::new, class_interface);
        let parents = class.parent.iter().flat_map(|parent| &parent.interfaces);
        for interface in parents.chain(class.hosts.iter().flat_map(|host| &host.interfaces)) {
            let _ = writeln!(code.text, "interface {interface} {{}}");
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
        code.push(if class.is_component { "; component: true" } else { "" });
        code.push(if members.has_open_outputs { "; open: true" } else { "" });
        if !class.exported.is_empty() {
            let _ = write!(code.text, "; exported: {}", union(&class.exported));
        }
        if !class.hosts.is_empty() {
            let hosts: Vec<&str> = class.hosts.iter().map(|host| &*host.text).collect();
            let _ = write!(code.text, "; hosts: {}", hosts.join(" | "));
        }
        if !members.accepted.is_empty() {
            let _ = write!(code.text, "; accepted: {{ {}}}", members.accepted);
        }
        if !members.listed.is_empty() {
            let _ = write!(code.text, "; listed: {}", union(&members.listed));
        }
        if let Some(parent) = &class.parent {
            let _ = write!(code.text, "; parent: {}", parent.text);
        }
        code.push(" } }\n");
        types = format!("{own}[{key}]");
    }
    if class.types.is_none() {
        return;
    }
    let end = class.name.end().source_offset().unwrap_or_default() as usize;
    let span = Span::new(end - name.len().min(end), end);
    for (interface, conditions) in &class.interfaces {
        let _ = write!(
            code.text,
            "interface __VLS_Angular {{ {interface}: {interface} }}\ninterface {interface} {{\n"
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
    Some((core_name(call.expression()?)?, call))
}

/// The name in `@angular/core` of what is called: `Output` for `ng.Output`, and for `Event` after
/// `import { Output as Event }`. A name that is not imported stays what it is, and Angular ignores one of another package.
fn core_name(callee: P<SyntaxNode>) -> Option<&'static str> {
    let (local, member) = match callee.kind() {
        SyntaxKind::Identifier => (callee, None),
        SyntaxKind::PropertyAccessExpression => (callee.expression()?, callee.name()),
        _ => return None,
    };
    if local.kind() != SyntaxKind::Identifier {
        return None;
    }
    let Some((module, name)) = imported(ast::get_source_file_of_node(callee)?, local.text()) else {
        return member.is_none().then(|| local.text());
    };
    // `outputFromObservable` is in `@angular/core/rxjs-interop`.
    if !module.starts_with("\"@angular/core") {
        return None;
    }
    match (name, member) {
        (Some(name), None) => Some(name),
        (None, Some(member)) => Some(member.text()),
        _ => None,
    }
}

/// Whether the options of an input say that every element needs it. Not if some are written elsewhere: they can have
/// another name for it.
fn is_required(options: P<SyntaxNode>) -> bool {
    option(options, "required").is_some_and(|value| value.kind() == SyntaxKind::TrueKeyword)
        && !has_spread(options)
}

/// Whether an object has properties that are written elsewhere.
fn has_spread(object: P<SyntaxNode>) -> bool {
    object.properties().iter().any(|own| own.kind() == SyntaxKind::SpreadAssignment)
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
pub fn property(options: P<SyntaxNode>, name: &str) -> Option<P<SyntaxNode>> {
    if options.kind() != SyntaxKind::ObjectLiteralExpression {
        return None;
    }
    let mut properties = options.properties().iter().copied();
    properties.find(|property| property.name().and_then(name_text) == Some(name))
}

/// The text of an option, which can be a constant of the file.
pub fn string_option(options: P<SyntaxNode>, name: &str) -> Option<&'static str> {
    let value = value(options, name)?;
    ast::is_string_literal_like(value).then(|| value.text())
}

/// The value of an option, or of the constant of the file that it is.
pub fn value(options: P<SyntaxNode>, name: &str) -> Option<P<SyntaxNode>> {
    let own = property(options, name)?;
    Some(constant(match own.kind() {
        SyntaxKind::ShorthandPropertyAssignment => own.name()?,
        _ => own.initializer()?,
    }))
}

/// The value of a constant of the file, or else the expression itself.
pub fn constant(node: P<SyntaxNode>) -> P<SyntaxNode> {
    let value = bare(node);
    if value.kind() != SyntaxKind::Identifier {
        return value;
    }
    let own = ast::get_source_file_of_node(value).and_then(|file| variable(file, value.text()));
    own.and_then(|own| own.initializer()).map_or(value, bare)
}

/// The declaration of a variable of the file. One that takes an object apart has no name.
fn variable(file: P<SourceFile>, name: &str) -> Option<P<SyntaxNode>> {
    variables(file).find(|own| own.name().and_then(name_text) == Some(name))
}

/// Without parentheses and `as const`.
pub fn bare(node: P<SyntaxNode>) -> P<SyntaxNode> {
    ast::skip_outer_expressions(node, ast::OuterExpressionKinds::All)
}

/// The name for templates, unless the options give one that is not written there.
fn public_name(options: Option<P<SyntaxNode>>, name: &'static str) -> Option<&'static str> {
    match options.filter(|&options| property(options, "alias").is_some()) {
        Some(options) => string_option(options, "alias"),
        None => Some(name),
    }
}

/// Whether the options of an input are all there.
fn is_written(options: P<SyntaxNode>) -> bool {
    ast::is_string_literal_like(options)
        || options.kind() == SyntaxKind::ObjectLiteralExpression && !has_spread(options)
}

/// What a function for `transform` takes, which can be one that the file declares or imports.
fn parameter(
    file: P<SourceFile>,
    class: P<SyntaxNode>,
    known: &Known,
    function: P<SyntaxNode>,
) -> Option<String> {
    // `this` is no parameter.
    let is_value = |own: &&P<SyntaxNode>| own.name().and_then(name_text) != Some("this");
    let first = |function: P<SyntaxNode>| match function.parameters().iter().find(is_value) {
        Some(value) => known.outside(file, class, value.type_node()?),
        None => Some("unknown".to_string()),
    };
    let is_function = |node: &P<SyntaxNode>| {
        matches!(node.kind(), SyntaxKind::ArrowFunction | SyntaxKind::FunctionExpression)
    };
    if is_function(&function) {
        return first(function);
    }
    if function.kind() != SyntaxKind::Identifier {
        return None;
    }
    let is_named =
        |node: &P<SyntaxNode>| node.name().is_some_and(|name| name.text() == function.text());
    let mut functions = file.statements().nodes().iter().copied();
    if let Some(own) =
        functions.find(|own| own.kind() == SyntaxKind::FunctionDeclaration && is_named(own))
    {
        return first(own);
    }
    if let Some(own) = variable(file, function.text()) {
        return own.initializer().map(bare).filter(is_function).and_then(first);
    }
    let function = match imported(file, function.text()) {
        Some((module, name)) => format!("import({module}).{}", name?),
        None => format!("globalThis.{}", function.text()),
    };
    Some(format!("(typeof {function} extends (value: infer V, ...rest: any) => any ? V : any)"))
}

/// What an input with these options takes, if that is not the type of its property.
fn taken(
    file: P<SourceFile>,
    class: P<SyntaxNode>,
    member: &str,
    known: Option<&Known>,
    options: Option<P<SyntaxNode>>,
) -> Option<String> {
    match options.and_then(|options| property(options, "transform")) {
        // A transform takes other types than the member has.
        Some(transform) => {
            let function = match transform.kind() {
                SyntaxKind::ShorthandPropertyAssignment => transform.name(),
                _ => transform.initializer().map(bare),
            };
            let taken = function.and_then(|function| parameter(file, class, known?, function));
            Some(taken.unwrap_or_else(|| "any".to_string()))
        }
        None if options.is_none_or(is_written) => accepted_type(file, class, member, known?),
        // Options from elsewhere can have a transform.
        None => Some("any".to_string()),
    }
}

pub fn members(file: P<SourceFile>, class: P<SyntaxNode>, known: Option<&Known>) -> Members {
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
            let argument = call.arguments().first().copied().map(constant);
            let public = match argument.filter(|&argument| ast::is_string_literal_like(argument)) {
                Some(alias) => Some(alias.text()),
                None => public_name(argument, name),
            };
            let Some(public) = public.map(str::to_string) else {
                result.is_open |= decorator == "Input";
                continue;
            };
            match decorator {
                // A transform takes other types than the member has.
                "Input" => {
                    // One that takes a signal itself looks like `input()`.
                    let accepted = taken(file, class, name, known, argument);
                    if accepted.is_some()
                        || argument.is_some_and(can_transform)
                        || !has_known_type(file, class, name, false)
                    {
                        result.unclear.push(name);
                    }
                    result.is_open |= !argument.is_none_or(is_written);
                    if let Some(accepted) = accepted {
                        let key = quoted(name);
                        let _ = write!(result.accepted, "{key}: {accepted}; ");
                    }
                    if argument.is_some_and(is_required) {
                        result.required.push(public.clone());
                    }
                    result.inputs.push((public, name));
                }
                "Output" => {
                    result.has_open_outputs |=
                        argument.is_some_and(|argument| !ast::is_string_literal_like(argument));
                    result.outputs.push((public, name));
                }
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
        let mut is_required = false;
        if callee.kind() == SyntaxKind::PropertyAccessExpression
            && callee.name().is_some_and(|name| name.text() == "required")
            && let Some(object) = callee.expression()
        {
            callee = object;
            is_required = true;
        }
        let Some(function) = core_name(callee) else {
            continue;
        };
        let is_input = matches!(function, "input" | "model");
        // What comes before the options is the value that it starts with, or is made from.
        let has_value =
            !is_required && matches!(function, "input" | "model" | "outputFromObservable");
        let options = call.arguments().get(usize::from(has_value)).copied();
        let Some(public) = public_name(options, name) else {
            result.is_open |= is_input;
            result.has_open_outputs |= function != "input";
            continue;
        };
        if is_required && is_input {
            result.required.push(public.to_string());
        }
        match function {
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
