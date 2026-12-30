use tsrs_lsproto::{self as lsproto, Method};

use crate::harness::Project;
use crate::vue_test::{CONFIG, errors};

const COMMON: &str = "export interface Observable<T> { subscribe(next: (value: T) => void): void }
export declare class AsyncPipe { transform<T>(value: Observable<T> | null | undefined): T | null }
export declare class DatePipe { transform(value: Date | string | number | null | undefined, format?: string): string | null }
export declare class KeyValuePipe { transform<K, V>(value: ReadonlyMap<K, V>): { key: K; value: V }[] }
export declare class SlicePipe { transform<T>(value: readonly T[], start: number, end?: number): T[] }
";
const CORE: &str = "export declare function Component(options: any): (target: any) => any\n";
const CLASS: &str = "import { Component } from '@angular/core'
import type { Observable } from '@angular/common'
export interface User { id: number; name: string }
@Component({ templateUrl: './user-list.component.html' })
export class UserListComponent {
  users: User[] = []
  user: User | null = null
  user$!: Observable<User>
  created = new Date()
  count = 1
  map: { [key: string]: string } = {}
  delete = { emit(value: number) {} }
  find(): User | null { return null }
  protected hidden = 'a'
  private secret = 1
  loose: any
  select(user: User) { return this.secret }
  track = (index: number, user: User) => user.id
  take(first: number, second: string) {}
  shorten(text: string) { return text }
  fixed: readonly string[] = []
  gaps: (string | null)[] = []
  nulls: null[] = []
  place: { x: number | null } = { x: 1 }
}
";

fn project(files: &[(&str, &str)]) -> Project {
    let mut all = vec![
        ("node_modules/@angular/core/index.d.ts", CORE),
        ("node_modules/@angular/common/index.d.ts", COMMON),
        ("tsconfig.json", CONFIG),
    ];
    all.extend_from_slice(files);
    Project::new(&all)
}

const TEMPLATE: &str = "user-list.component.html";
const COMPONENT: (&str, &str) = ("user-list.component.ts", CLASS);

#[test]
fn template_types() {
    for (template, expected) in [
        (
            "{{ count.nope }}{{ missing }}{{ hidden.length }}{{ secret }}",
            vec!["2339 nope", "2339 missing", "2341 secret"],
        ),
        (
            "<p *ngIf=\"user\" (click)=\"select(user)\">{{ user.name }}</p>{{ user.name }}",
            vec!["2531 user"],
        ),
        ("@if (user) { {{ user.name }} } @else { {{ user.name }} }", vec!["2531 user"]),
        (
            "@if (user; as u) { {{ u.nope }} } @else if (count) { {{ count.nope }} }",
            vec!["2339 nope", "2339 nope"],
        ),
        (
            "<li *ngFor=\"let u of users; let i = index; trackBy: track\">{{ u.nope }}{{ i.nope }}</li>",
            vec!["2339 nope", "2339 nope"],
        ),
        (
            "@for (u of users; track u.nope; let i = $index) { {{ u.name }}{{ i.nope }}{{ $first }} } @empty { {{ count }} }",
            vec!["2339 nope", "2339 nope"],
        ),
        (
            "{{ (user$ | async)?.nope }}{{ created | date: count }}{{ count | custom: 1 }}",
            vec!["2339 nope", "2345 count"],
        ),
        (
            "@if (find(); as u) { {{ u.name }}{{ u.nope }} }<p *ngIf=\"find() as u\">{{ u.id }}</p>",
            vec!["2339 nope"],
        ),
        (
            "<p (click)=\"delete.emit(1); select({ delete: 1, x: 'new' }.nope)\"></p>",
            vec!["2339 nope"],
        ),
        ("{{ map.title }}", vec![]),
        ("<ng-container *ngIf=\"user$ | async as u\">{{ u.id }}</ng-container>", vec![]),
        (
            "<input #box (input)=\"select($event)\" (keyup.enter)=\"count = box.value\">{{ box.nope }}",
            // Only `strictTemplates` gives `$event` a type.
            vec!["2322 count", "2339 nope"],
        ),
        (
            "<app-x [a]=\"count.nope\" title=\"{{ count.no }}\" (done)=\"select($event.any)\" />",
            vec!["2339 nope", "2339 no"],
        ),
        (
            "@let n = count + 1; {{ n.nope }}@switch (count) { @case ('a') { x } @default { y } }",
            vec!["2339 nope", "2678 'a'"],
        ),
        (
            "a@b.c {{ '}' }} <!-- {{ nope }} --> @defer (when count) { x } @placeholder { {{ nope }} }",
            vec!["2339 nope"],
        ),
    ] {
        let source = format!("/*|*/{template}\n");
        let mut found = errors(project(&[(TEMPLATE, &source), COMPONENT]));
        let mut expected = expected;
        found.sort();
        expected.sort_unstable();
        assert_eq!(found, expected, "{template}");
    }
    // Without the component, nothing is known.
    let found =
        errors(project(&[("other.component.html", "/*|*/{{ a.b }}<p (click)=\"c()\"></p>\n")]));
    assert!(found.is_empty(), "{found:?}");
}

#[test]
fn rename_at_start_of_expression() {
    for usage in [
        "{{ /*|*/count }}",
        "{{/*|*/count}}",
        "{{ 1 +/*|*/count }}",
        "<p [title]=\" /*|*/count\"></p>",
        "@if ( /*|*/count) {}",
    ] {
        let project = project(&[(TEMPLATE, usage), COMPONENT]);
        let prepared: lsproto::PrepareRenamePlaceholder =
            project.typed(Method::TEXT_DOCUMENT_PREPARE_RENAME, "");
        assert_eq!(prepared.placeholder, "count", "{usage}");
        let edit: lsproto::WorkspaceEdit =
            project.typed(Method::TEXT_DOCUMENT_RENAME, r#","newName":"total""#);
        let expected = [
            (TEMPLATE.to_string(), usage.replace("/*|*/count", "total")),
            (COMPONENT.0.to_string(), CLASS.replace("count = 1", "total = 1")),
        ];
        let mut found = project.apply(edit);
        found.sort();
        assert_eq!(found, expected, "{usage}");
        project.close();
    }
}

#[test]
fn names_connect_class_and_template() {
    let template =
        "<p *ngIf=\"count\" (click)=\"count = 2\" [title]=\"{ count }\">{{ count | date }}</p>\n";
    let expected_template = template
        .replace("{ count }", "{ count: total }")
        .replace("\"count", "\"total")
        .replace("{{ count", "{{ total");
    let expected = [
        (TEMPLATE.to_string(), expected_template),
        (COMPONENT.0.to_string(), CLASS.replace("count = 1", "total = 1")),
    ];
    // From either side.
    let marked = CLASS.replace("count = 1", "cou/*|*/nt = 1");
    let template_marked = template.replace("{{ count", "{{ cou/*|*/nt");
    for files in [
        [(TEMPLATE, template), (COMPONENT.0, marked.as_str())],
        [(TEMPLATE, template_marked.as_str()), COMPONENT],
    ] {
        let project = project(&files);
        let edit: lsproto::WorkspaceEdit =
            project.typed(Method::TEXT_DOCUMENT_RENAME, r#","newName":"total""#);
        assert_eq!(project.apply(edit), expected);
        project.close();
    }
}

#[test]
fn template_definitions_in_nodenext_modules() {
    let core = format!(
        "{CORE}export declare function Input(options?: any): (target: any, key: string) => void\n"
    );
    let child = "import { Component, Input } from '@angular/core'\n@Component({ selector: 'app-child', template: '' })\nexport class ChildComponent { @Input() size = 1 }\n";
    let external = "import { Component } from '@angular/core'\n@Component({ templateUrl: './user.component.html' })\nexport class UserComponent { username = 'Ada' }\n";
    let template = "<p>{{ /*|*/username }}</p>";
    let inline = external
        .replace("templateUrl: './user.component.html'", &format!("template: '{template}'"));
    let input = "<app-child [si/*|*/ze]=\"1\"></app-child>";
    for (source, html, expected) in [
        (external, template, "user.component.ts:3:username"),
        (inline.as_str(), "", "user.component.ts:3:username"),
        (external, input, "child.component.ts:3:size"),
    ] {
        let project = Project::new(&[
            ("package.json", r#"{"type":"module","dependencies":{"@angular/core":"^20.0.0"}}"#),
            (
                "tsconfig.json",
                r#"{"compilerOptions":{"module":"NodeNext","moduleResolution":"NodeNext","strict":true}}"#,
            ),
            ("node_modules/@angular/core/index.d.ts", &core),
            (
                "node_modules/@angular/core/package.json",
                r#"{"name":"@angular/core","exports":{".":{"types":"./index.d.ts"}}}"#,
            ),
            ("child.component.ts", child),
            ("user.component.ts", source),
            ("user.component.html", html),
        ]);
        let response: lsproto::DefinitionResponse =
            project.typed(Method::TEXT_DOCUMENT_DEFINITION, "");
        assert_eq!(project.show(response.locations), [expected]);
        project.close();
    }
}

#[test]
fn definition_and_completion() {
    let project = project(&[(TEMPLATE, "{{ user/*|*/s.length }}\n"), COMPONENT]);
    let response: lsproto::DefinitionResponse = project.typed(Method::TEXT_DOCUMENT_DEFINITION, "");
    assert_eq!(project.show(response.locations), ["user-list.component.ts:6:users"]);
    project.close();
    for template in ["{{ /*|*/ }}", "{{ us/*|*/ }}", "<p [id]=\"/*|*/\"></p>", "@if (/*|*/) { }"] {
        let project = self::project(&[(TEMPLATE, template), COMPONENT]);
        let response: lsproto::CompletionResponse =
            project.typed(Method::TEXT_DOCUMENT_COMPLETION, "");
        project.close();
        let labels: Vec<String> =
            response.list.unwrap().items.into_iter().map(|item| item.label).collect();
        assert!(labels.iter().any(|label| label == "users"), "{template}: {labels:?}");
    }
}

/// A component with its template in the decorator, marked with `/*|*/`.
fn inline(template: &str) -> String {
    CLASS.replace(
        "templateUrl: './user-list.component.html'",
        &format!("selector: 'app-users', template: `{template}`"),
    )
}

#[test]
fn inline_templates() {
    for (template, expected) in [
        ("{{ count.nope }}{{ hidden.length }}{{ secret }}", vec!["2339 nope", "2341 secret"]),
        (
            "\n  @for (u of users; track u.id) { <b (click)=\"select(u.id)\">{{ u.name }}</b> }\n",
            vec!["2345 u.id"],
        ),
        ("<p *ngIf=\"user$ | async as u\">{{ u.nope }}</p>", vec!["2339 nope"]),
        ("{{ users[0].name }}{{ 'a' | uppercase }}", vec![]),
        // Not the source's text, so not checked.
        ("{{ count.nope }}\\n", vec![]),
        ("{{ count.nope }}${1}", vec![]),
    ] {
        let source = inline(&format!("/*|*/{template}"));
        let mut found = errors(project(&[("users.ts", &source)]));
        found.sort();
        assert_eq!(found, expected, "{template}");
    }
}

#[test]
fn inline_template_features() {
    let completion = |source: &str| {
        let project = project(&[("users.ts", source)]);
        let response: lsproto::CompletionResponse =
            project.typed(Method::TEXT_DOCUMENT_COMPLETION, "");
        project.close();
        response.list.unwrap().items.into_iter().map(|item| item.label).collect::<Vec<_>>()
    };
    let labels = completion(&inline("{{ us/*|*/ }}"));
    assert!(labels.iter().any(|label| label == "users"), "{labels:?}");
    let labels = completion(&inline("{{ user?./*|*/ }}"));
    assert!(labels.iter().any(|label| label == "name"), "{labels:?}");

    let marked = inline("{{ user/*|*/s.length }}");
    let project = project(&[("users.ts", &marked)]);
    let response: lsproto::DefinitionResponse = project.typed(Method::TEXT_DOCUMENT_DEFINITION, "");
    assert_eq!(project.show(response.locations), ["users.ts:6:users"]);
    project.close();

    // Rename from the class changes the template, and the reverse.
    let template = "<p [title]=\"{ count }\">{{ count }}</p>";
    let expected =
        inline("<p [title]=\"{ count: total }\">{{ total }}</p>").replace("count = 1", "total = 1");
    for marked in [
        inline(template).replace("count = 1", "cou/*|*/nt = 1"),
        inline(&template.replace("{{ count", "{{ cou/*|*/nt")),
    ] {
        let project = self::project(&[("users.ts", &marked)]);
        let edit: lsproto::WorkspaceEdit =
            project.typed(Method::TEXT_DOCUMENT_RENAME, r#","newName":"total""#);
        assert_eq!(project.apply(edit), [("users.ts".to_string(), expected.clone())]);
        project.close();
    }
}

#[test]
fn short_file_names() {
    let class = CLASS
        .replace("user-list.component.html", "user-list.html")
        .replace("UserListComponent", "UserList");
    let found = errors(project(&[
        ("user-list.html", "/*|*/{{ count.nope }}{{ users.length }}\n"),
        ("user-list.ts", &class),
    ]));
    assert_eq!(found, ["2339 nope"]);
    // HTML that no component names is only HTML.
    let found = errors(project(&[
        ("page.html", "/*|*/{{ count.nope }}\n"),
        ("page.ts", "export const a = 1\n"),
    ]));
    assert!(found.is_empty(), "{found:?}");
}

const DECLARATIONS: &str = "
export interface InputSignalWithTransform<T, W> { (): T; __brand: W }
export interface InputSignal<T> extends InputSignalWithTransform<T, T> {}
export interface Signal<T> { (): T }
export interface ModelSignal<T> extends InputSignal<T> { set(value: T): void; subscribe(next: (value: T) => void): void }
export declare class EventEmitter<T> { emit(value?: T): void }
export declare const input: { <T>(value: T, options?: { alias?: string }): InputSignal<T>; required<T>(options?: { alias?: string }): InputSignal<T> }
export declare function model<T>(value: T): ModelSignal<T>
export declare function Component(options: any): (target: any) => any
export declare function Directive(options: any): (target: any) => any
export declare function Pipe(options: any): (target: any) => any
export declare function Input(options?: any): (target: any, key: string) => void
export declare function Output(options?: any): (target: any, key: string) => void
";
const CARD: &str = "import { Component, Directive, EventEmitter, Input, Output, Pipe, input, model } from '@angular/core'
@Component({ selector: 'app-card', template: '' })
export class Card {
  @Input() title = ''
  @Input('size') width = 1
  @Input({ transform: Boolean }) open = false
  user = input.required<{ id: number }>()
  page = model(1)
  @Output() picked = new EventEmitter<{ id: number }>()
}
@Directive({ selector: '[appMark], app-other' })
export class Mark { @Input() appMark = '' }
@Pipe({ name: 'shout' })
export class ShoutPipe { transform(value: string, times?: number): string { return value } }
@Pipe({ name: 'twice' })
export class TwicePipe { transform(value: string, by: number): string { return value } }
@Component({ selector: 'app-list', template: '' })
export class List<T> { @Input() items: T[] = [] }
";

fn declared<'a>(template: &'a str, component: &'a str, card: &'a str, config: &'a str) -> Project {
    Project::new(&[
        ("node_modules/@angular/core/index.d.ts", DECLARATIONS),
        ("node_modules/@angular/common/index.d.ts", COMMON),
        ("tsconfig.json", config),
        (TEMPLATE, template),
        (COMPONENT.0, component),
        ("card.ts", card),
    ])
}

#[test]
fn inputs_outputs_and_pipes() {
    let strict =
        CONFIG.replacen('{', "{\"angularCompilerOptions\": { \"strictTemplates\": true }, ", 1);
    for (template, expected) in [
        (
            "<app-card [title]=\"count\" [size]=\"'a'\" [width]=\"'a'\" [open]=\"''\" />",
            vec!["2345 count", "2345 'a'"],
        ),
        (
            "<app-card [user]=\"users[0]\" [title]=\"''\" /><app-card [user]=\"count\" />",
            vec!["2345 count"],
        ),
        ("<app-card [(page)]=\"count\" /><app-card [(page)]=\"created\" />", vec!["2345 created"]),
        (
            "<app-card (picked)=\"$event.nope; $event.id\" (pageChange)=\"$event.nope\" (click)=\"$event.any\" />",
            vec!["2339 nope", "2339 nope"],
        ),
        (
            "<p [appMark]=\"count\" [id]=\"count\"></p><app-other [appMark]=\"count\" />",
            vec!["2345 count", "2345 count"],
        ),
        ("<input (input)=\"select($event)\">", vec!["2739 $event"]),
        (
            "{{ 'a' | shout: 1 }}{{ count | shout }}{{ ('a' | shout).nope }}",
            vec!["2345 count", "2339 nope"],
        ),
        (
            "<app-list [items]=\"users\" [nope]=\"1\" /><app-unknown [a]=\"1\" (b)=\"$event.c\" />",
            vec![],
        ),
    ] {
        let source = format!("/*|*/{template}\n");
        let mut found = errors(declared(&source, CLASS, CARD, &strict));
        let mut expected = expected;
        found.sort();
        expected.sort_unstable();
        assert_eq!(found, expected, "{template}");
    }
    // Without `strictTemplates` the types of inputs do not matter, those of other expressions do.
    let source = "/*|*/<app-card [title]=\"count\" [size]=\"nope\" />\n";
    assert_eq!(errors(declared(source, CLASS, CARD, CONFIG)), ["2339 nope"]);
}

/// Types as the Angular compiler writes them. `ui-old` has the format of its versions before 16.
const UI_PACKAGE: &str = "import * as i0 from '@angular/core'
declare class Panel {
  title: string
  get open(): boolean
  set open(value: boolean)
  static ngAcceptInputType_open: boolean | ''
  get size(): number
  set size(value: number | string)
  protected class: string
  names: string[]
  spot: { x: number; size?: number }
  width: i0.InputSignal<number>
  page: i0.ModelSignal<number>
  picked: i0.EventEmitter<{ id: number }>
  static ɵcmp: i0.ɵɵComponentDeclaration<Panel, \"ui-panel\", [\"uiPanel\"], { \"title\": { \"alias\": \"title\"; \"required\": false; }; \"names\": { \"alias\": \"names\"; \"required\": false; }; \"spot\": { \"alias\": \"spot\"; \"required\": false; }; \"open\": { \"alias\": \"open\"; \"required\": false; }; \"size\": { \"alias\": \"size\"; \"required\": false; }; \"width\": { \"alias\": \"uiWidth\"; \"required\": true; \"isSignal\": true; }; \"page\": { \"alias\": \"page\"; \"required\": false; \"isSignal\": true; }; }, { \"picked\": \"picked\"; \"page\": \"pageChange\"; }, never, [\"*\"], true, never>
}
declare class Rows<T, K extends string> {
  rows: T[]
  by: (row: T) => K
  label: string
  static ɵcmp: i0.ɵɵComponentDeclaration<Rows<any, any>, \"ui-old\", never, { \"rows\": \"rows\"; \"by\": \"by\"; \"label\": \"label\"; }, {}, never, never, false>
}
export declare class Tip {
  uiTip: string
  translate: string
  delay: number
  shown: i0.EventEmitter<boolean>
  static ɵdir: i0.ɵɵDirectiveDeclaration<Tip, \"[uiTip], [ui-tip], [translate]\", never, { \"uiTip\": { \"alias\": \"uiTip\"; \"required\": false; }; \"translate\": { \"alias\": \"translate\"; \"required\": false; }; \"delay\": { \"alias\": \"uiTipDelay\"; \"required\": false; }; }, { \"shown\": \"uiTipShown\"; }, never, never, true, never>
}
declare class Hidden {
  title: string
  static ɵcmp: i0.ɵɵComponentDeclaration<Hidden, \"ui-hidden\", never, { \"title\": \"title\"; }, {}, never, never, true, never>
}
export { Panel as P, Rows }
";

fn packaged(template: &str, config: &str) -> Project {
    package(UI_PACKAGE, template, config)
}

fn package(types: &str, template: &str, config: &str) -> Project {
    let component = format!("import 'ui'\n{CLASS}");
    Project::new(&[
        ("node_modules/@angular/core/index.d.ts", DECLARATIONS),
        ("node_modules/@angular/common/index.d.ts", COMMON),
        ("node_modules/ui/index.d.ts", types),
        ("tsconfig.json", config),
        (TEMPLATE, template),
        (COMPONENT.0, &component),
        ("card.ts", CARD),
    ])
}

#[test]
fn components_of_packages() {
    let strict =
        CONFIG.replacen('{', "{\"angularCompilerOptions\": { \"strictTemplates\": true }, ", 1);
    for (template, expected) in [
        (
            "<ui-panel [title]=\"count\" [uiWidth]=\"'a'\" [open]=\"1\" (picked)=\"$event.id; $event.nope\" />",
            vec!["2345 count", "2345 'a'", "2345 1", "2339 nope"],
        ),
        // The setter takes more than the getter returns, which its type does not say.
        ("<ui-panel [title]=\"hidden\" [uiWidth]=\"1\" [open]=\"''\" [size]=\"'1'\" />", vec![]),
        ("<ui-panel [nope]=\"1\" (gone)=\"$event.a\" [class]=\"hidden\" />", vec![]),
        (
            "<ui-panel [(page)]=\"count\" (pageChange)=\"$event.nope\" /><ui-panel [(page)]=\"created\" />",
            vec!["2339 nope", "2345 created"],
        ),
        (
            "<ui-old [rows]=\"users\" [by]=\"find\" [label]=\"count\" /><ui-old [rows]=\"count\" />",
            vec!["2345 count", "2345 count"],
        ),
        // A directive has inputs of other names than its selector, and so does the element it is on.
        (
            "<p ui-tip [uiTipDelay]=\"'a'\" (uiTipShown)=\"$event.nope\" [id]=\"count\" (click)=\"$event.no\"></p>",
            vec!["2345 'a'", "2339 nope", "2339 no"],
        ),
        (
            "<app-card [title]=\"count\" [uiTip]=\"count\" [uiTipDelay]=\"1\" />",
            vec!["2345 count", "2345 count"],
        ),
        (
            "<p [uiTipDelay]=\"'a'\"></p><ui-hidden [title]=\"count\" /><p [translate]=\"count\"></p>",
            vec![],
        ),
    ] {
        let mut found = errors(packaged(&format!("/*|*/{template}\n"), &strict));
        let mut expected = expected;
        found.sort();
        expected.sort_unstable();
        assert_eq!(found, expected, "{template}");
    }
    // Without `strictTemplates` neither inputs nor `$event` have types.
    for (handler, expected) in [
        ("select($event); $event.nope; count = $event.id.nope", vec![]),
        ("missing($event)", vec!["2339 missing"]),
        ("find($event)", vec!["2554 $event"]),
        ("$event.id.toFixed(1, 2, 3); $event.id()", vec![]),
        ("take($event.id, 123); count = $event", vec!["2345 123"]),
        ("take(1, $event); count = 'a'", vec!["2322 count"]),
        ("count = $event ? 'a' : 'b'; count = $event || 'a'", vec!["2322 count"]),
        ("$event.id.toFixed(hidden); select({ id: $event.id, name: $event.id })", vec![]),
        ("select({ id: 'a', name: $event.nope })", vec!["2322 id"]),
        ("select({ id: $event.id })", vec!["2741 { id: $event.id }"]),
        ("count === $event; map[$event]; take($event.a.b(), 'a')", vec![]),
    ] {
        let source = format!("/*|*/<ui-panel [title]=\"count\" (picked)=\"{handler}\" />\n");
        assert_eq!(errors(packaged(&source, CONFIG)), expected, "{handler}");
    }
}

/// Classes whose selectors have more than one part, with an input or output of its own each, so that a problem shows
/// that the element has the class.
const COMPOUND: &str = "import * as i0 from '@angular/core'
export declare class Button {
  tone: string
  pressed: i0.EventEmitter<number>
  static ɵcmp: i0.ɵɵComponentDeclaration<Button, \"    button[ui-button], a[ui-button],\\n    button[uiButton]\", never, { \"tone\": \"tone\"; }, { \"pressed\": \"pressed\"; }, never, never, true, never>
}
export declare class Field {
  mask: string
  static ɵdir: i0.ɵɵDirectiveDeclaration<Field, \"input[type='Text'][uiField], textarea[uiField]:not([rows]):not(.plain)\", never, { \"mask\": \"mask\"; }, {}, never, never, true, never>
}
export declare class Common {
  open: string
  static ɵdir: i0.ɵɵDirectiveDeclaration<Common, \"form:not([uiPlain]), a[href], .box\", never, { \"open\": \"open\"; }, {}, never, never, true, never>
}
";
const OWN: &str = "import { Component, Directive, Input } from '@angular/core'
@Directive({ selector: 'td.money.round, [appA][appB], :not(p)[appC]' })
export class Cell { @Input() digits = 1 }
@Directive({ selector: 'panel, [mode=edit]' })
export class Panel { @Input() head = '' }
@Component({ selector: 'app-part[wide]', template: '' })
export class Part { @Input() wide = true }
@Directive({ selector: 'i:not(.off), b[type=text], [save]' })
export class Mark { @Input() mark = '' }
@Directive({ selector: 'use:not([href]), u.café' })
export class Use { @Input() mark = '' }
@Component({ selector: 'app-tile', template: '' })
export class Tile { @Input() name = '' }
@Directive({ selector: 'app-tile.big' })
export class Big { @Input() name: string | number = ''; @Input() scale = '' }
";

#[test]
fn compound_selectors() {
    let strict =
        CONFIG.replacen('{', "{\"angularCompilerOptions\": { \"strictTemplates\": true }, ", 1);
    for (template, expected) in [
        (
            "<button ui-button [tone]=\"count\" (pressed)=\"$event.nope\"></button><a uiButton ui-button [tone]=\"1\"></a><button [uiButton]=\"hidden\" [tone]=\"2\"></button>",
            vec!["2345 count", "2339 nope", "2345 1", "2345 2"],
        ),
        // Another element, no attribute, and a name in another case.
        (
            "<p ui-button [tone]=\"count\" (pressed)=\"$event.nope\"></p><button [tone]=\"count\"></button><a uiButton [tone]=\"count\"></a><button UI-BUTTON [tone]=\"1\"></button>",
            vec![],
        ),
        // The value of an attribute, in any case, but not one that is bound.
        (
            "<input uiField type=\"TEXT\" [mask]=\"1\"><input uiField type=\"url\" [mask]=\"2\"><input uiField [mask]=\"3\"><input uiField [type]=\"'text'\" [mask]=\"4\"><input uiField type=\"{{ hidden }}\" [mask]=\"5\">",
            vec!["2345 1"],
        ),
        (
            "<textarea uiField class=\"a b\" [mask]=\"1\"></textarea><textarea uiField rows=\"2\" [mask]=\"2\"></textarea><textarea uiField [rows]=\"2\" [mask]=\"3\"></textarea><textarea uiField class=\"a Plain\" [mask]=\"4\"></textarea>",
            vec!["2345 1"],
        ),
        // Of plain HTML, and the directive may not be in scope.
        (
            "<form [open]=\"1\"></form><a href=\"/\" [open]=\"1\"></a><p class=\"box\" [open]=\"1\"></p>",
            vec![],
        ),
        // Two on one element, and one of them behind `*ngIf`.
        (
            "<button ui-button appA (appB)=\"count\" [tone]=\"1\" [digits]=\"'a'\"></button><a *ngIf=\"count\" ui-button [tone]=\"2\"></a>",
            vec!["2345 1", "2345 'a'", "2345 2"],
        ),
        (
            "<td class=\" round  money\" [digits]=\"'a'\"></td><td class=\"money\" [digits]=\"'b'\"></td><td [class.money]=\"count\" class=\"round\" [digits]=\"'c'\"></td>",
            vec!["2345 'a'"],
        ),
        (
            "<b appC [digits]=\"'a'\"></b><p appC [digits]=\"'b'\"></p><b appA [digits]=\"'c'\"></b><b appA [attr.appB]=\"1\" [digits]=\"'d'\"></b>",
            vec!["2345 'a'"],
        ),
        (
            "<panel [head]=\"1\"></panel><b mode=\"edit\" [head]=\"2\"></b><b mode=\"view\" [head]=\"3\"></b>",
            vec!["2345 1", "2345 2"],
        ),
        ("<app-part [wide]=\"1\" /><app-part [(wide)]=\"count\" />", vec!["2345 1", "2345 count"]),
        // A binding hides the value that is written, and a name in parentheses is the whole name.
        (
            "<i CLASS=\"Off\" [mark]=\"1\"></i><i class=\"off\" [class]=\"hidden\" [mark]=\"2\"></i><b type=\"text\" [type]=\"hidden\" [mark]=\"3\"></b><p (on-save)=\"count\" [mark]=\"4\"></p><p on-save=\"count\" [mark]=\"5\"></p>",
            vec!["2345 2", "2345 5"],
        ),
        (
            "<b type=\"text\" type=\"url\" [mark]=\"1\"></b><svg><use xlink:href=\"#a\" [mark]=\"2\" /><use [mark]=\"3\" /></svg><u class=\"café\" [mark]=\"4\"></u><u class=\"caf\" [mark]=\"5\"></u>",
            vec!["2345 3", "2345 5"],
        ),
        // An attribute without brackets is one that selects, and can be the input.
        ("<app-part wide=\"\\d\" /><app-part other=\"\\d\" />", vec!["2345 \\d"]),
        // The component decides about its own inputs.
        ("<app-tile class=\"big\" [name]=\"1\" [scale]=\"2\" />", vec!["2345 1", "2345 2"]),
        // On the template, and what `*` names is not on the element.
        (
            "<ng-template appA appB [digits]=\"'a'\"></ng-template><b *appA=\"count\" appB [digits]=\"'b'\"></b>",
            vec!["2345 'a'"],
        ),
    ] {
        let component = format!("import 'ui'\n{CLASS}");
        let source = format!("/*|*/{template}\n");
        let mut found = errors(Project::new(&[
            ("node_modules/@angular/core/index.d.ts", DECLARATIONS),
            ("node_modules/@angular/common/index.d.ts", COMMON),
            ("node_modules/ui/index.d.ts", COMPOUND),
            ("tsconfig.json", &strict),
            (TEMPLATE, &source),
            (COMPONENT.0, &component),
            ("own.ts", OWN),
        ]));
        let mut expected = expected;
        found.sort();
        expected.sort_unstable();
        assert_eq!(found, expected, "{template}");
    }
}

/// Classes that inherit inputs and outputs, as a package has them: from a class of the same file that is not exported,
/// and from one of another file under a short name.
const INHERITED: &str = "import * as i0 from '@angular/core'
import { b as Base } from './chunk'
import * as i1 from './chunk'
declare class Local extends Base<string> {
  tone: string
  get wide(): number
  set wide(value: number | string)
  static ngAcceptInputType_open: boolean | ''
  open: boolean
  static ɵdir: i0.ɵɵDirectiveDeclaration<Local, never, never, { \"tone\": \"tone\"; \"wide\": \"wide\"; \"open\": \"open\"; }, {}, never, never, true, never>
}
export declare class Button extends Local {
  static ɵcmp: i0.ɵɵComponentDeclaration<Button, \"button[ui-button], ui-button\", never, {}, {}, never, never, true, never>
}
export declare class Table<T> extends i1.b<T> {
  size: string
  static ɵcmp: i0.ɵɵComponentDeclaration<Table<any>, \"ui-table\", never, { \"size\": \"tableSize\"; }, {}, never, never, true, never>
}
declare const Mixed: new () => { value: string }
export declare class Mixin extends Mixed {
  static ɵcmp: i0.ɵɵComponentDeclaration<Mixin, \"ui-mixin\", never, {}, {}, never, never, true, never>
}
";
const CHUNK: &str = "import * as i0 from '@angular/core'
declare class Base<T> {
  value: T
  size: number
  chosen: i0.EventEmitter<T>
  static ɵdir: i0.ɵɵDirectiveDeclaration<Base<any>, never, never, { \"value\": \"value\"; \"size\": \"size\"; }, { \"chosen\": \"chosen\"; }, never, never, true, never>
}
export { Base as b }
";
const PARENTS: &str =
    "import { Directive, EventEmitter, Input, Output, input, model, type InputSignal } from '@angular/core'
const transform = Number
const options = { transform }
@Directive()
export abstract class Parent<T> {
  @Input() item!: T
  @Input('label') text = ''
  @Input() old = 1
  @Input({ transform: Boolean }) flag = false
  level = input(1)
  page = model(1)
  @Output() chosen = new EventEmitter<T>()
  @Output('gone') removed = new EventEmitter<number>()
  @Input() given!: InputSignal<number>
  @Input(options) amount = 0
  @Input({ transform }) total = 0
  static ngAcceptInputType_marked: boolean
  @Input() marked = false
  @Input('both') former: string | number = 0
  @Input() set most(value: number | string) {}
  get most(): number { return 1 }
}
export class Plain extends Parent<string> {}
";
const CHILDREN: &str = "import { Component, Directive, Input } from '@angular/core'
import { Parent as Super, Plain } from './parents'
import * as parents from './parents'
export interface User { id: number; name: string }
@Directive()
class Middle extends Super<User> { @Input() extra = '' }
@Component({ selector: 'app-child', template: '' })
export class Child extends Middle {
  @Input('caption') override text = ''
  override old: any = 1
  @Input() both = ''
  @Input({ transform: Boolean }) override marked = false
  @Input() override most = 1
}
@Component({ selector: 'app-spaced', template: '' })
export class Spaced extends parents.Parent<number> {}
@Component({ selector: 'app-plain', template: '' })
export class Under extends Plain {}
";

/// The same as what it extends, down to the name.
const THEMED: &str = "import { Component } from '@angular/core'
import { Child as Base } from './children'
@Component({ selector: 'app-themed', template: '' })
export class Child extends Base {}
";

#[test]
fn parents_by_default_and_half_written() {
    let strict =
        CONFIG.replacen('{', "{\"angularCompilerOptions\": { \"strictTemplates\": true }, ", 1);
    let source = "import { Directive, Input } from '@angular/core'\n@Directive()\nexport default class Actual { disabled = ''; @Input() size = 1 }\n";
    let other = "import { Directive, Input } from '@angular/core'\n@Directive()\nexport class Base { @Input() disabled = ''; size = 1 }\n";
    let child = "import { Directive } from '@angular/core'\nimport Base from './source'\n@Directive({ selector: '[flag]' })\nexport class Child extends Base {}\n";
    // Two default exports, one of which extends the other.
    let own = "import { Component } from '@angular/core'\nimport Base from './source'\n@Component({ selector: 'app-own', template: '' })\nexport default class Own extends Base {}\n";
    let template = "/*|*/<b flag [disabled]=\"1\"></b><b flag [size]=\"'a'\"></b><app-own [disabled]=\"2\" [size]=\"'b'\" />\n";
    for (child, expected) in [
        (child.to_string(), vec!["2345 'a'", "2345 'b'"]),
        // While the name of the module is being written.
        (child.replace("'./source'", "ui/base"), vec!["2345 'b'"]),
        (child.replace("'./source'", ""), vec!["2345 'b'"]),
    ] {
        let found = errors(Project::new(&[
            ("node_modules/@angular/core/index.d.ts", DECLARATIONS),
            ("node_modules/@angular/common/index.d.ts", COMMON),
            ("tsconfig.json", &strict),
            (TEMPLATE, template),
            COMPONENT,
            ("source.ts", source),
            ("other.ts", other),
            ("child.ts", &child),
            ("own.ts", own),
        ]));
        assert_eq!(found, expected, "{child}");
    }
}

#[test]
fn rename_skips_classes_that_do_not_match() {
    let decor = "import { Directive, Input } from '@angular/core'\n@Directive({ selector: 'app-card.big, button[tip]' })\nexport class Decor { title = 0; @Input() tip = '' }\n@Directive({ selector: 'a[tip]' })\nexport class Link { @Input() tip = '' }\n";
    for (template, card, decor_after) in [
        (
            "<app-card class=\"big\" [ti/*|*/tle]=\"''\" />",
            CARD.replace("title = ''", "label = ''"),
            decor.to_string(),
        ),
        (
            "<a [t/*|*/ip]=\"''\"></a>",
            CARD.to_string(),
            decor.replace("Link { @Input() tip", "Link { @Input() label"),
        ),
    ] {
        let project = Project::new(&[
            ("node_modules/@angular/core/index.d.ts", DECLARATIONS),
            ("node_modules/@angular/common/index.d.ts", COMMON),
            ("tsconfig.json", CONFIG),
            (TEMPLATE, template),
            COMPONENT,
            ("card.ts", CARD),
            ("decor.ts", decor),
        ]);
        let edit: lsproto::WorkspaceEdit =
            project.typed(Method::TEXT_DOCUMENT_RENAME, r#","newName":"label""#);
        let mut found = project.apply(edit);
        found.retain(|(name, _)| name != TEMPLATE);
        let mut expected =
            vec![("card.ts".to_string(), card), ("decor.ts".to_string(), decor_after)];
        expected.retain(|(_, text)| text != CARD && text != decor);
        assert_eq!(found, expected, "{template}");
        project.close();
    }
}

#[test]
fn inherited_inputs_and_outputs() {
    let strict =
        CONFIG.replacen('{', "{\"angularCompilerOptions\": { \"strictTemplates\": true }, ", 1);
    for (template, expected) in [
        (
            "<button ui-button [tone]=\"count\" [value]=\"1\" [size]=\"'a'\" (chosen)=\"$event.nope\"></button>",
            vec!["2345 count", "2345 1", "2345 'a'", "2339 nope"],
        ),
        // The setter takes more than the getter returns; `ngAcceptInputType_open` is inherited.
        ("<ui-button [wide]=\"'a'\" [open]=\"''\" /><ui-button [open]=\"1\" />", vec!["2345 1"]),
        // The alias of the class replaces the one of its parent. The parameter is not known.
        (
            "<ui-table [tableSize]=\"count\" [size]=\"created\" [value]=\"count\" (chosen)=\"$event.any\" />",
            vec!["2345 count"],
        ),
        ("<ui-mixin [value]=\"count\" />", vec![]),
        (
            "<app-child [item]=\"count\" [extra]=\"1\" [level]=\"'a'\" [(page)]=\"created\" (chosen)=\"$event.nope\" (gone)=\"$event.no\" (pageChange)=\"$event.none\" />",
            vec![
                "2345 count",
                "2345 1",
                "2345 'a'",
                "2345 created",
                "2339 nope",
                "2339 no",
                "2339 none",
            ],
        ),
        (
            "<app-child [caption]=\"count\" [label]=\"created\" [old]=\"created\" [flag]=\"''\" (removed)=\"$event.any\" />",
            vec!["2345 count"],
        ),
        // The nearest class decides, also where the type of its parent's is not known.
        (
            "<app-child [both]=\"1\" [most]=\"'a'\" /><app-spaced [most]=\"'b'\" />",
            vec!["2345 1", "2345 'a'"],
        ),
        ("<app-child [marked]=\"'a'\" /><app-spaced [marked]=\"'b'\" />", vec!["2345 'b'"]),
        ("<app-spaced [given]=\"created\" [amount]=\"'1'\" [total]=\"'1'\" />", vec![]),
        ("<app-spaced [item]=\"hidden\" [label]=\"count\" />", vec!["2345 hidden", "2345 count"]),
        (
            "<app-themed [item]=\"count\" [caption]=\"created\" />",
            vec!["2345 count", "2345 created"],
        ),
        // Angular does not look past a class without a decorator.
        ("<app-plain [item]=\"count\" [label]=\"count\" />", vec![]),
    ] {
        let component = format!("import 'ui'\n{CLASS}");
        let source = format!("/*|*/{template}\n");
        let mut found = errors(Project::new(&[
            ("node_modules/@angular/core/index.d.ts", DECLARATIONS),
            ("node_modules/@angular/common/index.d.ts", COMMON),
            ("node_modules/ui/index.d.ts", INHERITED),
            ("node_modules/ui/chunk.d.ts", CHUNK),
            ("tsconfig.json", &strict),
            (TEMPLATE, &source),
            (COMPONENT.0, &component),
            ("parents.ts", PARENTS),
            ("children.ts", CHILDREN),
            ("themed.ts", THEMED),
            ("theme/themed.ts", &THEMED.replace("./children", "../children")),
            // Another class with a name that is looked for.
            ("other.ts", &PARENTS.replace("item!: T", "item!: Date").replace("abstract ", "")),
        ]));
        let mut expected = expected;
        found.sort();
        expected.sort_unstable();
        assert_eq!(found, expected, "{template}");
    }
}

const UNUSUAL: &str = "import * as i0 from '@angular/core'
declare const key: 'v'
export declare class Tip {
  title: number
  clicked: i0.EventEmitter<string>
  static ɵdir: i0.ɵɵDirectiveDeclaration<Tip, \"[title]\", never, { \"title\": \"title\"; }, { \"clicked\": \"click\"; }, never, never, true, never>
}
export declare class Hot {
  title: number
  up: i0.EventEmitter<number>
  pressed: i0.EventEmitter<number>
  static ɵdir: i0.ɵɵDirectiveDeclaration<Hot, \"[hot]\", never, { \"title\": \"title\"; }, { \"up\": \"keyup\"; \"pressed\": \"click\"; }, never, never, true, never>
}
export declare class Grid<T> {
  row: T
  label: string
  chosen: i0.EventEmitter<keyof T>
  static ɵcmp: i0.ɵɵComponentDeclaration<Grid<any>, \"ui-grid\", never, { \"row\": \"row\"; \"label\": \"label\"; }, { \"chosen\": \"chosen\"; }, never, never, true, never>
}
export default class Box {
  v: string
  name: string
  source: i0.InputSignal<number>
  get 'size'(): number
  set 'size'(value: number | string)
  static ɵcmp: i0.ɵɵComponentDeclaration<Box, \"ui-box\", never, { [key]: \"v\"; \"name\": \"name\"; \"size\": \"size\"; \"source\": { \"alias\": \"source\"; \"required\": false; \"isSignal\": false; }; }, {}, never, never, true, never>
}
";

#[test]
fn unusual_packages() {
    let strict =
        CONFIG.replacen('{', "{\"angularCompilerOptions\": { \"strictTemplates\": true }, ", 1);
    for (template, expected) in [
        // Every element has a title and clicks, with or without the directive.
        ("<p [title]=\"'a'\" (click)=\"$event.preventDefault()\"></p>", vec![]),
        (
            "<p hot (keyup.enter)=\"$event.preventDefault()\" (click)=\"$event.preventDefault()\"></p>",
            vec![],
        ),
        ("<app-card hot [title]=\"1\" />", vec!["2345 1"]),
        (
            "<ui-grid [row]=\"count\" [label]=\"count\" (chosen)=\"take(1, $event)\" />",
            vec!["2345 count"],
        ),
        ("<ui-box [size]=\"'auto'\" [source]=\"hidden\" [name]=\"count\" />", vec!["2345 count"]),
    ] {
        let project = package(UNUSUAL, &format!("/*|*/{template}\n"), &strict);
        assert_eq!(errors(project), expected, "{template}");
    }
}

#[test]
fn strictness_of_templates() {
    let template = "/*|*/<ui-panel [title]=\"count\" (picked)=\"$event.nope\" />\n";
    let events =
        "/*|*/<ui-panel (picked)=\"$event.nope\" /><p uiTip=\"\" (click)=\"$event.no\"></p>\n";
    let inner = "/*|*/<ui-panel [title]=\"shorten(42)\" [names]=\"fixed\" />\n";
    let touch = "/*|*/<p (touchstart)=\"$event.no\"></p>\n";
    let transition = "/*|*/<p (transitionrun)=\"$event.no\"></p>\n";
    let nested = "/*|*/<ui-panel [names]=\"gaps\" [spot]=\"place\" />\n";
    let piped = "/*|*/<ui-panel [names]=\"count ? (hidden | shout:1) : []\" />\n";
    let nulls = "/*|*/<ui-panel [names]=\"nulls\" />\n";
    let argument = "/*|*/<ui-panel [title]=\"shorten(count | shout:1)\" [names]=\"count || 2 | shout:'b'\" />\n";
    let part = "/*|*/<ui-panel [spot]=\"{ x: null }\" />\n";
    let typo = "/*|*/<ui-panel [spot]=\"{ x: 1, sizes: 1 }\" />\n";
    let nullable = "/*|*/<ui-panel [title]=\"count ? null : ''\" />\n";
    let text = "/*|*/<ui-panel title=\"\\d\" uiWidth=\"\\d\" />\n";
    for (template, options, expected) in [
        (template, "\"strictTemplates\": true, \"strictInputTypes\": false", vec!["2339 nope"]),
        (
            template,
            "\"strictTemplates\": true, \"strictOutputEventTypes\": false",
            vec!["2345 count"],
        ),
        (template, "\"strictInputTypes\": true", vec!["2345 count"]),
        (events, "\"strictTemplates\": true, \"strictOutputEventTypes\": false", vec!["2339 no"]),
        (events, "\"strictTemplates\": true, \"strictDomEventTypes\": false", vec!["2339 nope"]),
        (touch, "\"strictTemplates\": true, \"strictOutputEventTypes\": false", vec!["2339 no"]),
        (
            transition,
            "\"strictTemplates\": true, \"strictOutputEventTypes\": false",
            vec!["2339 no"],
        ),
        (transition, "\"strictTemplates\": true, \"strictDomEventTypes\": false", vec![]),
        (
            nested,
            "\"strictTemplates\": true, \"strictNullInputTypes\": false",
            vec!["2345 gaps", "2345 place"],
        ),
        (nulls, "\"strictTemplates\": true, \"strictNullInputTypes\": false", vec!["2345 nulls"]),
        (piped, "\"strictTemplates\": false", vec![]),
        (
            piped,
            "\"strictTemplates\": true, \"strictNullInputTypes\": false",
            vec!["2345 count ? (hidden | shout:1) : []"],
        ),
        (part, "\"strictTemplates\": true, \"strictNullInputTypes\": false", vec!["2322 x"]),
        (argument, "\"strictTemplates\": false", vec![]),
        (
            argument,
            "\"strictTemplates\": true, \"strictInputTypes\": false",
            vec!["2345 count", "2345 count || 2"],
        ),
        (part, "\"strictTemplates\": true, \"strictInputTypes\": false", vec![]),
        (typo, "\"strictTemplates\": true", vec!["2561 sizes"]),
        (typo, "\"strictTemplates\": true, \"strictInputTypes\": false", vec![]),
        (inner, "\"strictTemplates\": true", vec!["2345 42", "4104 fixed"]),
        (inner, "\"strictTemplates\": true, \"strictInputTypes\": false", vec!["2345 42"]),
        (text, "\"strictTemplates\": true", vec!["2345 \\d"]),
        (text, "\"strictTemplates\": true, \"strictAttributeTypes\": false", vec![]),
        (text, "\"strictTemplates\": true, \"strictInputTypes\": false", vec![]),
        (nullable, "\"strictTemplates\": true", vec!["2345 count ? null : ''"]),
        (nullable, "\"strictTemplates\": true, \"strictNullInputTypes\": false", vec![]),
    ] {
        let config =
            CONFIG.replacen('{', &format!("{{\"angularCompilerOptions\": {{ {options} }}, "), 1);
        assert_eq!(errors(packaged(template, &config)), expected, "{template} {options}");
    }
}

#[test]
fn strictness_by_version() {
    let component = format!("import 'ui'\n{CLASS}");
    for (version, config, expected) in [
        ("21.2.0", CONFIG, vec![]),
        ("22.0.0", CONFIG, vec!["2345 count"]),
        (
            "22.0.0",
            "{\"angularCompilerOptions\": { \"strictTemplates\": false }, \"compilerOptions\": { \"strict\": true } }",
            vec![],
        ),
    ] {
        let package = format!("{{ \"name\": \"@angular/core\", \"version\": \"{version}\" }}");
        let project = Project::new(&[
            ("node_modules/@angular/core/index.d.ts", DECLARATIONS),
            ("node_modules/@angular/core/package.json", &package),
            ("node_modules/ui/index.d.ts", UI_PACKAGE),
            ("tsconfig.json", config),
            (TEMPLATE, "/*|*/<ui-panel [title]=\"count\" />\n"),
            (COMPONENT.0, &component),
        ]);
        assert_eq!(errors(project), expected, "{version} {config}");
    }
}

#[test]
fn names_of_packages() {
    for (template, expected) in [
        ("<ui-/*|*/panel />", "node_modules/ui/index.d.ts:2:Panel"),
        ("<ui-panel [ti/*|*/tle]=\"''\" />", "node_modules/ui/index.d.ts:3:title"),
    ] {
        let project = packaged(template, CONFIG);
        let response: lsproto::DefinitionResponse =
            project.typed(Method::TEXT_DOCUMENT_DEFINITION, "");
        assert_eq!(project.show(response.locations), [expected], "{template}");
        project.close();
    }
}

#[test]
fn nested_pipes() {
    let strict =
        CONFIG.replacen('{', "{\"angularCompilerOptions\": { \"strictTemplates\": true }, ", 1);
    for (template, expected) in [
        // Right: every place an expression can be in.
        (
            "{{ { a: 'a' | shout, b: ['a' | shout: count] } }}{{ count ? ('a' | shout) : '' }}
             {{ find() ?? [created | date][0] }}{{ map['a' | shout].length }}{{ `a|b ${'a' | shout} |` }}
             {{ 'a|b'.length }}{{ [user?.name || 'a' | shout, 'it\\'s |' | shout] }}",
            vec![],
        ),
        // Wrong: the value, an argument and what comes out.
        (
            "{{ { a: count | shout } }}{{ ['a' | shout: 'b'] }}{{ [{ a: ('a' | shout).nope }] }}",
            vec!["2339 nope", "2345 'b'", "2345 count"],
        ),
        (
            "{{ find() ? (count | shout) : [created | date | shout] }}{{ `${count | shout}` }}",
            vec!["2345 count", "2345 count", "2345 created | date"],
        ),
        (
            "{{ map[count | shout] }}{{ [count || 'a' | shout] }}{{ [created | date: [count | shout].join()] }}",
            vec!["2345 count", "2345 count", "2345 count || 'a'"],
        ),
        // A pipe belongs to one side of a condition.
        (
            "{{ count ? count : 'a' | shout }}{{ count ? 'a' : count | shout }}{{ 'a' | shout: count ? 1 : 'b' }}",
            vec!["2345 count", "2345 count ? 1 : 'b'"],
        ),
        // What follows a pipe is still read as an expression of a template.
        (
            "{{ { a: 'a' | shout, default: count, b: delete.nope } }}{{ ['a' | shout, delete.nope] }}",
            vec!["2339 nope", "2339 nope"],
        ),
        (
            "<app-card [title]=\"[count | shout][0]\" /><p title=\"{{ [count | shout] }}\"></p>",
            vec!["2345 count", "2345 count"],
        ),
        ("<app-card [title]=\"count ? ('a' | shout) : count\" />", vec!["2345 count ? ('a' | shout) : count"]),
        (
            "@let a = { b: count | shout }; {{ a.b.nope }}@if ([count | shout]; as c) { {{ c.nope }} }
             @for (d of [count | shout]; track d.nope) { {{ d.nope }} }@switch ([count | shout].length) { @case ([count | shout].nope) { } }",
            vec![
                "2339 nope", "2339 nope", "2339 nope", "2339 nope", "2339 nope", "2345 count", "2345 count",
                "2345 count", "2345 count", "2345 count",
            ],
        ),
        (
            "<p *ngIf=\"{ a: user$ | async } as b\">{{ b.a.name }}{{ b.a?.name }}{{ b.nope }}</p>
             <p *ngFor=\"let c of [count | shout]; trackBy: [count | shout].nope\">{{ c.nope }}</p>
             <p *ngFor=\"let c of users | shout, let i = index\">{{ i.nope }}</p>",
            vec![
                "18047 b.a",
                "2339 nope",
                "2339 nope",
                "2339 nope",
                "2339 nope",
                "2345 count",
                "2345 count",
                "2345 users",
            ],
        ),
        // Angular has no pipes in handlers and in `track`.
        (
            "<p (click)=\"count = [count | shout].length\"></p>@for (c of users; track [c.id | shout]) { }",
            vec!["2339 shout", "2339 shout"],
        ),
        ("{{ [...users | shout, ...['a' | shout]] }}", vec!["2345 users"]),
        (
            "<p *ngIf=\"user?.name === 'O\\'B, C' && nope as a\">{{ a }}</p>
             @if (user?.name?.split('|')?.[0]; as user) { {{ user.length }} }",
            vec!["2339 nope"],
        ),
        // Not a pipe for Angular, either.
        ("{{ [created | date ?? 'a'] }}{{ [(created | date) ?? 'a'] }}", vec!["2339 date", "2362 created", "2869 created | date"]),
        // The name of a condition is not what the condition is about.
        (
            "@if (!user && (user$ | async); as user) { <p (click)=\"select(user)\">{{ user.id }}</p> }
             <p *ngIf=\"!user && (user$ | async) as user\" (click)=\"count = user.id\"></p>
             @if (!user && (user$ | async)) { @for (user of users; track user) { <p (click)=\"count = user.id\"></p> } }
             @if (user || (user$ | async)) { } @else if (user$ | async; as user) { <p (click)=\"count = user.id\"></p> }
             <p *ngIf=\"user$ | async else a\"></p>{{ created | date // a time }}
             {{ [created | date // a time
             ] }}
             <p *ngIf=\"user as user, else a\">{{ user?.id }}</p><ng-template #a></ng-template>
             <p *ngIf=\"`${user?.name ?? `a, ${count}`}` | shout as b\">{{ b.length }}</p>",
            vec![],
        ),
        // A handler runs only where the conditions around it hold, those with pipes or a `|` in a string, too.
        (
            "@if (user && map['a|b']) { <p (click)=\"select(user)\"></p> }
             @if (user && (user$ | async)) { <p (click)=\"select(user)\"></p> }
             @if (!user || ('a' | shout)) { } @else { <p (click)=\"select(user)\"></p> }
             <p *ngIf=\"user && [user$ | async]\" (click)=\"select(user)\"></p>",
            vec![],
        ),
        // A pipe that is not known returns `any`, and so does a generic one after it.
        (
            "<app-card [title]=\"created | missing | async\" />{{ (created | missing | async).nope }}
             @for (a of created | missing | keyvalue; track a) { {{ a.key.nope }} }
             <p *ngFor=\"let a of created | missing | slice: 0 : 1\">{{ a.nope }}</p>
             {{ [created | missing | slice: 0 : 1 | async][0].nope }}",
            vec![],
        ),
        (
            "{{ (user$ | async)?.nope }}{{ (users | slice: 0)[0].nope }}{{ [count | async] }}{{ [users | slice: 'a'] }}",
            vec!["2339 nope", "2339 nope", "2345 'a'", "2345 count"],
        ),
        // Here Angular says `unknown`, too.
        ("{{ (loose | async).nope }}{{ (user$ | shout | async).nope }}", vec!["2345 user$", "2345 user$ | shout", "2571 (loose | async)", "2571 (user$ | shout | async)"]),
        // The same name in another block, or in a string, is not that of the condition.
        (
            "@if (user && (user$ | async)) {
               @for (user of users; track user.id) { {{ user.id }} }<p *ngFor=\"let user of users\"></p>
               @if (find(); as user) { {{ user.id }} }<ng-template let-user></ng-template><ng-template><p #user></p></ng-template>
               {{ 'const user = 1' }}<p (click)=\"select(user)\"></p>
             }",
            vec![],
        ),
    ] {
        let source = format!("/*|*/{template}\n");
        let mut found = errors(declared(&source, CLASS, CARD, &strict));
        found.sort();
        assert_eq!(found, expected, "{template}");
    }
}

#[test]
fn pipes_without_strict_templates() {
    // Pipes return `any` then. The rest is checked as before.
    let template = "{{ [created | date | shout, 'a' | twice] }}{{ find().id }}{{ map['a|b'].nope }}
        <p (click)=\"select('a|b')\"></p>";
    for (is_strict, expected) in [
        (false, vec!["2345 'a|b'", "2531 find()", "2339 nope"]),
        (
            true,
            vec![
                "2345 'a|b'",
                "2345 created | date",
                "2531 find()",
                "2339 nope",
                "2554 'a' | twice",
            ],
        ),
    ] {
        let option =
            format!("{{\"angularCompilerOptions\": {{ \"strictTemplates\": {is_strict} }}, ");
        let config = CONFIG.replacen('{', &option, 1);
        let mut found = errors(declared(&format!("/*|*/{template}\n"), CLASS, CARD, &config));
        let mut expected = expected;
        found.sort();
        expected.sort_unstable();
        assert_eq!(found, expected, "{is_strict}");
    }
    // A problem of what a pipe is in, not of the pipe.
    let class = CLASS.replace(
        "  find()",
        "  takes(value: string) { return value }
  takesNumber(value: number) { return value }
  two(a: string, b: string) { return a + b }
  find()",
    );
    for (template, expected) in [
        ("{{ select(user!, (created | date)) }}", "2554 (created | date)"),
        ("{{ find(('a' | shout)) }}", "2554 ('a' | shout)"),
        ("{{ find('a' | shout) }}", "2554 'a' | shout"),
        (
            "{{ takes(takesNumber(['a' | shout].length)) }}",
            "2345 takesNumber(['a' | shout].length)",
        ),
        ("{{ two('a', 'a', ['a' | shout]) }}", "2554 ['a' | shout]"),
        ("{{ takes(select((user$ | async)!)) }}", "2345 select((user$ | async)!)"),
        ("@let z = find(('a' | shout)); {{ z }}", "2554 ('a' | shout)"),
    ] {
        for is_strict in [false, true] {
            let option =
                format!("{{\"angularCompilerOptions\": {{ \"strictTemplates\": {is_strict} }}, ");
            let config = CONFIG.replacen('{', &option, 1);
            let found = errors(declared(&format!("/*|*/{template}\n"), &class, CARD, &config));
            assert_eq!(found, [expected], "{is_strict} {template}");
        }
    }
}

#[test]
fn names_in_nested_pipes() {
    let template = "{{ [created | date: ('a' | shout: count)] }}\n";
    let project = declared(&template.replace("da", "d/*|*/a"), CLASS, CARD, CONFIG);
    let hover: lsproto::Hover = project.typed(Method::TEXT_DOCUMENT_HOVER, "");
    assert!(format!("{hover:?}").contains("format?: string"), "{hover:?}");
    project.close();
    for (name, expected) in [
        ("created", "user-list.component.ts:9:created"),
        ("count", "user-list.component.ts:10:count"),
    ] {
        let marked = template.replace(name, &format!("/*|*/{name}"));
        let project = declared(&marked, CLASS, CARD, CONFIG);
        let response: lsproto::DefinitionResponse =
            project.typed(Method::TEXT_DOCUMENT_DEFINITION, "");
        assert_eq!(project.show(response.locations), [expected], "{marked}");
        let prepared: lsproto::PrepareRenamePlaceholder =
            project.typed(Method::TEXT_DOCUMENT_PREPARE_RENAME, "");
        assert_eq!(prepared.placeholder, name, "{marked}");
        let edit: lsproto::WorkspaceEdit =
            project.typed(Method::TEXT_DOCUMENT_RENAME, r#","newName":"total""#);
        assert_eq!(
            project.apply(edit),
            [
                (TEMPLATE.to_string(), template.replace(name, "total")),
                (COMPONENT.0.to_string(), CLASS.replace(&format!("{name} ="), "total =")),
            ]
        );
        project.close();
    }
}

#[test]
fn names_of_other_components() {
    let template = "<app-card [title]=\"''\" (picked)=\"count = 1\" />{{ '' | shout }}\n";
    for (marked, expected) in [
        (template.replace("[title", "[ti/*|*/tle"), "card.ts:4:title"),
        (template.replace("(picked", "(pi/*|*/cked"), "card.ts:9:picked"),
        // The other way to write it. What follows `on-` can be any character, also while it is typed.
        (template.replace("(picked)", "on-é=\"count\" on-pi/*|*/cked"), "card.ts:9:picked"),
        (template.replace("app-card", "app-/*|*/card"), "card.ts:3:Card"),
    ] {
        let project = declared(&marked, CLASS, CARD, CONFIG);
        let response: lsproto::DefinitionResponse =
            project.typed(Method::TEXT_DOCUMENT_DEFINITION, "");
        assert_eq!(project.show(response.locations), [expected], "{marked}");
        project.close();
    }
    let marked = CARD.replace("title = ''", "ti/*|*/tle = ''");
    let project = declared(template, CLASS, &marked, CONFIG);
    let edit: lsproto::WorkspaceEdit =
        project.typed(Method::TEXT_DOCUMENT_RENAME, r#","newName":"label""#);
    assert_eq!(
        project.apply(edit),
        [
            ("card.ts".to_string(), CARD.replace("title = ''", "label = ''")),
            (TEMPLATE.to_string(), template.replace("[title]", "[label]")),
        ]
    );
    project.close();
    // The class is still a class for the module itself.
    let marked = CARD.replace("class Card", "class Ca/*|*/rd");
    let project = declared(template, CLASS, &marked, CONFIG);
    let hover: lsproto::Hover = project.typed(Method::TEXT_DOCUMENT_HOVER, "");
    assert!(format!("{hover:?}").contains("class Card"), "{hover:?}");
    project.close();
}

const LIBRARY: &str = "export declare class NgClass { set ngClass(value: any); static ɵdir: i0.ɵɵDirectiveDeclaration<NgClass, \"[ngClass]\", never, { \"ngClass\": { \"alias\": \"ngClass\"; \"required\": false; }; }, {}, never, never, true, never>; }
export declare class UpperCasePipe { transform(value: string): string; static ɵpipe: i0.ɵɵPipeDeclaration<UpperCasePipe, \"uppercase\", true>; }
";
const PACKAGE: &str = r#"{ "dependencies": { "@angular/core": "1", "@angular/common": "1" } }"#;
const VERSION: &str = r#"{ "name": "@angular/core", "version": "21.0.0" }"#;

/// Two components in a file; the second uses the first. The template of the second is `page.html` or in the file.
pub fn pages(template: &str) -> String {
    format!(
        "import {{ Component }} from '@angular/core'
import {{ NgClass, UpperCasePipe }} from '@angular/common'
@Component({{ selector: 'app-row', template: `<i class=\"own\"></i>`, styles: `.own {{ color: red }}` }})
export class Row {{ size = 1 }}
@Component({{ selector: 'app-page', imports: [Row, NgClass, UpperCasePipe], {template} }})
export default class Page {{ count = 1 }}
"
    )
}

pub fn page_project(files: &[(&str, &str)]) -> Project {
    let mut all = vec![
        ("node_modules/@angular/core/index.d.ts", CORE),
        ("node_modules/@angular/core/package.json", VERSION),
        ("node_modules/@angular/common/index.d.ts", LIBRARY),
        (
            "node_modules/@angular/common/package.json",
            r#"{ "name": "@angular/common", "types": "index.d.ts", "peerDependencies": { "@angular/core": "21" } }"#,
        ),
        ("package.json", PACKAGE),
        ("tsconfig.json", CONFIG),
    ];
    all.extend_from_slice(files);
    Project::new(&all)
}

#[test]
fn inline_templates_are_markup() {
    let labels = |template: &str| {
        let project = page_project(&[("page.ts", &pages(&format!("template: `{template}`")))]);
        let response: lsproto::CompletionResponse =
            project.typed(Method::TEXT_DOCUMENT_COMPLETION, "");
        project.close();
        let items = response.list.map(|list| list.items).or(response.items).unwrap_or_default();
        items.into_iter().map(|item| item.label).collect::<Vec<_>>()
    };
    for (template, expected) in [
        ("</*|*/", "app-row"),
        ("<p /*|*/></p>", "[ngClass]"),
        ("<p [/*|*/]></p>", "[textContent]"),
        ("@/*|*/", "@for"),
        ("<input type=\"/*|*/\">", "checkbox"),
        ("{{ count | /*|*/ }}", "uppercase"),
        ("{{ /*|*/ }}", "true"),
    ] {
        let found = labels(template);
        assert!(found.iter().any(|label| label == expected), "{template}: {found:?}");
        assert!(!found.iter().any(|label| label.starts_with("__VLS")), "{template}: {found:?}");
    }
    let project =
        page_project(&[("page.ts", &pages("template: `@fo/*|*/r (a of [1]; track a) {}`"))]);
    let hover: lsproto::Hover = project.typed(Method::TEXT_DOCUMENT_HOVER, "");
    assert!(hover.contents.markup_content.is_some());
    project.close();
}

#[test]
fn default_exported_components_have_types() {
    for (files, expected) in [
        (vec![("page.ts", pages("template: `{{ count.nope }}/*|*/`"))], "2339 nope"),
        (
            vec![
                ("page.html", "{{ count.nope }}/*|*/".to_string()),
                ("page.ts", pages("templateUrl: './page.html'")),
            ],
            "2339 nope",
        ),
    ] {
        let files: Vec<(&str, &str)> = files.iter().map(|(path, text)| (*path, &**text)).collect();
        assert_eq!(errors(page_project(&files)), [expected]);
    }
}

#[test]
fn pipes_have_to_be_imported() {
    for (template, imports, expected) in [
        ("{{ 'a' | uppercase }}/*|*/", "UpperCasePipe] ", vec![]),
        ("{{ 'a' | uppercase }}/*|*/", "NgClass]", vec!["8004 uppercase"]),
        ("<p [title]=\"'a|b' | nope\"></p>/*|*/", "NgClass]", vec!["8004 nope"]),
        // What cannot be found can have it.
        ("{{ 'a' | nope }}/*|*/", "Unknown]", vec![]),
        ("{{ 'a' | uppercase }}/*|*/", "...SHARED]", vec![]),
        ("{{ 'a' | uppercase }}/*|*/", "/* text */ UpperCasePipe]", vec![]),
        ("{{ 'a' | uppercase }}/*|*/", "...[UpperCasePipe]]", vec![]),
    ] {
        let source = pages(&format!("template: `{template}`"))
            .replace("Row, NgClass, UpperCasePipe]", &format!("Row, {imports}"));
        let mut found = errors(page_project(&[("page.ts", &source)]));
        found.retain(|error| error.starts_with("8004"));
        assert_eq!(found, expected, "{template} {imports}");
    }
    // Either module can be the one that is imported.
    let source =
        pages("template: `{{ 'a' | uppercase }}/*|*/`").replace("UpperCasePipe]", "Shared]");
    let module = |exports: &str| {
        format!(
            "import {{ NgModule }} from '@angular/core'\n@NgModule({{ exports: [{exports}] }})\nexport class Shared {{}}\n"
        )
    };
    for [first, second] in [["UpperCasePipe", "NgClass"], ["NgClass", "UpperCasePipe"]] {
        let files = [("a.ts", &*module(first)), ("b.ts", &*module(second)), ("page.ts", &*source)];
        let mut found = errors(page_project(&files));
        found.retain(|error| error.starts_with("8004"));
        assert!(found.is_empty(), "{first} {second}: {found:?}");
    }
}

#[test]
fn definitions_and_references_of_what_templates_use() {
    let page = pages("templateUrl: './page.html'");
    for (template, expected) in [
        ("<p [ng/*|*/Class]=\"1\"></p>", "node_modules/@angular/common/index.d.ts:1:NgClass"),
        ("{{ 'a' | upper/*|*/case }}", "node_modules/@angular/common/index.d.ts:2:UpperCasePipe"),
        ("<app-/*|*/row />", "page.ts:4:Row"),
    ] {
        let project = page_project(&[("page.html", template), ("page.ts", &page)]);
        let response: lsproto::DefinitionResponse =
            project.typed(Method::TEXT_DOCUMENT_DEFINITION, "");
        assert_eq!(project.show(response.locations), [expected], "{template}");
        project.close();
    }
    let marked = page.replace("class Row", "class R/*|*/ow");
    for files in [
        [("page.html", "<app-row />"), ("page.ts", &*marked)],
        [("page.html", "<app-/*|*/row />"), ("page.ts", &*page)],
    ] {
        let project = page_project(&files);
        let response: lsproto::ReferencesResponse = project
            .typed(Method::TEXT_DOCUMENT_REFERENCES, r#","context":{"includeDeclaration":true}"#);
        let mut found = project.show(response.locations);
        found.sort();
        assert_eq!(found, ["page.html:1:app-row", "page.ts:4:Row", "page.ts:5:Row"]);
        project.close();
    }
}

#[test]
fn outline_of_control_flow() {
    let template = "/*|*/@for (user of users; track user) { <p #field>{{ user }}</p> } @empty { <i></i> }\n@let total = 1;";
    let project =
        page_project(&[("page.html", template), ("page.ts", &pages("templateUrl: './page.html'"))]);
    let response: lsproto::DocumentSymbolResponse =
        project.typed(Method::TEXT_DOCUMENT_DOCUMENT_SYMBOL, "");
    project.close();
    let mut names = Vec::new();
    let mut rest = response.document_symbols.unwrap_or_default();
    rest.reverse();
    while let Some(symbol) = rest.pop() {
        names.push(symbol.name);
        rest.extend(symbol.children.into_iter().flatten().rev());
    }
    names.extend(response.symbol_informations.into_iter().flatten().map(|symbol| symbol.name));
    assert_eq!(
        names,
        ["@for (user of users)", "let user", "p", "#field", "@empty", "i", "@let total"]
    );
}
