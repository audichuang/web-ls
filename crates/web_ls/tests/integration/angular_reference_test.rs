//! What `#name` in a template stands for: the component on the element, whichever way it is selected, the directive with
//! that `exportAs`, the `<ng-template>`, or the element. All expected errors are those of `ngc` 22.4.0-next.2.

use tsrs_lsproto::{self as lsproto, Method};

use crate::harness::{Project, changed_files};
use crate::vue_test::{CONFIG, errors};

const PARTS: &str = "import { Component, Directive, Input, TemplateRef } from '@angular/core'
export interface User { id: number; name: string }
@Component({ selector: 'app-card', template: '', exportAs: 'card, cardTwo' })
export class Card { title = 'a'; private hidden = 1; protected own = 2; open(): void {} @Input() size: any; }
@Component({ selector: 'button[app-button]:not([app-plain]), a[app-button]', template: '' })
export class Button { tone = 'a'; press(): number { return 1 } }
@Component({ selector: '.app-fancy', template: '' })
export class Fancy { fancy = 1 }
@Component({ selector: 'p[appPara].big', template: '' })
export class Para { para = 1 }
@Component({ selector: 'button[app-more]', template: '' })
export class More extends Button { more = 1 }
@Component({ selector: 'app-rows', template: '', exportAs: 'rows' })
export class Rows<T> { @Input() items: T[] = []; @Input() pick: any; data!: T[]; first(): T { return this.items[0] } }
@Component({ selector: 'table[app-table]', template: '', exportAs: 'grid' })
export class Grid<T extends object> { @Input() rows: readonly T[] = []; data!: T[] }
@Directive({ selector: '[appTip]', exportAs: 'tip' })
export class Tip { @Input() appTip: any; show(): string { return '' } }
@Directive({ selector: '[appBox]', exportAs: 'box' })
export class Box<T> { @Input() appBox!: T; value!: T }
@Directive({ exportAs: 'inner' })
export class Inner { inside = 1 }
@Directive({ selector: '[appOuter]', hostDirectives: [Inner] })
export class Outer { out = 1 }
@Directive({ selector: '[appUnless]' })
export class Unless { @Input() appUnless: any }
@Component({ selector: 'app-taker', template: '' })
export class Taker { @Input() card!: Card; @Input() button!: Button; @Input() el!: HTMLElement; @Input() tpl!: TemplateRef<any>; @Input() text!: string }
@Component({ selector: 'app-both', template: '' })
export class Both { one = 1 }
@Component({ selector: '[appSecond]', template: '' })
export class Second { two = 1 }
";
/// In the form that packages have.
const FORMS: &str = r#"import * as i0 from '@angular/core';
export declare class NgForm { value: any; valid: boolean | null; static ɵfac: any; static ɵdir: i0.ɵɵDirectiveDeclaration<NgForm, "form:not([ngNoForm]):not([formGroup]),ng-form,[ngForm]", ["ngForm"], { "options": { "alias": "ngFormOptions"; "required": false; }; }, {}, never, never, true, never>; options: any }
export declare class NgModel { valid: boolean | null; model: any; static ɵdir: i0.ɵɵDirectiveDeclaration<NgModel, "[ngModel]:not([formControlName]):not([formControl])", ["ngModel"], { "model": { "alias": "ngModel"; "required": false; }; }, {}, never, never, true, never>; }
export declare class PkgButton<T = any> { ref: string; value: T; static ɵcmp: i0.ɵɵComponentDeclaration<PkgButton<any>, "button[pkg-button], button[pkgButton]", ["pkgButton", "pkgAnchor"], { "value": { "alias": "value"; "required": false; }; }, {}, never, never, true, never>; }
export declare class PkgTools { pkg(): void; static ɵdir: i0.ɵɵDirectiveDeclaration<PkgTools, "button", ["tools"], {}, {}, never, never, true, never>; }
"#;
const NAMES: &str =
    "Card, Button, Fancy, Para, More, Rows, Grid, Tip, Box, Outer, Unless, Taker, Both, Second";

fn project(options: &str, template: &str, parts: &str) -> Project {
    let page = format!(
        "import {{ Component }} from '@angular/core'
import {{ CommonModule }} from '@angular/common'
import {{ {NAMES}, User }} from './parts'
import {{ NgForm, NgModel, PkgButton }} from './forms'
@Component({{ templateUrl: './page.html', imports: [CommonModule, NgForm, NgModel, PkgButton, {NAMES}] }})
export class Page {{ text = 'x'; n = 1; b = true; users: User[] = []; num(a: number) {{ return a }} }}
"
    );
    project_with(options, template, parts, &page)
}

fn project_with(options: &str, template: &str, parts: &str, page: &str) -> Project {
    let config = format!(r#"{{"angularCompilerOptions": {options}, {}"#, &CONFIG[1..]);
    Project::new(&[
        ("package.json", r#"{"dependencies":{"@angular/core":"22.4.0"}}"#),
        ("node_modules/@angular/core/package.json", r#"{"version":"22.4.0"}"#),
        ("node_modules/@angular/core/index.d.ts", include_str!("angular_core.d.ts")),
        ("node_modules/@angular/common/index.d.ts", include_str!("angular_common.d.ts")),
        ("tsconfig.json", &config),
        ("forms.d.ts", FORMS),
        ("parts.ts", parts),
        ("page.ts", page),
        ("page.html", template),
    ])
}

const STRICT: &str = r#"{"strictTemplates": true}"#;

fn check(cases: &[(&str, &[&str])]) {
    for (template, expected) in cases {
        check_project(project(STRICT, &format!("/*|*/{template}\n"), PARTS), template, expected);
    }
}

fn check_project(project: Project, template: &str, expected: &[&str]) {
    let report: lsproto::RelatedFullDocumentDiagnosticReport =
        project.typed(Method::TEXT_DOCUMENT_DIAGNOSTIC, "");
    for item in &report.items {
        // Hints, too.
        let message = item.message.string.as_deref().unwrap_or_default();
        assert!(!message.contains("__VLS_"), "{template}: {message}");
    }
    let mut found = errors(project);
    found.sort();
    assert_eq!(found, *expected, "{template}");
}

#[test]
fn components_by_selector() {
    check(&[
        (
            "<app-card #c /><p>{{ c.nope }}{{ c.title.nope }}{{ c.own }}{{ c.hidden }}</p>",
            &["2339 nope", "2339 nope", "2341 hidden", "2445 own"],
        ),
        (
            "<button app-button #c></button>{{ c.nope }}{{ c.tone.nope }}{{ c.disabled }}",
            &["2339 disabled", "2339 nope", "2339 nope"],
        ),
        ("<a app-button #c></a>{{ c.press().nope }}", &["2339 nope"]),
        ("<button app-button ref-c></button>{{ c.disabled }}", &["2339 disabled"]),
        // Without the component it is the element.
        ("<button app-button app-plain #c></button>{{ c.disabled }}{{ c.tone }}", &["2339 tone"]),
        ("<p app-button #c></p>{{ c.title }}{{ c.tone }}", &["2339 tone"]),
        ("<p appTip #c></p>{{ c.title.nope }}{{ c.show() }}", &["2339 nope", "2339 show"]),
        (
            "<p class=\"x App-Fancy\" #c></p>{{ c.fancy.nope }}{{ c.title }}",
            &["2339 nope", "2339 title"],
        ),
        (
            "<p appPara class=\"big\" #c></p><p appPara #d></p>{{ c.para.nope }}{{ d.para }}{{ d.title }}",
            &["2339 nope", "2339 para"],
        ),
        (
            "<button app-more #c></button>{{ c.tone.nope }}{{ c.more.nope }}{{ c.disabled }}",
            &["2339 disabled", "2339 nope", "2339 nope"],
        ),
        ("<app-both appTip #c />{{ c.one.nope }}", &["2339 nope"]),
        (
            "<button pkgButton #c></button>{{ c.ref.nope }}{{ c.value.nope }}{{ c.disabled }}",
            &["2339 disabled", "2339 nope"],
        ),
        // SVG has no types in Angular.
        ("<svg #c><circle #d /></svg>{{ c.nope }}{{ d.r }}", &["2339 nope", "2339 r"]),
        (
            "<ng-container #c></ng-container>{{ c.nope }}{{ c.title.nope }}",
            &["2339 nope", "2339 nope"],
        ),
        (
            "<ng-container appSecond #c></ng-container>{{ c.nope }}{{ c.two.nope }}",
            &["2339 nope", "2339 nope"],
        ),
    ]);
}

#[test]
fn directives_by_export() {
    check(&[
        ("<p appTip #c=\"tip\"></p>{{ c.show().nope }}{{ c.title }}", &["2339 nope", "2339 title"]),
        (
            "<app-card #c=\"card\" #d=\"cardTwo\" #e=\"\" />{{ c.nope }}{{ d.nope }}{{ e.nope }}",
            &["2339 nope", "2339 nope", "2339 nope"],
        ),
        // Of a host directive, of packages, and with a selector for plain elements.
        ("<p appOuter #c=\"inner\"></p>{{ c.inside.nope }}", &["2339 nope"]),
        (
            "<form #c=\"ngForm\" #d></form>{{ c.nope }}{{ d.action.nope }}",
            &["2339 nope", "2339 nope"],
        ),
        (
            "<input [ngModel]=\"text\" #c=\"ngModel\" #d>{{ c.valid }}{{ c.nope }}{{ d.value.nope }}",
            &["2339 nope", "2339 nope"],
        ),
        (
            "<button pkg-button [value]=\"n\" #c=\"pkgAnchor\"></button>{{ c.value.nope }}",
            &["2339 nope"],
        ),
        // Nothing on the element has the name.
        (
            "<p appTip #c=\"nothing\"></p>{{ c.nope }}<app-card #d=\"tip\" />{{ d.nope }}",
            &["8003 nothing", "8003 tip"],
        ),
        (
            "<form ngNoForm #c=\"ngForm\"></form><p appTip #d=\" tip \"></p>{{ c.nope }}{{ d.nope }}",
            &["8003  tip ", "8003 ngForm"],
        ),
        (
            "@if (b) { <p #c=\"nothing\"></p> }<p *ngIf=\"b\" #d=\"nothing\"></p><div ngNonBindable><p #e=\"nothing\"></p></div>",
            &["8003 nothing", "8003 nothing"],
        ),
    ]);
}

#[test]
fn templates_and_views() {
    check(&[
        (
            "<ng-template #c></ng-template>{{ c.nope }}{{ c.elementRef.nope }}{{ c.createEmbeddedView(1) }}",
            &["2339 nope", "2339 nope"],
        ),
        (
            "<ng-template [ngIf]=\"b\" #c></ng-template><ng-template appTip #d=\"tip\"></ng-template>{{ c.nope }}{{ d.nope }}",
            &["2339 nope", "2339 nope"],
        ),
        (
            "<button *ngIf=\"b\" app-button #c>{{ c.tone.nope }}{{ c.disabled }}</button>",
            &["2339 disabled", "2339 nope"],
        ),
        (
            "<button *appUnless=\"b\" app-button #c>{{ c.tone.nope }}{{ c.disabled }}</button>",
            &["2339 disabled", "2339 nope"],
        ),
        (
            "@if (b) { <button app-button #c></button>{{ c.disabled }} }@for (u of users; track u.id) { <button app-button #c></button>{{ c.tone.nope }} }",
            &["2339 disabled", "2339 nope"],
        ),
        (
            "<button app-button #c (click)=\"num(c.tone)\"></button><app-card #d (click)=\"d.open(); d.nope()\" />",
            &["2339 nope", "2345 c.tone"],
        ),
        ("<button app-button #class></button>{{ class.disabled }}", &["2339 disabled"]),
        (
            "<app-card #c /><button app-button #d></button><ng-template #e></ng-template><app-taker [card]=\"c\" [button]=\"d\" [tpl]=\"e\" /><app-taker [button]=\"c\" [tpl]=\"d\" />",
            &["2739 c", "2739 d"],
        ),
    ]);
}

#[test]
fn generic_components() {
    check(&[
        (
            "{{ c.data[0].nope }}<app-rows [items]=\"users\" #c />{{ c.first().nope }}{{ c.nope }}",
            &["2339 nope", "2339 nope", "2339 nope"],
        ),
        (
            "<table app-table [rows]=\"users\" #c><tr *ngFor=\"let u of c.data\">{{ u.nope }}{{ u.name.nope }}</tr></table>",
            &["2339 nope", "2339 nope"],
        ),
        ("<app-rows #c />{{ c.data[0].nope }}{{ c.nope }}", &["2339 nope"]),
        (
            "<app-rows [items]=\"users\" #c=\"rows\" [appBox]=\"n\" #d=\"box\" />{{ c.data[0].nope }}{{ d.value.nope }}",
            &["2339 nope", "2339 nope"],
        ),
        (
            "@for (u of users; track u.id) { <app-rows [items]=\"[u]\" #c />{{ c.data[0].nope }} }",
            &["2339 nope"],
        ),
        (
            "<app-rows *ngFor=\"let u of users\" [items]=\"[u]\" #c>{{ c.data[0].nope }}</app-rows>",
            &["2339 nope"],
        ),
        ("@let rows = users;<app-rows [items]=\"rows\" #c />{{ c.data[0].nope }}", &["2339 nope"]),
        // By way of others, in any order.
        (
            "<app-rows [items]=\"d.data\" #c /><app-rows [items]=\"users\" #d />{{ c.data[0].nope }}",
            &["2339 nope"],
        ),
        (
            "<app-card #c /><app-rows [items]=\"[c]\" #d />{{ d.data[0].nope }}<p [appBox]=\"c\" #e=\"box\"></p>{{ e.value.nope }}",
            &["2339 nope", "2339 nope"],
        ),
        // What needs itself is not known.
        (
            "<app-rows [items]=\"users\" [pick]=\"[e, d]\" #c /><app-card #d /><app-rows [items]=\"users\" [pick]=\"c\" #e />{{ c.nope }}{{ e.nope }}",
            &["2339 nope", "2339 nope"],
        ),
        ("<app-rows [items]=\"c.data\" #c />{{ c.data[0].nope }}{{ c.nope }}", &["2339 nope"]),
        (
            "<app-rows [items]=\"d.data\" #c /><app-rows [items]=\"c.data\" #d />{{ c.nope }}{{ d.nope }}",
            &["2339 nope", "2339 nope"],
        ),
        (
            "@let rows = c.data;<app-rows [items]=\"rows\" #c />{{ c.nope }}{{ rows.nope }}",
            &["2339 nope", "2339 nope"],
        ),
    ]);
}

/// Templates with other classes and members of the page.
#[test]
fn unusual_references() {
    let boxed = "@Component({ selector: 'app-box', template: '' })
export class Box<T> { @Input() item!: T; key!: keyof T }";
    let tip = "@Directive({ selector: '[tip]', exportAs: 'tip' }) export class Tip { tipped = 1 }";
    let host = "@Directive({ exportAs: 'tool' }) export class Inner { run() { return 1 } }
@Directive({ selector: '[outer]', exportAs: 'tool', hostDirectives: [{ directive: Inner }] })
export class Outer { own = 1 }";
    let constant = "const NAME = 'tip'
@Directive({ selector: '[tip]', exportAs: NAME }) export class Tip { tipped = 1 }";
    for (parts, class, body, template, expected) in [
        // Entities, also where they are longer than what they stand for.
        (tip, "Tip", "n = 1", "<p #r=\"a&amp;{{n}}\"></p>", &["8003 a&amp;{{n}}"][..]),
        (tip, "Tip", "", "<p tip #r=\"t&#105;p\"></p>{{ r.tipped.nope }}", &["2339 nope"]),
        (tip, "Tip", "", "<p #r=\"a&amp;b\"></p>", &["8003 a&amp;b"]),
        // The name of a `#name` in another view is a member here.
        (
            boxed,
            "Box",
            "location = 'a'",
            "<ng-template><input #location></ng-template><app-box [item]=\"location\" #x />{{ x.item.nope }}",
            &["2339 nope"],
        ),
        // A property with the name is not the `#name`.
        (
            boxed,
            "Box",
            "data = { box: { name: 'a' } }",
            "<app-box #box [item]=\"data.box\" />{{ box.key.toUpperCase() }}{{ box.item.name.nope }}",
            &["2339 nope"],
        ),
        (
            boxed,
            "Box",
            "class = 42",
            "@let class = 'a';<app-box #b [item]=\"class\" />{{ b.item.toUpperCase() }}{{ b.item.nope }}",
            &["2339 nope"],
        ),
        // Angular takes that of the host directive.
        (host, "Outer", "", "<p outer #x=\"tool\"></p>{{ x.run() }}", &[]),
        (host, "Outer", "", "<p #x=\"tool\"></p>{{ x.nope }}", &["8003 tool"]),
        (
            constant,
            "Tip",
            "",
            "<p tip [typo]=\"1\" #x=\"tip\"></p>{{ x.nope }}",
            &["2339 nope", "8002 typo"],
        ),
        (tip, "Tip", "", "<marquee #m></marquee>{{ m.scrollAmount }}{{ m.nope }}", &["2339 nope"]),
        // Not an input, so the element does not need itself.
        (
            boxed,
            "Box",
            "user = { id: 1 }",
            "<app-box #r [item]=\"user\" [attr.title]=\"r.item\" />{{ r.key.toUpperCase() }}{{ r.nope }}",
            &["2339 nope"],
        ),
        // The variable has the name.
        (
            boxed,
            "Box",
            "items = [{ id: 1 }]",
            "@for (item of items; track item.id) { <app-box #item #r [item]=\"item\" />{{ r.key.toUpperCase() }}{{ r.nope }} }",
            &["2339 nope"],
        ),
        // The type of an element does not need its properties.
        (
            "@Component({ selector: 'app-box', template: '' })
export class Box<T> { @Input() item!: T; label!: T extends HTMLInputElement ? string : number }",
            "Box",
            "",
            "<app-box #r [item]=\"p\" /><input #p [title]=\"r.item.value\">{{ r.label.toUpperCase() }}{{ r.nope }}",
            &["2339 nope"],
        ),
        // The value is not at its place in the source.
        (
            boxed,
            "Box",
            "",
            "@let v = 'a\nb';<app-box #r [item]=\"v\" />{{ r.item.nope }}",
            &["2339 nope"],
        ),
        // All of the value is the name.
        (tip, "Tip", "", "<p #c></p><p ref-s=\"x{{c.bad}}\"></p>", &["8003 x{{c.bad}}"]),
        // Two values for one type parameter: which of them the checker takes is not known.
        (
            "@Component({ selector: 'app-picker', template: '' })
export class Picker<D> { @Input() startAt!: D | null; selected(day: D): void {} }
@Directive({ selector: 'input[picker]' })
export class DateInput<D> { @Input() picker!: Picker<D>; @Input() min!: D | null }",
            "Picker, DateInput",
            "day = new Date(); start = { zz: 1 }",
            "<input [picker]=\"p\" [min]=\"day\"><app-picker #p [startAt]=\"start\" />{{ p.nope }}",
            &["2339 nope"],
        ),
        // A `@let` that is read too early is `any`.
        (
            boxed,
            "Box",
            "",
            "<app-box #r [item]=\"v\" />@let v = 1;{{ r.item.nope }}<app-box #s [item]=\"v\" />{{ s.item.no }}",
            &["2339 no", "8016 v"],
        ),
        (
            "@Component({ selector: 'app-box', template: '' })
export class Box<T = { id: number }> { key!: keyof T }",
            "Box",
            "",
            "<app-box #r />{{ r.key.toUpperCase() }}{{ r.nope }}",
            &["2339 nope"],
        ),
        (
            "@Component({ selector: 'button[mode]', template: '' })
export class Box<T extends string> { @Input() mode!: T; label!: T extends 'ok' ? string : number }",
            "Box",
            "",
            "<button mode=\"ok\" #r></button>{{ r.label.toUpperCase() }}{{ r.nope }}",
            &["2339 nope"],
        ),
        // Both have the name, and Angular takes the first.
        (
            "export { PkgTools } from './forms'
@Directive({ selector: '[special]', exportAs: 'tools' }) export class Special {}",
            "PkgTools, Special",
            "",
            "<button special #r=\"tools\"></button>{{ r.pkg() }}",
            &[],
        ),
        (
            "const NAME = 'size'
@Directive({ selector: '[tip]' }) export class Tip { @Input(NAME) size = 0 }",
            "Tip",
            "",
            "<p tip #r=\"nothing\"></p>",
            &["8003 nothing"],
        ),
    ] {
        let parts =
            format!("import {{ Component, Directive, Input }} from '@angular/core'\n{parts}\n");
        let page = format!(
            "import {{ Component }} from '@angular/core'
import {{ {class} }} from './parts'
@Component({{ templateUrl: './page.html', imports: [{class}] }})
export class Page {{ {body} }}
"
        );
        let project = project_with(STRICT, &format!("/*|*/{template}\n"), &parts, &page);
        check_project(project, template, expected);
    }
    let page = "import { Component, NO_ERRORS_SCHEMA } from '@angular/core'
@Component({ templateUrl: './page.html', schemas: [NO_ERRORS_SCHEMA] })
export class Page {}
";
    let template = "<app-none #x=\"nothing\" />";
    let project = project_with(STRICT, &format!("/*|*/{template}\n"), "export {}", page);
    check_project(project, template, &["8003 nothing"]);
}

#[test]
fn several_components() {
    check(&[
        (
            "<app-both appSecond /><p appSecond class=\"app-fancy\"></p>",
            &["8023 app-both", "8023 p"],
        ),
        ("<ng-template appSecond class=\"app-fancy\"></ng-template><app-both appTip />", &[]),
    ]);
}

#[test]
fn references_by_option() {
    let template = "/*|*/<button app-button #a></button><p #b></p><ng-template #c></ng-template>{{ a.nope }}{{ b.nope }}{{ c.nope }}
<p #d=\"nothing\"></p>@if (b) { <p #e=\"nothing\"></p> }\n";
    for (options, expected) in [
        (STRICT, &["2339 nope", "2339 nope", "2339 nope", "8003 nothing", "8003 nothing"][..]),
        (
            r#"{"strictTemplates": true, "strictDomLocalRefTypes": false}"#,
            &["2339 nope", "2339 nope", "8003 nothing", "8003 nothing"],
        ),
        (r#"{"strictTemplates": false}"#, &["8003 nothing"]),
    ] {
        let mut found = errors(project(options, template, PARTS));
        found.sort();
        assert_eq!(found, expected, "{options}");
    }
}

/// Without types for elements, Angular infers nothing from one, so the parameter has its default.
#[test]
fn elements_without_types_as_inputs() {
    let parts = "import { Component, EventEmitter, Input, Output } from '@angular/core'
@Component({ selector: 'app-list', template: '' })
export class List<T = string> { @Input() items!: T[]; @Output() picked = new EventEmitter<T>() }
";
    let page = "import { Component } from '@angular/core'
import { List } from './parts'
@Component({ templateUrl: './page.html', imports: [List] })
export class Page { num(n: number) {} }
";
    let options = r#"{"strictTemplates": true, "strictDomLocalRefTypes": false}"#;
    for reference in ["#p", "#p=\"\""] {
        let template =
            format!("<input {reference}><app-list [items]=\"p\" (picked)=\"num($event)\" />");
        let project = project_with(options, &format!("/*|*/{template}\n"), parts, page);
        check_project(project, &template, &["2345 $event"]);
    }
}

#[test]
fn definition_completion_and_rename() {
    for (template, class) in [
        ("<button app-button #c></button>{{ c.to/*|*/ne }}", "export class Button"),
        ("<p appTip #c=\"tip\"></p>{{ c.sh/*|*/ow() }}", "export class Tip"),
        ("<table app-table [rows]=\"users\" #c></table>{{ c.da/*|*/ta }}", "export class Grid"),
    ] {
        let project = project(STRICT, template, PARTS);
        let definition: lsproto::DefinitionResponse =
            project.typed(Method::TEXT_DOCUMENT_DEFINITION, "");
        let locations = definition.locations.into_iter().flatten().map(|own| (own.uri, own.range));
        let links = definition.definition_links.into_iter().flatten();
        let links = links.map(|link| (link.target_uri, link.target_selection_range));
        let found: Vec<_> = locations.chain(links).collect();
        let line = PARTS.lines().position(|line| line.starts_with(class)).unwrap();
        assert_eq!(found.len(), 1, "{template}");
        assert!(found[0].0.0.ends_with("/parts.ts"), "{template}");
        assert_eq!(found[0].1.start.line as usize, line, "{template}");
        let edit: lsproto::WorkspaceEdit =
            project.typed(Method::TEXT_DOCUMENT_RENAME, r#","newName":"other""#);
        assert_eq!(changed_files(&edit), ["page.html", "parts.ts"], "{template}");
        let references: lsproto::ReferencesResponse = project
            .typed(Method::TEXT_DOCUMENT_REFERENCES, r#","context":{"includeDeclaration":true}"#);
        let shown = project.show(references.locations);
        assert!(shown.iter().any(|place| place.contains("page.html")), "{template} {shown:?}");
        assert!(shown.iter().any(|place| place.contains("parts.ts")), "{template} {shown:?}");
        project.close();
    }
    let project = project(STRICT, "<button app-button #c></button>{{ c./*|*/ }}", PARTS);
    let completion: lsproto::CompletionResponse =
        project.typed(Method::TEXT_DOCUMENT_COMPLETION, "");
    let items = completion.list.map_or_else(Vec::new, |list| list.items);
    let mut labels: Vec<_> = items.iter().map(|item| item.label.as_str()).collect();
    labels.sort_unstable();
    assert_eq!(labels, ["press", "tone"]);
    project.close();
}
