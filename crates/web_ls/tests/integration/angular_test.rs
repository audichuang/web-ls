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
            vec!["2739 $event", "2322 count", "2339 nope"],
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

const STRUCTURAL: &str = "import { Directive, Input, input } from '@angular/core'
interface Context<T> { $implicit: T; appLet: T; index: number }
@Directive({ selector: '[appLet]' })
export class Let<T> {
  private seen = false
  @Input() set appLet(value: T) {}
  @Input() appLetOr?: { other: T }
  static ngTemplateContextGuard<T>(directive: Let<T>, context: unknown): context is Context<T> { return true }
}
@Directive({ selector: '[appEach]' })
export class Each<T> {
  @Input('appEachOf') items: T[] | null = null
  @Input() appEachBy: unknown
  static ngTemplateContextGuard<T>(directive: Each<T>, context: any): context is { $implicit: T; index: number; appEachOf: T[] } { return true }
}
@Directive({ selector: '[appSignal]' })
export class Signal<T extends { id: number }> {
  appSignal = input.required<T>()
  static ngTemplateContextGuard<T extends { id: number }>(directive: Signal<T>, context: any): context is { appSignal: T } { return true }
}
@Directive({ selector: '[appPlain]' })
export class Plain {
  static ngTemplateContextGuard(directive: Plain, context: any): context is { $implicit: string } { return true }
}
@Directive({ selector: '[appVar]' })
export class Var { @Input() appVar: any }
@Directive({ selector: '[appDerived]' })
export class Derived<T> extends Var {
  static ngTemplateContextGuard<T>(directive: Derived<T>, context: any): context is { $implicit: T } { return true }
}
@Directive({ selector: '[appWhen]' })
export class When { @Input() appWhen: unknown; static ngTemplateGuard_appWhen: 'binding' }
@Directive({ selector: '[appIs]' })
export class Is<T> {
  @Input() appIs: T | null = null
  static ngTemplateGuard_appIs<T>(directive: Is<T>, value: T | null): value is T { return true }
}
@Directive({ selector: '[appShow]' })
export class Show<T> {
  @Input() appShow!: T
  @Input({ transform: (value: unknown) => !!value }) appShowFlag = false
  static ngTemplateContextGuard<T>(directive: Show<T>, context: unknown): context is { appShow: T } { return true }
}
@Directive({ selector: '[appCells]' })
export class Cells<T> {
  static ngTemplateContextGuard<T>(directive: Cells<T>, context: unknown): context is { $implicit: T } { return true }
}
@Directive({ selector: '[appKind]' })
export class KindOf<T extends string> {
  @Input() appKind!: T
  static ngTemplateContextGuard<T extends string>(directive: KindOf<T>, context: unknown): context is { $implicit: T } { return true }
}
@Directive({ selector: '[appCell]' })
export class Cell<T = { name: string }> {
  static ngTemplateContextGuard<T>(directive: Cell<T>, context: unknown): context is { $implicit: T } { return true }
}
";

#[test]
fn variables_of_structural_directives() {
    let strict =
        CONFIG.replacen('{', "{\"angularCompilerOptions\": { \"strictTemplates\": true }, ", 1);
    for (template, expected) in [
        // Each way to declare one, with and without separators.
        (
            "<p *appLet=\"user as u\">{{ u?.id }}{{ u?.nope }}{{ u.id }}</p>
             <p *appLet=\"users[0]; let u; let i = index\">{{ u.id }}{{ u.nope }}{{ i.nope }}</p>
             <p *appLet=\"user$ | async as u let i=index\">{{ u?.id }}{{ u?.nope }}{{ i.nope }}</p>
             <p *appLet=\"count, index as i\">{{ i.nope }}</p>",
            vec![
                "18047 u", "2339 nope", "2339 nope", "2339 nope", "2339 nope", "2339 nope", "2339 nope",
            ],
        ),
        (
            "<p *appEach=\"let u of users as all; let i = index; by: track\">{{ u.nope }}{{ all.nope }}{{ i.nope }}</p>
             <p *appEach=\"let u of users by: nope\" (click)=\"select(u); select(count)\"></p>",
            vec!["2339 nope", "2339 nope", "2339 nope", "2339 nope", "2345 count"],
        ),
        (
            "<p *appSignal=\"users[0] as u\">{{ u.name }}{{ u.nope }}</p><p *appPlain=\"let a\">{{ a.length }}{{ a.nope }}</p>",
            vec!["2339 nope", "2339 nope"],
        ),
        // No such member of the context.
        ("<p *appLet=\"count; let i = nope\">{{ i }}</p>", vec!["2339 nope"]),
        // Directives that do not say what the variables are, or that are not known.
        (
            "<p *appVar=\"count as c; let d\">{{ c.any }}{{ d.any }}{{ nope }}</p><p *appVar=\"nope as c\">{{ c.any }}</p>
             <p *cdkVirtualFor=\"let row of users; let i = index; trackBy: track\">{{ row.any }}{{ i.any }}</p>
             <p *cdkVirtualFor=\"let row of nope as rows; templateCacheSize: 0\">{{ rows.any }}</p>
             <p *appDerived=\"let d\">{{ d.any }}</p><p *appCell=\"let e\">{{ e.name }}</p>",
            vec!["2339 nope", "2339 nope", "2339 nope"],
        ),
        // Without a value it is an empty string.
        ("<p *appLet=\"let d\">{{ d.length }}{{ d.nope }}</p><p *appLet=\"\"></p>", vec!["2339 nope"]),
        // What the context does not have, and an input with a transform.
        (
            "<p *appShow=\"count as a; flag: true; let b\">{{ a.nope }}{{ b }}</p><p *appEach=\"let c of users; by: track as d\"></p>",
            vec!["2339 b", "2339 d", "2339 nope"],
        ),
        // Still being written.
        ("<p *appLet=\"user.\"></p><p *ngIf=\"user?.\"></p><p *appLet=\"find(user.)\"></p>", vec!["1003 ", "1003 ", "1003 )", "2531 user", "2531 user", "2554 user."]),
        // Without the name of the variable.
        ("<p *ngIf=\"user as\"></p><p *ngFor=\"let a of users; index as\"></p>", vec!["1003 ", "1003 "]),
        // Without the end of the value.
        ("<p *appLet=\"find(user ?? )\"></p>", vec!["1109 )", "2554 user ??"]),
        // A type parameter that no input is about, and one that is for strings.
        (
            "<p *appCells=\"let a\">{{ a.name }}</p><p *appKind=\"'a'; let b\">{{ b === 'c' }}</p><p *appLet=\"'a' as c\">{{ c === 'b' }}</p>",
            vec!["2367 b === 'c'"],
        ),
        // A regular expression is a part of the value.
        ("<p *ngIf=\"/[/,]\\/;/gi.test(hidden)\">{{ nope }}</p><p *appLet=\"count / 2 as a\">{{ a.nope }}</p>", vec!["2339 nope", "2339 nope"]),
        // Members with the names of operators, and two names for an item.
        (
            "<p *appLet=\"{ in: count }.in as a\">{{ a.nope }}</p><p *ngFor=\"let a of users; let b\">{{ b.id }}{{ b.nope }}</p>",
            vec!["2339 nope", "2339 nope"],
        ),
        // Only in the element. A name can be that of a member, which the value is still about.
        ("<p *appLet=\"count as c\"></p>{{ c }}", vec!["2339 c"]),
        (
            "<p *appLet=\"user as user\">{{ user?.nope }}</p><p *appLet=\"count as user\">{{ user.nope }}</p>",
            vec!["2339 nope", "2339 nope"],
        ),
        // Where the directive shows its template something is known about its inputs, but not after it.
        (
            "<p *appWhen=\"user !== null\" (click)=\"select(user)\">{{ user.id }}</p>{{ user.id }}",
            vec!["2531 user"],
        ),
        (
            "<p *appIs=\"user\" (click)=\"select(user)\">{{ user.id }}</p>{{ user.id }}",
            vec!["2531 user"],
        ),
        ("<p *appVar=\"user\" (click)=\"select(user)\"></p>", vec!["2345 user"]),
        // Expressions as Angular reads them.
        (
            "<p *appLet=\"count in map ? user!.id : count !== 1 as a; let b\">{{ a.nope }}{{ b.nope }}</p>
             <p *appLet=\"{ as: count, let: 'a; let b' } as a\">{{ a.as }}{{ a.let.length }}</p>",
            vec!["2339 nope", "2339 nope"],
        ),
        (
            "<p *ngFor=\"let u of users | twice as all; index as i\">{{ all.nope }}{{ u.length }}{{ i.nope }}</p>
             <p *ngFor=\"let u of users as all let i = index trackBy: track\">{{ all.length }}{{ all.nope }}{{ u.nope }}{{ i.nope }}</p>
             <p *ngIf=\"user as u else a\">{{ u.id }}{{ u.nope }}</p><p *ngIf=\"user; let u; then: nope\">{{ u.nope }}</p>",
            vec![
                "2339 nope", "2339 nope", "2339 nope", "2339 nope", "2339 nope", "2339 nope",
                "2339 nope", "2339 nope", "2554 users | twice",
            ],
        ),
    ] {
        let source = format!("/*|*/{template}<ng-template #a></ng-template>\n");
        let card = format!("{CARD}{}", STRUCTURAL.split_once('\n').unwrap().1);
        let mut found = errors(declared(&source, CLASS, &card, &strict));
        found.sort();
        assert_eq!(found, expected, "{template}");
    }
}

#[test]
fn structural_directives_without_strict_templates() {
    // The variables have the type `any` then, and with them what is made of them.
    let template = "<p *appLet=\"user as u; let i = index; let j = nope\">{{ u.nope }}{{ i.nope }}{{ [u.name | shout].nope }}{{ count.nope }}
        @let a = u; {{ a.nope }}@if (a; as b) { {{ b.nope }} }@for (c of [u]; track c.nope) { {{ c.nope }} }
        <b *ngIf=\"u as d\">{{ d.nope }}</b><b *ngFor=\"let e of [u] as f\" (click)=\"select(e.nope)\">{{ f.nope }}</b></p>
        @let u = count; {{ u.nope }}
        <p *appLet=\"user as u\">{{ u.nope + count.nope }}{{ select(count.nope, u.nope(1)) }}</p>";
    let card = format!("{CARD}{}", STRUCTURAL.split_once('\n').unwrap().1);
    let nopes = |count| vec!["2339 nope"; count];
    for (is_strict, expected) in [(false, nopes(4)), (true, nopes(17))] {
        let option =
            format!("{{\"angularCompilerOptions\": {{ \"strictTemplates\": {is_strict} }}, ");
        let config = CONFIG.replacen('{', &option, 1);
        let mut found = errors(declared(&format!("/*|*/{template}\n"), CLASS, &card, &config));
        found.retain(|error| error.ends_with(" nope"));
        assert_eq!(found, expected, "{is_strict}");
        let class = inline(&format!("/*|*/{template}"));
        let mut found = errors(Project::new(&[
            ("node_modules/@angular/core/index.d.ts", DECLARATIONS),
            ("node_modules/@angular/common/index.d.ts", COMMON),
            ("tsconfig.json", &config),
            ("users.ts", &class),
            ("card.ts", &card),
        ]));
        found.retain(|error| error.ends_with(" nope"));
        assert_eq!(found, expected, "{is_strict}");
    }
}

#[test]
fn calls_without_strict_templates() {
    // The parameters of a method of an `any` are not known, but a variable is still not to be changed.
    let template = "<p *appLet=\"count as a\" (click)=\"a = 1\">{{ a.toFixed('2') }}{{ select(count) }}</p>
        <p *appLet=\"hidden as b\" (click)=\"count = b; count = hidden\">{{ b.indexOf('(', '1') }}{{ takes(b, count) }}</p>
        <p *ngIf=\"hidden; let c; let e = ngIf\">{{ c.nope }}{{ e.nope }}</p>
        <p *ngFor=\"let u of users; let d; let f = ngForOf\">{{ d.nope }}{{ f.nope }}</p>
        <p *appLet=\"hidden as b\" (click)=\"count += b\">{{ takes(b.) }}</p>";
    let class = CLASS.replace("count = 1", "count = 1; takes(a: any, b: string) {}");
    let card = format!("{CARD}{}", STRUCTURAL.split_once('\n').unwrap().1);
    let real = ["1003 )", "2322 count", "2345 count", "2345 count", "2554 takes", "2588 a"];
    let of_types = [
        "2322 count",
        "2322 count",
        "2339 nope",
        "2339 nope",
        "2339 nope",
        "2339 nope",
        "2345 '1'",
        "2345 '2'",
    ];
    for is_strict in [false, true] {
        let option =
            format!("{{\"angularCompilerOptions\": {{ \"strictTemplates\": {is_strict} }}, ");
        let config = CONFIG.replacen('{', &option, 1);
        let mut found = errors(declared(&format!("/*|*/{template}\n"), &class, &card, &config));
        found.sort();
        let mut expected = real.to_vec();
        expected.extend(if is_strict { &of_types[..] } else { &[] });
        expected.sort_unstable();
        assert_eq!(found, expected, "{is_strict}");
    }
}

#[test]
fn target_of_events() {
    let template = "<input (keyup)=\"count = $event.target.value; count = $event.target.nope; count = $event.key.nope\">
        <p (click)=\"$event.target.value\"></p><input (document:click)=\"$event.target.value\">";
    let source = format!("/*|*/{template}\n");
    // Angular knows it since 20.2.
    let core = format!(
        "{DECLARATIONS}export declare function ɵassertType<T>(value: unknown): asserts value is T\n"
    );
    let strict =
        CONFIG.replacen('{', "{\"angularCompilerOptions\": { \"strictTemplates\": true }, ", 1);
    let run = |core: &str| {
        let mut found = errors(Project::new(&[
            ("node_modules/@angular/core/index.d.ts", core),
            ("node_modules/@angular/common/index.d.ts", COMMON),
            ("tsconfig.json", &strict),
            (TEMPLATE, &source),
            COMPONENT,
        ]));
        found.sort();
        found
    };
    let of_others = ["18047 $event.target", "18047 $event.target", "2339 value", "2339 value"];
    let mut expected = vec!["2322 count", "2339 nope", "2339 nope"];
    expected.extend(of_others);
    expected.sort_unstable();
    assert_eq!(run(&core), expected);
    let mut expected = vec!["2339 nope", "2339 nope", "2339 value"];
    expected.extend(of_others);
    expected.extend(["18047 $event.target", "18047 $event.target"]);
    expected.sort_unstable();
    assert_eq!(run(DECLARATIONS), expected);
}

#[test]
fn casts_to_any() {
    let found = errors(project(&[
        (
            TEMPLATE,
            "/*|*/{{ $any(count).nope }}{{ [$any(user).a, $any(nope)] }}<p (click)=\"select($any(count))\"></p>\n",
        ),
        COMPONENT,
    ]));
    assert_eq!(found, ["2339 nope"]);
}

#[test]
fn safe_navigation_migration() {
    let template =
        "{{ $safeNavigationMigration(user?.name) }}{{ $safeNavigationMigration(user?.nope) }}
        {{ $safeNavigationMigration(user?.id)?.nope }}";
    let found = errors(project(&[(TEMPLATE, &format!("/*|*/{template}\n")), COMPONENT]));
    assert_eq!(found, ["2339 nope", "2339 nope"]);
}

#[test]
fn names_of_elements() {
    // The first one of a name counts.
    let template = "<input #a><p #a></p><p #b><b #b></b></p>{{ a.value }}{{ a.nope }}
        <p *ngIf=\"count\" #c><input #c><input #d><p #d></p>{{ c.align }}{{ c.nope }}{{ d.value }}</p>";
    let found = errors(project(&[(TEMPLATE, &format!("/*|*/{template}\n")), COMPONENT]));
    assert_eq!(found, ["2339 nope", "2339 nope"]);
    let found =
        errors(project(&[(TEMPLATE, "/*|*/<input #a #a><p #b></p><p #b #b></p>\n"), COMPONENT]));
    assert_eq!(found, ["2451 a", "2451 a", "2451 b", "2451 b"]);
}

#[test]
fn let_inside_elements() {
    // It belongs to the view, not to the element.
    let template = "<p><b>@let a = count; {{ a }}</b></p>{{ a.nope }}<p *ngIf=\"a\">@let b = a; {{ b }}</p>{{ b }}";
    let found = errors(project(&[(TEMPLATE, &format!("/*|*/{template}\n")), COMPONENT]));
    assert_eq!(found, ["2339 nope", "2339 b"]);
}

#[test]
fn generic_components() {
    let class = CLASS.replace(
        "class UserListComponent {",
        "class UserListComponent<T extends User, U> {\n  item!: T; other!: U; take(item: T) {}",
    );
    let template = "{{ item.name }}{{ item.nope }}{{ hidden.length }}{{ secret }}{{ nope }}<p (click)=\"take(item); take(count)\"></p>";
    let mut found =
        errors(project(&[(TEMPLATE, &format!("/*|*/{template}\n")), (COMPONENT.0, &class)]));
    found.sort();
    assert_eq!(found, ["2339 nope", "2339 nope", "2341 secret", "2345 count"]);
}

#[test]
fn names_for_themselves() {
    for (template, expected) in [
        (
            "@if (user; as user) { {{ user.id }}{{ user.nope }}<p (click)=\"select(user)\"></p> }",
            vec!["2339 nope"],
        ),
        (
            "@if (user?.name; as user) { {{ user.length }}{{ user.nope }} }{{ user.id }}",
            vec!["2339 nope", "2531 user"],
        ),
        (
            "@for (users of users; track users.id) { {{ users.id }}{{ users.nope }} }",
            vec!["2339 nope"],
        ),
        (
            "@for (u of users; track track(i, u); let i = $index) { {{ i.nope }} }",
            vec!["2339 nope"],
        ),
        ("@for (u of users; track i.nope; let i = $index) { }", vec!["2339 nope"]),
        (
            "@for (u of users; track n; let i = $index, n = $count) { {{ n }} }",
            vec!["2448 n", "2454 n"],
        ),
    ] {
        let mut found = errors(project(&[(TEMPLATE, &format!("/*|*/{template}\n")), COMPONENT]));
        found.sort();
        assert_eq!(found, expected, "{template}");
    }
}

#[test]
fn reserved_words_as_variables() {
    let template = "<p *ngFor=\"let import of users; let new = index; let public\" (click)=\"select(import); select(new); select(delete)\">{{ import.nope }}{{ [import.id | date, new.nope] }}{{ public.id }}</p>
        @for (package of users; track package.id) { {{ package.nope }}<b *ngIf=\"package.name as class\">{{ class.nope }}</b> }
        @let default = count; {{ default.nope }}<ng-template let-function>{{ function.any }}</ng-template>
        <p *appUnknown=\"count as import\">{{ import.any }}</p>{{ delete.nope }}{{ import }}";
    let mut found = errors(project(&[(TEMPLATE, &format!("/*|*/{template}\n")), COMPONENT]));
    found.sort();
    assert_eq!(
        found,
        [
            "2339 import",
            "2339 nope",
            "2339 nope",
            "2339 nope",
            "2339 nope",
            "2339 nope",
            "2339 nope",
            "2345 new",
            "2739 delete",
        ]
    );
    for template in [
        "@let /*|*/class = count; {{ class.toFixed() }}<p [title]=\"class\"></p>",
        "@let class = count; {{ /*|*/class.toFixed() }}<p [title]=\"class\"></p>",
    ] {
        let project = project(&[(TEMPLATE, template), COMPONENT]);
        let response: lsproto::DefinitionResponse =
            project.typed(Method::TEXT_DOCUMENT_DEFINITION, "");
        assert_eq!(project.show(response.locations), [format!("{TEMPLATE}:1:class")]);
        project.close();
    }
}

#[test]
fn empty_inputs() {
    let template = "<p [id]=\"\" [title]=' '></p>{{ nope }}<p [id]=\"count.\" (click)=\"count.\"></p><p [(id)]=\"\"></p>";
    let found = errors(project(&[(TEMPLATE, &format!("/*|*/{template}\n")), COMPONENT]));
    assert_eq!(found, ["1003 ", "1003 ", "1003 ", "2339 nope"]);
    // It is `undefined`, which not every input takes.
    let strict =
        CONFIG.replacen('{', "{\"angularCompilerOptions\": { \"strictTemplates\": true }, ", 1);
    for (config, expected) in [(CONFIG, vec![]), (&*strict, vec!["2345 "])] {
        let source = "/*|*/<app-card [title]=\"\"/><app-card [title] = '' /><p [id] = ''></p>\n";
        let mut found = errors(declared(source, CLASS, CARD, config));
        found.dedup();
        assert_eq!(found, expected);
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
fn pages(template: &str) -> String {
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

fn page_project(files: &[(&str, &str)]) -> Project {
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
    ] {
        let source = pages(&format!("template: `{template}`"))
            .replace("Row, NgClass, UpperCasePipe]", &format!("Row, {imports}"));
        let mut found = errors(page_project(&[("page.ts", &source)]));
        found.retain(|error| error.starts_with("8004"));
        assert_eq!(found, expected, "{template} {imports}");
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
