//! The bindings in `host`, `@HostBinding()` and `@HostListener()`.

use tsrs_lsproto::{self as lsproto, Method};

use crate::harness::Project;
use crate::vue_test::errors;

const IMPORT: &str = "import { Component, Directive, HostBinding, HostListener, Output, EventEmitter } from '@angular/core'\n";
const STRICT: &str = r#"{"strictTemplates":true}"#;

fn project(source: &str, version: &str, options: &str) -> Project {
    let package = format!(r#"{{"version":"{version}"}}"#);
    let config = format!(
        r#"{{"compilerOptions":{{"strict":true,"experimentalDecorators":true,"target":"es2022","module":"es2022","moduleResolution":"bundler","lib":["es2022","dom"],"types":[]}},"angularCompilerOptions":{options}}}"#
    );
    Project::new(&[
        ("node_modules/@angular/core/package.json", &package),
        ("node_modules/@angular/core/index.d.ts", include_str!("angular_core.d.ts")),
        (
            "node_modules/@angular/animations/index.d.ts",
            "/** @deprecated */\nexport interface AnimationEvent { phaseName: string }",
        ),
        ("tsconfig.json", &config),
        ("menu.ts", source),
    ])
}

/// A directive with an object of its `host` and members.
fn directive(host: &str, members: &str) -> String {
    format!(
        "{IMPORT}/*|*/@Directive({{ selector: 'a[menu]', host: {{ {host} }} }})\nexport class Menu {{\n{members}\n}}\n"
    )
}

fn problems(host: &str, members: &str, version: &str, options: &str) -> Vec<String> {
    let mut found = errors(project(&directive(host, members), version, options));
    found.sort();
    found
}

#[test]
fn types_of_events() {
    let members = "@Output() chosen = new EventEmitter<number>()
      @Output('renamed') other = new EventEmitter<string>()
      take(value: { of: null }) {}";
    for (event, expected) in [
        ("click", "PointerEvent"),
        ("keydown", "KeyboardEvent"),
        // Angular does not look at the name before the dot.
        ("keydown.enter", "Event"),
        ("document:keydown.escape", "Event"),
        ("window:resize", "UIEvent"),
        ("window:message", "MessageEvent<any>"),
        ("document:keydown", "KeyboardEvent"),
        ("body:click", "PointerEvent"),
        ("unknown", "Event"),
        ("chosen", "number"),
        ("renamed", "string"),
    ] {
        let source = directive(&format!("'({event})': 'take({{ of: $event }})'"), members);
        let project = project(&source, "22.4.0", STRICT);
        let report: lsproto::RelatedFullDocumentDiagnosticReport =
            project.typed(Method::TEXT_DOCUMENT_DIAGNOSTIC, "");
        project.close();
        let errors =
            report.items.iter().filter(|i| i.severity == Some(lsproto::DiagnosticSeverity::ERROR));
        let messages = errors.filter_map(|item| item.message.string.as_deref());
        let messages: Vec<_> = messages.collect();
        assert_eq!(messages.len(), 1, "{event}: {messages:?}");
        assert!(messages[0].contains(&format!("'{expected}'")), "{event}: {messages:?}");
    }
}

#[test]
fn names_of_generated_code_are_not_shown() {
    let members = "@Output() own = new EventEmitter<string>()
      @HostListener('@move.start', ['$event', missing, 'nope']) one(a: number, b: any, c: any) {}
      @HostBinding() private shown = 1
      item!: T; class = 1; take(value: number) {}";
    let host = "'(@move.done)': 'take($event)', '(own)': 'take($event); class = item; delete = 1',
      '[id]': '{ class, shown }', '(animate.enter)': 'take($event)', '[title]': '', '(click)': 'take('";
    let source = directive(host, members).replace("class Menu", "class Menu<T>");
    let source = source.replace("/*|*/", "/*|*//** @deprecated */\n");
    for options in [STRICT, "{}", r#"{"typeCheckHostBindings":false}"#] {
        for version in ["20.3.0", "22.4.0"] {
            let project = project(&source, version, options);
            let report: lsproto::RelatedFullDocumentDiagnosticReport =
                project.typed(Method::TEXT_DOCUMENT_DIAGNOSTIC, "");
            project.close();
            assert!(report.items.len() > 1);
            // Hints, too. The code is that of a problem without a place in the script.
            for item in &report.items {
                let message = item.message.string.as_deref().unwrap_or_default();
                let code = item.code.as_ref().and_then(|code| code.integer);
                assert!(!message.contains("__VLS_") && code != Some(18080), "{options}: {message}");
            }
        }
    }
}

#[test]
fn problems_in_strings_and_at_methods() {
    let members = "count = 1
      take(value: number) {}
      @HostListener('click', ['$event', 'count', 'missing']) three(a: Event, b: string, c: any) {}
      @HostListener('click') one(event: Event) {}
      @HostListener('click', ['$event']) none() {}
      @HostListener('window:resize', ['$event.nope']) fine(value: any) {}
      @HostListener('click') right() {}";
    let host = r#"'[id]': "count.nope", '[class.a]': 'take(\'a\')', '(click)': 'take($event)',
      '(focus)': 'take("a"); take(1)', title: 'missing', 'on-click': 'missing', '[x]': 'cou' + 'nt'"#;
    assert_eq!(
        problems(host, members, "22.4.0", STRICT),
        [
            "2339 missing",
            "2339 nope",
            "2339 nope",
            "2345 \"a\"",
            "2345 $event",
            "2345 \\'a\\'",
            "2345 count",
            "2554 $event",
            "2554 one",
        ]
    );
}

#[test]
fn versions_and_options() {
    let host = "'[id]': 'secret', '(click)': 'take($event); take()'";
    let members = "private secret = 1
      take(value: string) {}
      @HostBinding() private title = ''
      @HostListener('click') private act() {}
      @HostListener('click') many(value: string) {}";
    let private = ["2341 act", "2341 secret", "2341 title"];
    let calls = ["2554 many", "2554 take"];
    for (version, options, expected) in [
        // Members can be `private` since Angular 22.2.
        ("22.4.0", STRICT, [&["2345 $event"][..], &calls].concat()),
        ("21.2.0", STRICT, [&private[..], &["2345 $event"], &calls].concat()),
        // Without `strictTemplates` only `$event` has no type.
        ("21.2.0", "{}", [&private[..], &calls].concat()),
        ("20.3.0", STRICT, vec![]),
        (
            "20.3.0",
            r#"{"strictTemplates":true,"typeCheckHostBindings":true}"#,
            [&private[..], &["2345 $event"], &calls].concat(),
        ),
        ("20.3.0", r#"{"typeCheckHostBindings":true}"#, [&private[..], &calls].concat()),
        ("22.4.0", r#"{"typeCheckHostBindings":false}"#, vec![]),
    ] {
        assert_eq!(problems(host, members, version, options), expected, "{version} {options}");
    }
}

#[test]
fn types_without_strict_templates() {
    let source = |bindings: &str| {
        format!(
            "{IMPORT}/*|*/@Directive({{ host: {{ {bindings} }} }})\nexport class Menu {{\n  user?: {{ id: number }}\n  take(value: {{ id: string }} | string[]) {{}}\n  text(value: string) {{}}\n  same<T>(value: T) {{ return value }}\n}}\n"
        )
    };
    for (binding, error) in [
        // Objects, arrays, and what has a `?.` have the type `any`.
        ("'(a)': 'take({ id: 1 })'", "2322 id"),
        ("'(a)': 'take([1])'", "2322 1"),
        ("'(a)': 'text(user?.id)'", "2345 user?.id"),
        // So does what a function makes of them.
        ("'(a)': 'text(same([1]))'", "2345 same([1])"),
        ("'(click)': 'text(same($event))'", "2345 same($event)"),
        ("'(click)': '$event.initEvent(1)'", "2345 1"),
        // The rest is checked.
        ("'(a)': 'text(1)'", ""),
        ("'(a)': 'take({ id: text(1) })'", ""),
        ("'[title]': 'missing'", ""),
    ] {
        let found = |options| errors(project(&source(binding), "22.4.0", options));
        let loose = found(r#"{"strictTemplates":false}"#);
        if error.is_empty() {
            assert_eq!(loose.len(), 1, "{binding}: {loose:?}");
        } else {
            assert_eq!(found(STRICT), [error], "{binding}");
            assert!(loose.is_empty(), "{binding}: {loose:?}");
        }
    }
}

#[test]
fn type_parameters_of_the_class() {
    let source = |bindings: &str| {
        format!(
            "{IMPORT}/*|*/@Directive({{ host: {{ {bindings} }} }})\nexport class Menu<T extends {{ a: 1 }}> {{\n  item!: T\n  same(value: T) {{ return value }}\n  text(value: string) {{}}\n}}\n"
        )
    };
    let bindings = source("'[title]': 'item.nope + missing', '(b)': 'text(same(item)); text()'");
    let found = |options| {
        let mut found = errors(project(&bindings, "22.4.0", options));
        found.sort();
        found
    };
    assert_eq!(found(STRICT), ["2339 missing", "2339 nope", "2345 same(item)", "2554 text"]);
    // They are `any`, what has another type is not.
    let source = source("'[title]': 'text(item)', '(b)': 'text(1)'");
    let loose = r#"{"strictTemplates":true,"strictContextGenerics":false}"#;
    assert_eq!(errors(project(&source, "22.4.0", loose)), ["2345 1"]);
    assert_eq!(found(r#"{"strictTemplates":false}"#), ["2339 missing", "2554 text"]);
}

#[test]
fn outputs_of_a_class_with_type_parameters() {
    let source = format!(
        "{IMPORT}/*|*/@Directive({{ host: {{ '(item)': 'take($event)', '(items)': 'take($event)', '(count)': 'take($event)' }} }})\nexport class Menu<T extends {{ a: 1 }}> {{\n  @Output() item = new EventEmitter<T>()\n  @Output() items = new EventEmitter<T[]>()\n  @Output() count = new EventEmitter<number>()\n  take(value: string) {{}}\n}}\n"
    );
    // The parameters are `any` with any options.
    assert_eq!(errors(project(&source, "22.4.0", STRICT)), ["2345 $event", "2345 $event"]);
}

#[test]
fn empty_and_unfinished_strings() {
    let members = "@HostListener('click', ['']) empty(value: any) {}
      @HostListener('click', ['1 + ']) half(value: any) {}";
    assert_eq!(problems("'[id]': '', '[title]': ' '", members, "22.4.0", STRICT), ["1109 "]);
}

#[test]
fn unfinished_strings_while_typing() {
    for (host, expected) in [
        ("'[id]': '中\n", "1002 "),
        ("'[id]': '\n", "1002 "),
        ("'[id]': '中文\\\\u0061'", "2339 "),
        ("'[id]': '\\\n', '[title]': 'count.nope\\t'", "2339 nope"),
        ("'[id]': '\\", "1002 "),
    ] {
        let found = problems(host, "count = 1", "22.4.0", STRICT);
        assert!(found.iter().any(|error| error.starts_with(expected)), "{host}: {found:?}");
    }
}

#[test]
fn problems_of_the_script_stay() {
    let source = format!(
        "declare function make(x: number): any\n{IMPORT}/*|*/@Directive({{ selector: 'a' }})\nexport class Menu {{\n  @HostListener('click', [make()]) take(a: any) {{}}\n}}\n"
    );
    for options in [STRICT, r#"{"typeCheckHostBindings":false}"#] {
        assert_eq!(errors(project(&source, "22.4.0", options)), ["2554 make"], "{options}");
    }
    // One of `new` is at the whole argument, which Angular does not take.
    let source = source.replace("make(x: number): any", "const Arg: new (x: number) => any");
    let source = source.replace("declare function", "declare").replace("make()", "new Arg()");
    for options in [STRICT, r#"{"typeCheckHostBindings":false}"#] {
        assert_eq!(errors(project(&source, "22.4.0", options)), ["2554 new Arg()"], "{options}");
    }
    // A space before the name of the decorator is right, too.
    let source = directive("'[id]': 'missing'", "")
        .replace("@Directive({ selector", "@ Directive({ selector");
    assert_eq!(errors(project(&source, "20.3.0", STRICT)), Vec::<String>::new());
    assert_eq!(errors(project(&source, "22.4.0", STRICT)), ["2339 missing"]);
}

#[test]
fn single_strict_options() {
    let members = "user?: { id: number }
      take(value: string) {}
      @HostListener('click', ['{ id: 1 }']) object(value: { id: string }) {}";
    for (host, options, expected) in [
        ("'(a)': 'take(\\t$event)'", r#"{"strictTemplates":false}"#, vec![]),
        ("'(a)': 'take(\\t$event)'", STRICT, vec!["2322 id", "2345 $event"]),
        (
            "'(a)': 'take(user?.id)'",
            r#"{"strictTemplates":true,"strictSafeNavigationTypes":false}"#,
            vec!["2322 id"],
        ),
    ] {
        assert_eq!(problems(host, members, "22.4.0", options), expected, "{host} {options}");
    }
}

#[test]
fn options_for_inherited_outputs() {
    let source = format!(
        "{IMPORT}/*|*/@Directive() export class Base {{ @Output() chosen = new EventEmitter<number>() }}\n@Directive({{ host: {{ '(chosen)': 'take($event)', '(click)': 'take($event)' }} }})\nexport class Menu extends Base {{\n  take(value: string) {{}}\n}}\n"
    );
    let found = |options: &str| errors(project(&source, "22.4.0", options)).len();
    assert_eq!(found(STRICT), 2);
    for (option, shown) in [("strictOutputEventTypes", "click"), ("strictDomEventTypes", "chosen")]
    {
        let options = format!(r#"{{"strictTemplates":true,"{option}":false}}"#);
        assert_eq!(found(&options), 1, "{option}");
        // The one that is left is the other.
        let without = source.replace(&format!("'({shown})': 'take($event)'"), "a: ''");
        assert_eq!(errors(project(&without, "22.4.0", &options)), Vec::<String>::new(), "{option}");
    }
}

#[test]
fn unusual_strings_and_types() {
    let off = r#"{"typeCheckHostBindings":false}"#;
    let no_dom = r#"{"strictTemplates":true,"strictDomEventTypes":false}"#;
    let heir = |host: &str| {
        format!(
            "{IMPORT}/*|*/@Directive() export class Base {{}}\n@Directive({{ host: {{ {host} }} }})\nexport class Menu extends Base {{ take(value: string) {{}} }}\n"
        )
    };
    let mut wrong = Vec::new();
    let quoted = r#"'(click)': "take('it\\'s new')""#;
    for (source, options, expected) in [
        (directive(quoted, r#"take(value: "it's new") {}"#), STRICT, vec![]),
        (directive(r"'[id]': '\tthis.secret'", "private secret = 1"), STRICT, vec![]),
        (directive("'[id]': 'one + \\\r\n two'", "one = 1"), STRICT, vec!["2339 two"]),
        (
            directive("", "@HostListener('click', [ARG]) act(value: never) {}")
                .replace("/*|*/", "const ARG = 'a'\n/*|*/"),
            off,
            vec![],
        ),
        (heir("'(window:message)': 'take($event)'"), no_dom, vec![]),
        (heir("'(document:visibilitychange)': 'take($event)'"), no_dom, vec![]),
    ] {
        let found = errors(project(&source, "22.4.0", options));
        if found != expected {
            wrong.push((source, found));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    let source = format!(
        "{IMPORT}/*|*/@ Component({{ host: {{ '[id]': 'id' }}, template: '中\n}}) export class Menu {{ id = 1 }}\n"
    );
    assert_ne!(errors(project(&source, "22.4.0", STRICT)), Vec::<String>::new());
}

#[test]
fn spaces_in_strings() {
    let members = "take(value: 'A\\tB\\n\\rC') {}";
    for (host, expected) in [
        (r#"'(click)': 'take("A\tB\n\rC")'"#, vec![]),
        ("'(click)': `take('A\\tB\n\\rC')`", vec![]),
        // The value of a template literal has no `\r\n`.
        ("'(click)': `take('A\tB\r\n\\rC')`", vec![]),
        (r#"'(click)': '\ntake(\n"A\tB\n\rC",\n nope)'"#, vec!["2339 nope"]),
        (r#"'(click)': 'take("it\\\'s\n"); nope'"#, vec!["2339 nope", "2345 \"it\\\\\\'s\\n\""]),
    ] {
        let mut found = problems(host, members, "22.4.0", STRICT);
        found.retain(|error| !error.starts_with("2554"));
        assert_eq!(found, expected, "{host}");
    }
}

#[test]
fn syntax_without_the_check() {
    // Angular reads the strings of `host` in any case.
    let members = "@HostListener('click', ['1 + ']) half(value: any) {}";
    let off = r#"{"typeCheckHostBindings":false}"#;
    assert_eq!(problems("'[id]': '1 +', '[title]': ''", members, "22.4.0", off), ["1109 "]);
}

#[test]
fn decorators_with_other_names() {
    let source = "import { Directive as Dir, Output as Emits, HostListener as Listens, HostBinding as Binds, EventEmitter } from '@angular/core'
import * as ng from '@angular/core'
/*|*/@Dir({ host: { '(click)': 'take($event)', '(focus)': 'take($event)' } })
export class First {
  @Emits() click = new EventEmitter<number>()
  @Listens('click', ['$event']) one(value: string) {}
  @Binds() private title = ''
  take(value: number) {}
}
@ng.Directive({ host: { '(click)': 'take($event)', '(blur)': 'take($event)' } })
export class Second {
  @ng.Output() click = new EventEmitter<number>()
  blur = ng.output<number>()
  @ng.HostListener('click', ['$event']) two(value: string) {}
  take(value: number) {}
}
";
    let mut found = errors(project(source, "21.2.0", STRICT));
    found.sort();
    assert_eq!(found, ["2341 title", "2345 $event", "2345 $event", "2345 $event"]);
}

#[test]
fn decorators_of_other_packages() {
    let source = "import { Directive as Dir, signal } from '@angular/core'
import { Directive, HostListener } from './other'
/*|*/@Directive({ host: { '[id]': 'missing' } })
export class First { value = signal(0) }
@Dir({ host: { '[id]': 'nope' } })
export class Second { @HostListener('click') take(event: Event) {} }
";
    let mut found = errors(project(source, "21.2.0", STRICT));
    found.sort();
    assert_eq!(found, ["2307 './other'", "2339 nope"]);
}

#[test]
fn names_of_outputs_that_are_written_elsewhere() {
    for (extra, members) in [
        ("", "@Output(PICK) changed = new EventEmitter<number>()"),
        (", outputs: [NAME]", "changed = new EventEmitter<number>()"),
    ] {
        let source = format!(
            "{IMPORT}const PICK = 'chosen', NAME = 'changed: chosen'\n/*|*/@Directive({{ selector: 'a'{extra}, host: {{ '(chosen)': 'take($event)', '(click)': 'nope' }} }})\nexport class Menu {{\n{members}\ntake(value: number) {{}}\n}}\n"
        );
        assert_eq!(errors(project(&source, "22.4.0", STRICT)), ["2339 nope"], "{members}");
    }
}

#[test]
fn private_members_after_angle_brackets() {
    let options = r#"{"strictTemplates":true,"strictInputAccessModifiers":true}"#;
    let members = "a = 1; b = 2; private secret = 'x'; label = 'y'";
    assert_eq!(problems("'[title]': 'a<b ? secret : label'", members, "22.4.0", options), [""; 0]);
}

#[test]
fn rename_in_objects_and_after_braces_in_strings() {
    let source = |name: &str, value: &str| {
        format!(
            "import {{ Directive }} from '@angular/core'\n@Directive({{ host: {{ '(click)': 'send(\"{{\", {name}, 0)', '(a)': 'send(\\'it\\\\\\'s\\', {{ {value} }})', '[class]': '{{\\n {value} }}' }} }})\nexport class Menu {{\n  {name} = true\n  send(a: string, b: boolean, c: number) {{}}\n}}\n"
        )
    };
    let marked = source("open", "open").replace("open = true", "op/*|*/en = true");
    let project = project(&marked, "22.4.0", STRICT);
    let edit: lsproto::WorkspaceEdit =
        project.typed(Method::TEXT_DOCUMENT_RENAME, r#","newName":"shown""#);
    let expected = source("shown", "open: shown");
    assert_eq!(project.apply(edit), [("menu.ts".to_string(), expected)]);
    project.close();
}

#[test]
fn rename_in_text_that_is_not_saved() {
    // `{ name }` has another place there than on the disk.
    let host = "'[id]': 'open/*|*/', '[class]': '{ opened }'";
    let source = directive(host, "opened = true").replacen("/*|*/", "", 1);
    let expected = directive("'[id]': 'shown', '[class]': '{ opened: shown }'", "shown = true")
        .replace("/*|*/", "");
    let renamed = |text: &str| {
        text.replace(" Directive,", " Directive as Dir,").replace("@Directive", "@Dir")
    };
    for (source, expected) in
        [(renamed(&source), renamed(&expected)), (source.clone(), expected.clone())]
    {
        let mut project = project(&source, "22.4.0", STRICT);
        project.type_text("ed");
        let edit: lsproto::WorkspaceEdit =
            project.typed(Method::TEXT_DOCUMENT_RENAME, r#","newName":"shown""#);
        assert_eq!(project.apply(edit), [("menu.ts".to_string(), expected)]);
        project.close();
    }
}

const MENU: &str = "import { Component, HostListener } from '@angular/core'
@Component({ selector: 'app-menu', template: '', host: {
  '[class]': '{ open }', '[id]': '!open + \\'a\\' + open', '(click)': 'toggle(open)' } })
export class Menu {
  open = true
  toggle(value: boolean) {}
  @HostListener('focus', ['open']) focus(value: boolean) {}
}
";

#[test]
fn definition_completion_and_rename() {
    for usage in ["toggle(op/*|*/en)", "\\' + op/*|*/en", "['op/*|*/en']"] {
        let source = MENU.replace(&usage.replace("/*|*/", ""), usage);
        let project = project(&source, "22.4.0", STRICT);
        let response: lsproto::DefinitionResponse =
            project.typed(Method::TEXT_DOCUMENT_DEFINITION, "");
        assert_eq!(project.show(response.locations), ["menu.ts:5:open"], "{usage}");
        let response: lsproto::CompletionResponse =
            project.typed(Method::TEXT_DOCUMENT_COMPLETION, "");
        let items = response.list.unwrap().items;
        let has = |name: &str| items.iter().any(|item| item.label == name);
        assert!(has("toggle") && has("true") && !has("__VLS_template"), "{usage}");
        project.close();
    }
    let shown = MENU.replace("{ open }", "{ open: shown }").replace("!open", "!shown");
    let shown = shown.replace("+ open", "+ shown").replace("(open)", "(shown)");
    let shown = shown.replace("open = true", "shown = true").replace("['open']", "['shown']");
    // From either side, and the name of a method that listens only once.
    for (marked, name, expected) in [
        ("op/*|*/en = true", "shown", shown.clone()),
        ("toggle(op/*|*/en)", "shown", shown),
        ("foc/*|*/us(value", "reached", MENU.replace("focus(", "reached(")),
    ] {
        let source = MENU.replace(&marked.replace("/*|*/", ""), marked);
        let project = project(&source, "22.4.0", STRICT);
        let edit: lsproto::WorkspaceEdit =
            project.typed(Method::TEXT_DOCUMENT_RENAME, &format!(r#","newName":"{name}""#));
        assert_eq!(project.apply(edit), [("menu.ts".to_string(), expected)], "{marked}");
        project.close();
    }
}

/// All of it is what `ngc` reports.
#[test]
fn properties_that_the_element_does_not_have() {
    let module = |text: &str| {
        format!(
            "import {{ Component, Directive, HostBinding }} from '@angular/core'\n/*|*/{text}\n"
        )
    };
    for (class, expected) in [
        (
            "@Directive({ selector: 'button[a], input[a]', host: { '[disabled]': '1', '[valu]': '1', '[attr.x]': '1', '[class.x]': '1', '[readonly]': '1', '[tabindex]': '1', '[aria-label]': '1', '[style]': '1' } })
export class A { @HostBinding('checked') c = 1; @HostBinding() hidden = true; @HostBinding() nope = 1; @HostBinding('class.y') y = 1 }",
            &["8002 [readonly]", "8002 [valu]", "8002 checked", "8002 nope"][..],
        ),
        (
            "@Component({ selector: 'x-b', template: '', host: { '[id]': '1', '[foo]': '1' } }) export class B {}",
            &["8002 [foo]"],
        ),
        (
            "@Directive({ host: { '[innerHtml]': '1', '[value]': '1' } }) export class C {}",
            &["8002 [value]"],
        ),
        (
            "@Directive({ selector: ':not(a)[z]', host: { '[href]': '1' } }) export class D {}",
            &["8002 [href]"],
        ),
        ("@Directive({ selector: 'p' }) export class S { @HostBinding('nope') static s = 1 }", &[]),
        ("@Directive({ selector: 'p' }) export class U { @HostBinding('中\n) u = 1 }", &[]),
        // It can be on any element.
        ("@Directive({ selector: name(), host: { '[value]': '1' } }) export class E {}", &[]),
        (
            "@Directive({ selector: 'p', standalone: false, host: { '[value]': '1' } }) export class F {}",
            &[],
        ),
    ] {
        let mut found = errors(project(&module(class), "22.4.0", STRICT));
        found.retain(|error| error.starts_with("8002"));
        found.sort();
        assert_eq!(found, expected, "{class}");
    }
    let old = "@Directive({ host: { '[value]': '1' } }) export class A {}";
    assert_eq!(errors(project(&module(old), "20.3.0", STRICT)), [""; 0]);
}

#[test]
fn names_that_angular_takes_with_every_option_on() {
    let source = |template: &str| {
        format!(
            "import {{ Component, Directive, EventEmitter, Input, Output }} from '@angular/core'
const OUT = ['sent']; const NAMES = OUT.concat()
@Directive() export class Sends {{ @Output() sent = new EventEmitter<number>() }}
@Component({{ selector: 'app-host', template: '', hostDirectives: [{{ directive: Sends, outputs: OUT }}] }}) export class Host {{}}
@Component({{ selector: 'app-open', template: '', hostDirectives: [{{ directive: Sends, outputs: NAMES }}] }}) export class Open {{}}
@Directive({{ selector: '[mark], [kind=wide]' }}) export class Mark {{}}
@Directive({{ selector: 'myWidget, [wide]' }}) export class Wide {{}}
@Component({{ selector: 'app-kid', template: '' }}) export class Kid {{ @Input() value = 0 }}
@Component({{ imports: [Host, Open, Mark, Wide, Kid], template: `/*|*/{template}` }}) export class Page {{ n = 1 }}
"
        )
    };
    let options = |more: &str| {
        format!(
            r#"{{"strictTemplates":true,"strictNgTemplateTypes":true,"strictUnknownElements":true,"strictUnclaimedEventNames":true{more}}}"#
        )
    };
    for (template, more, expected) in [
        ("<app-host (sent)='n = 1' /><app-open (sent)='n = 1' />", "", vec![]),
        ("<app-host (noPe)='n = 1' />", "", vec!["8030 noPe"]),
        ("<ng-template mark [kind]='1' />", "", vec![]),
        ("<ng-template mark [kin]='1' />", "", vec!["8002 kin"]),
        ("<b mark (mouseWheel)='n = 1' (beforeCopy)='n = 1'></b>", "", vec![]),
        ("<body (hashchange)='$event.newURL'></body>", "", vec![]),
        ("<mywidget wide></mywidget>", "", vec![]),
        ("<app-kid [(value)]='n' />", "", vec!["8007 value"]),
        ("<app-kid [(value)]='n' />", r#","strictOutputEventTypes":false"#, vec![]),
    ] {
        let found = errors(project(&source(template), "22.4.0", &options(more)));
        assert_eq!(found, expected, "{template}");
    }
}

#[test]
fn declarations_that_angular_reads_further() {
    let source = |template: &str| {
        // Which elements it is on is not known, so others can be on any.
        let more = if template.contains("picker") { ", Picker" } else { "" };
        format!(
            "import {{ Component, Directive, EventEmitter, Input, Output }} from '@angular/core'
export type Text = string
@Directive() export class Sends {{ @Output() change = new EventEmitter<number>() }}
const HOSTS = [{{ directive: Sends, outputs: ['change'] }}]; const outputs = ['valueChange']
@Component({{ selector: 'app-box', template: '', hostDirectives: HOSTS }}) export class Box {{}}
@Component({{ selector: 'app-step', template: '', outputs }})
export class Step {{ @Input() value = 0; valueChange = new EventEmitter<number>() }}
@Directive() export class Base {{ @Input() get off(): boolean {{ return false }} set off(v: boolean) {{}} }}
@Component({{ selector: 'app-heir', template: '' }}) export class Heir extends Base {{ static ngAcceptInputType_off: boolean | '' }}
@Directive({{ selector: '[pick' + 'er]' }}) export class Picker {{ @Output() picked = new EventEmitter<number>() }}
@Component({{ selector: 'app-kid', template: '' }}) export class Kid {{
  @Input() protected get amount(): number {{ return 1 }}
  protected set amount(v: Text) {{}}
  @Output() resize = new EventEmitter<number>()
}}
@Directive({{ selector: 'map-pin[own]' }}) export class Pin {{}}
@Directive({{ selector: '[act]', hostDirectives: [Pin] }}) export class Act {{}}
@Directive({{ selector: 'marquee[pace]', host: {{ '[scrollAmount]': '1' }} }}) export class Pace {{}}
@Component({{ imports: [Box, Step, Heir, Kid, Act, Pace{more}], template: `/*|*/{template}` }})
export class Page {{ n = 1; text = ''; num(n: number) {{}}; flag(b: boolean) {{}} }}
"
        )
    };
    let options =
        r#"{"strictTemplates":true,"strictUnknownElements":true,"strictUnclaimedEventNames":true}"#;
    let with = |template: &str, version| errors(project(&source(template), version, options));
    for (template, expected) in [
        ("<app-box (change)='num($event)' /><app-step [(value)]='n' /><app-heir off />", vec![]),
        ("<app-box (change)='text = $event' />", vec!["2322 text"]),
        ("<button picker (picked)='num($event)'></button>", vec![]),
        ("<app-kid [amount]='1' (window:resize)='num($event)' />", vec![]),
        ("<app-kid [amount]='text' />", vec!["2345 text"]),
        ("<input (document:visibilitychange)='flag($event.target.hidden)'>", vec![]),
        ("<map-pin act></map-pin>", vec![]),
        ("<map-pin></map-pin>", vec!["8001 map-pin"]),
    ] {
        assert_eq!(with(template, "22.4.0"), expected, "{template}");
    }
    let event = "<app-box (noOne)='n = 1' />";
    assert_eq!(with(event, "22.1.0"), [""; 0]);
    assert_eq!(with(event, "22.2.0"), ["8030 noOne"]);
}
