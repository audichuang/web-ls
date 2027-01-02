//! What Angular checks in `@let`, the blocks of the control flow and `@defer`. `ngc` 22 says the same about each of
//! these.

use tsrs_lsproto::{self as lsproto, Method};

use crate::harness::Project;
use crate::vue_test::errors;

const CLASS: &str = "import { Component, Pipe } from '@angular/core'
@Component({ templateUrl: './a.component.html', imports: [ResultPipe, FindPipe] })
export class AComponent {
  a = 'x'; n = 1; b = true
  items = [{ id: 1, name: 'x' }]
  user: { name: string } | null = null
  kind: 'x' | 'y' = 'x'
  unknown: unknown
  data?: { rows: unknown }
  f(...args: any[]) { return 1 }
}
@Pipe({ name: 'result' })
export class ResultPipe { transform<T>(value: T | null): T { return value! } }
@Pipe({ name: 'find' })
export class FindPipe { transform<T>(value: T[] | T, by: any): T | undefined { return undefined } }
";

fn project(template: &str, options: &str) -> Project {
    let config = format!(
        r#"{{"compilerOptions":{{"lib":["es2020","dom"],"strict":true,"module":"esnext","moduleResolution":"bundler"}},"angularCompilerOptions":{{{options}}}}}"#
    );
    Project::new(&[
        ("node_modules/@angular/core/index.d.ts", include_str!("angular_core.d.ts")),
        ("node_modules/@angular/common/index.d.ts", include_str!("angular_common.d.ts")),
        ("tsconfig.json", &config),
        ("a.component.ts", CLASS),
        ("a.component.html", template),
    ])
}

fn check(cases: &[(&str, &[&str])]) {
    check_with(r#""strictTemplates":true"#, cases);
}

fn check_with(options: &str, cases: &[(&str, &[&str])]) {
    for (template, expected) in cases {
        let mut found = errors(project(&format!("/*|*/{template}\n"), options));
        found.sort();
        assert_eq!(found, *expected, "{template}");
    }
}

#[test]
fn let_before_it_is_defined() {
    check(&[
        // Views inside are updated later.
        ("@if (b) { {{ v.nope }} } @let v = n;", &["2339 nope"]),
        ("<ng-template>{{ v }}</ng-template><p *ngIf=\"b\">{{ v }}</p>@let v = 1;", &[]),
        ("<p (click)=\"f(v)\"></p>@let v = 1;", &[]),
        ("{{ v.nope }}@let v = 1;", &["8016 v"]),
        ("<p [title]=\"v\" *ngIf=\"b\"></p><b [title]=\"v\"></b>@let v = a;", &["8016 v"]),
        ("@if (v) { } @let v = b;", &["8016 v"]),
        ("@for (i of v; track i) { {{ i.nope }} } @let v = items;", &["8016 v"]),
        // These are checked with what is around them.
        ("@defer { {{ v }} } @placeholder { {{ v }} } @let v = 1;", &["8016 v", "8016 v"]),
        ("@let v = v + 1;", &["8016 v"]),
        ("@let v = b ? w : 1; @let w = v;", &["8016 w"]),
        ("@let o = { v }; @let v = 1; {{ o.nope }}", &["2339 nope", "8016 v"]),
        ("{{ `${v}` }} @let v = 1;", &["8016 v"]),
        // Other names.
        ("@let o = { v: n | result, w: b }; @let w = o.w || !o.v; {{ w }}", &[]),
        // The error for the parameter is one that Angular does not have.
        ("@let v = items | find: v => v.id > 1; {{ v?.nope }}", &["2339 nope"]),
        ("@let o = [n | find: w]; @let w = 1; {{ o }}", &["8016 w"]),
        ("@let o = [n | result, w]; @let w = 1; {{ o }}", &["8016 w"]),
        ("@let o = { v: n | result, w }; @let w = 1; {{ o.v.nope }}", &["2339 nope", "8016 w"]),
        ("{{ f('v', user?.name, { v: 1 }) }} @let v = 1;", &[]),
        ("{{ f((v: number) => v) }} @let v = 1;", &[]),
        ("{{ this.n }} @let n = 'x';", &[]),
    ]);
}

#[test]
fn values_of_let_do_not_change() {
    check(&[
        ("@let v = n; <p (click)=\"v = 2\"></p>", &["8015 v"]),
        ("@let v = n; <p (click)=\"v += 'x'; f(v)\"></p>", &["8015 v"]),
        ("@let v = n; <p (click)=\"n = v; f(v == 1, v)\"></p>", &[]),
        ("@let v = user; <p (click)=\"v!.name = 'x'\"></p>", &[]),
    ]);
}

#[test]
fn let_with_the_name_of_another() {
    check(&[
        ("@let v = a; @let v = n; {{ v.toFixed() }}", &["2551 toFixed", "8017 @let v = n;"]),
        ("<p #r></p>@let r = 1;", &["8017 @let r = 1;"]),
        ("@let r = 1;<p #r></p>{{ r.nope }}", &["2339 nope", "8017 @let r = 1;"]),
        (
            "@for (i of items; track i.id) { @let i = 1; @let $index = 2; }",
            &["8017 @let $index = 2;", "8017 @let i = 1;"],
        ),
        // Angular has the name of the condition in a view around that of the block.
        ("@if (n; as c) { @let c = a; }", &[]),
        ("@let v = 1; @if (b) { @let v = a; {{ v.nope }} }", &["2339 nope"]),
    ]);
}

#[test]
fn lists_and_track() {
    check(&[
        ("@for (i of n; track i) { {{ i.nope }} }", &["2488 n"]),
        ("@for (i of unknown; track i) { }", &["2488 unknown"]),
        ("@for (i of user; track i) { }", &["2488 user"]),
        ("@for (i of $any(user); track i) { {{ i.nope }} }", &[]),
        ("@for (i of b ? items : null; track i.id) { {{ i.nope }} }", &["2339 nope"]),
        ("@for (items of items; track items.id) { {{ items.nope }} }", &["2339 nope"]),
        ("@for (i of items; track i.id; let k = $index) { }", &[]),
        ("@for (i of items; track f(k, $index, n, i); let k = $index) { }", &[]),
        ("@for (i of items; track f((v: number) => v)) { @let v = 1; }", &[]),
        ("@for (i of items; track i.name.replace(/^(a|b)-/, '')) { }", &[]),
        ("@for (i of items; track /a|b/.test(i.name)) { }{{ /a|b/.test(nope) }}", &["2339 nope"]),
        ("@for (i of items; track i.id / n / 2) { }", &[]),
        (
            "@for (i of items; track a.split(a ?? /,| /)) { }{{ !/a|b/.test(a) || nope }}",
            &["2339 nope"],
        ),
        (
            "{{ user!.name.length! / 100 | result }}{{ n! / 100 | result }}{{ f(n) / 2 | result }}",
            &[],
        ),
        ("@for (i of items; track $count) { }", &["8009 $count"]),
        ("@for (i of items; track k; let k = $count) { }", &["8009 k"]),
        ("@let v = 1; @for (i of items; track v) { }", &["8009 v"]),
        ("@for (i of items; track i) { @for (j of items; track i) { } }", &["8009 i"]),
        ("<p #r></p>@for (i of items; track r) { }", &["8009 r"]),
        (
            "<div>@for (i of items) { {{ i.nope }} }</div>",
            &["2339 nope", "5002 @for (i of items) {"],
        ),
        ("@for (i of items; track ) { }", &["5002 @for (i of items; track ) {"]),
        ("@for (i of items; track i; let i = $index) { }", &["5002 let i = $index"]),
    ]);
}

#[test]
fn cases_of_a_switch() {
    check(&[
        ("@switch (kind) { @case ('x') { } @case ('y') { } @default never; }", &[]),
        ("@switch (kind) { @case ('x') { } @default never; }", &["2322 kind"]),
        // The first two have one content.
        ("@switch (kind) { @case ('x') @case ('y') { {{ kind.nope }} } }", &["2339 nope"]),
        ("@switch (kind) { @case ('x') @case ('y') { } @default never; }", &[]),
        ("@switch (n) { text @case (1) { } }", &["5002 text "]),
    ]);
}

#[test]
fn triggers() {
    check(&[
        ("@defer (on viewport(r)) { } <p #r></p>", &[]),
        ("<p #r></p>@if (b) { @defer (on hover(r)) { } }", &[]),
        ("@defer (on hover(r)) { } @placeholder { <p #r></p> }", &[]),
        ("@defer (on hover(r)) { }", &["8010 on hover(r)"]),
        ("@defer (on idle, hover(r)) { }", &["8010 hover(r)"]),
        ("@defer (on hover(r)) { <p #r></p> }", &["8010 on hover(r)"]),
        ("@defer (on hover(r)) { } @if (b) { <p #r></p> }", &["8010 on hover(r)"]),
        ("@defer (on hover(r)) { } <ng-template #r></ng-template>", &["8010 on hover(r)"]),
        ("<p ref-r></p>@defer (on hover(r)) { }{{ r.nope }}", &["2339 nope"]),
        ("<p #trigger></p>@defer (on viewport({ trigger, rootMargin: '1px' })) { }", &[]),
        ("@defer (on hover) { } @placeholder { <!-- x --> <p></p> }", &[]),
        ("@defer (on hover) { }", &["8019 on hover"]),
        ("@defer (prefetch on hover) { }", &["8019 prefetch on hover"]),
        ("@defer (hydrate on hover) { }", &[]),
        ("@defer (on hover) { } @placeholder { text }", &["8020 on hover"]),
        ("@defer (on hover) { } @placeholder { <p></p><p></p> }", &["8020 on hover"]),
        ("@defer (on hover) { } @placeholder { <p *ngIf=\"b\"></p> }", &["8020 on hover"]),
        (
            "@defer (on viewport({ trigger: r, rootMargin: 1 })) { } <p #r></p>",
            &["2322 rootMargin"],
        ),
    ]);
}

#[test]
fn variables_that_are_declared_twice() {
    check(&[
        ("<p *ngFor=\"let i of items; let i = index\"></p>", &["8006 let i = index"]),
        ("<ng-template let-a let-a=\"b\"></ng-template>", &["8006 let-a=\"b\""]),
        ("<ng-template let-a><ng-template let-a></ng-template></ng-template>", &[]),
    ]);
}

#[test]
fn what_is_checked_without_strict_templates() {
    // Angular does not look into the views then. The syntax is wrong all the same.
    let template = "/*|*/{{ v }}@let v = 1;@if (b) { {{ w }}@let w = 1; @for (i of items) { } }";
    let mut found = errors(project(template, r#""strictTemplates":false"#));
    found.sort();
    assert_eq!(found, ["5002 @for (i of items) {", "8016 v"]);
}

#[test]
fn lists_without_all_options() {
    // Without them Angular takes what a pipe or `a?.b` returns for `any`.
    check_with(
        r#""strictTemplates":false"#,
        &[
            ("@let v = unknown | result; @for (i of v; track i) { }", &[]),
            ("@for (i of data?.rows; track i) { }", &[]),
            ("@for (i of n; track i) { }", &["2488 n"]),
            ("@if (b) { @for (i of n; track i) { } }", &[]),
            ("@defer (on viewport({trigger: t, no: 1})) { }<p #t></p>", &[]),
            ("@for (i of\r\n\tdata?.rows; track i) { }", &[]),
            ("{{ [...n] }}{{ [...unknown | result] }}", &["2488 n"]),
            // The key is checked with what is around the loop.
            ("@for (i of items; track v; let v = $count) { }", &["8009 v"]),
            ("@if (b) { @for (i of items; track v; let v = $count) { } }", &[]),
        ],
    );
    check_with(
        r#""strictTemplates":true,"strictSafeNavigationTypes":false"#,
        &[
            ("@for (i of data?.rows; track i) { }", &[]),
            ("@for (i of n; track i) { }", &["2488 n"]),
        ],
    );
    check(&[("@for (i of data?.rows; track i) { }", &["2488 data?.rows"])]);
}

#[test]
fn lists_of_classes_that_are_not_known() {
    // The type of `items` is not known to the template, so neither is what the pipe returns.
    let source = "import { Component, Pipe } from '@angular/core'
@Pipe({ name: 'result' })
export class ResultPipe { transform<T>(value: Promise<T>): T { return null! } }
@Component({ imports: [ResultPipe], template: `/*|*/@for (i of items | result; track i) { {{ i.nope }} }@for (i of [1]; track i) { {{ i.nope }} }` })
class AComponent { items!: Promise<string[]> }
";
    let project = Project::new(&[
        ("node_modules/@angular/core/index.d.ts", include_str!("angular_core.d.ts")),
        ("node_modules/@angular/common/index.d.ts", include_str!("angular_common.d.ts")),
        (
            "tsconfig.json",
            r#"{"compilerOptions":{"lib":["es2020","dom"],"strict":true,"module":"esnext","moduleResolution":"bundler"},"angularCompilerOptions":{"strictTemplates":true}}"#,
        ),
        ("a.component.ts", source),
    ]);
    assert_eq!(errors(project), ["2339 nope", "2339 nope"]);
}

#[test]
fn names_that_are_used_too_early_are_still_names() {
    let project = project("{{ /*|*/v }}@let v = 1;", r#""strictTemplates":true"#);
    let hover: lsproto::Hover = project.typed(Method::TEXT_DOCUMENT_HOVER, "");
    let text = format!("{:?}", hover.contents);
    assert!(text.contains("const v: 1") || text.contains("const v: number"), "{text}");
    project.close();
}

#[test]
fn names_of_generated_code_are_not_shown() {
    for template in [
        "@switch (kind) { @case ('x') { } @case ('y') { } @default never; }",
        "@switch (kind) { @case ('x') { } @default never; }",
        "@switch (user) { @case (null) { } @default never(user); }",
        "@let class = 1;<p (click)=\"class = 2\"></p>",
        "@let class = 1; @let default = class; @for (new of items; track new) { }",
        "@let class = 1; {{ f({ class }.nope) }}{{ { class } * 2 }}",
    ] {
        let project = project(&format!("/*|*/{template}"), r#""strictTemplates":true"#);
        let report: lsproto::RelatedFullDocumentDiagnosticReport =
            project.typed(Method::TEXT_DOCUMENT_DIAGNOSTIC, "");
        for item in &report.items {
            // Hints, too.
            let message = item.message.string.as_deref().unwrap_or_default();
            assert!(!message.contains("__VLS_"), "{template}: {message}");
        }
        project.close();
    }
}

#[test]
fn let_with_the_name_of_a_keyword() {
    check(&[
        ("{{ class }}@let class = 1;", &["8016 class"]),
        ("{{ f({ class }) }}@let class = 1;", &["8016 class"]),
        ("{{ user?.class }}{{ { class: 1 } }}@let class = 1;", &["2339 class"]),
        ("@let class = 1;<p (click)=\"class = 2\"></p>{{ class }}", &["8015 class"]),
        ("@for (i of items; track class) { }@let class = 1;", &["8009 class"]),
    ]);
}
