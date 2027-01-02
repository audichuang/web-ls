//! Where the names in a template lead to, and what else uses them.

use tsrs_lsproto::{self as lsproto, Method};

use crate::angular_test::{DECLARATIONS, PACKAGE};
use crate::harness::Project;
use crate::vue_test::errors;

const CONFIG: &str = r#"{"compilerOptions":{"lib":["es2020"],"strict":true,"module":"esnext","moduleResolution":"bundler"},"angularCompilerOptions":{"strictTemplates":true}}"#;
const PAGE: &str =
    "import { Component, Directive, EventEmitter, Input, Output } from '@angular/core'
@Directive({ selector: '[appSized]' })
export class Sized { @Input() edges = 1; @Output() moved = new EventEmitter<number>() }
@Component({ selector: 'app-row', template: '' })
export class Row { @Input() size = 1; @Output() change = new EventEmitter<number>() }
@Component({ templateUrl: './page.html', imports: [Row, Sized, Keys] })
export class Page { pick(event: unknown): void {} make(): Row { return new Row() } }
@Component({ selector: 'app-keys', template: '' })
export class Keys { @Input('wide') width = 1; @Output('keydown.enter') confirmed = new EventEmitter<number>() }
";

const NOTHING: [&str; 0] = [];

/// What the templates use of `lib.dom.d.ts`.
const DOM: &str = "interface Event { type: string }
interface PointerEvent extends Event { x: number }
interface KeyboardEvent extends Event { key: string }
interface GlobalEventHandlersEventMap { 'click': PointerEvent; 'keydown': KeyboardEvent; 'change': Event }
interface HTMLElementEventMap extends GlobalEventHandlersEventMap {}
interface WindowEventMap extends GlobalEventHandlersEventMap { 'resize': Event }
interface HTMLElement { click(): void }
declare var HTMLElement: { prototype: HTMLElement; new(): HTMLElement }
interface HTMLElementTagNameMap { 'p': HTMLElement }
interface HTMLElementDeprecatedTagNameMap {}
";

fn project(files: &[(&str, &str)]) -> Project {
    let mut all = vec![
        ("package.json", PACKAGE),
        ("node_modules/@angular/core/index.d.ts", DECLARATIONS),
        ("tsconfig.json", CONFIG),
        ("dom.d.ts", DOM),
        ("page.ts", PAGE),
    ];
    all.extend_from_slice(files);
    Project::new(&all)
}

fn references(project: &Project) -> Vec<String> {
    let response: lsproto::ReferencesResponse = project
        .typed(Method::TEXT_DOCUMENT_REFERENCES, r#","context":{"includeDeclaration":true}"#);
    project.show(response.locations)
}

#[test]
fn references_in_inline_templates() {
    let host = |template: &str| {
        format!(
            "import {{ Component }} from '@angular/core'\nimport {{ Row, Sized }} from './page'\n@Component({{ imports: [Row, Sized], template: `\n{template}` }})\nclass Host {{ n = 1 }}\n"
        )
    };
    for (template, other, name) in [
        ("<p appSized [ed/*|*/ges]=\"1\"></p>", "<p appSized [edges]=\"n\"></p>", "edges"),
        ("<p appSized (mov/*|*/ed)=\"pick(1)\"></p>", "<p appSized (moved)=\"n\"></p>", "moved"),
        ("<app-row [si/*|*/ze]=\"1\" />", "<app-row [size]=\"n\" />", "size"),
    ] {
        let host = host(other);
        let project =
            project(&[("page.html", template), ("host.ts", &host), ("host.spec.ts", &host)]);
        let found = references(&project);
        project.close();
        for file in ["host.spec.ts:4:", "host.ts:4:", "page.html:1:", "page.ts:"] {
            let is_there = |own: &String| own.starts_with(file) && own.ends_with(name);
            assert!(found.iter().any(is_there), "{name} {file} {found:?}");
        }
    }
}

#[test]
fn references_with_a_decorator_in_a_template() {
    let host = "import { Component } from '@angular/core'
@Component({ template: `<!-- @Component({template: 'wide'}) -->` })
class Host {}
";
    let template = "<app-keys [wi/*|*/de]=\"1\" />";
    let project = project(&[("page.html", template), ("host.spec.ts", host)]);
    assert_eq!(references(&project), ["page.html:1:wide", "page.ts:9:width"]);
    project.close();
}

/// pnpm links to packages, and the programs have the files that the links lead to.
#[test]
fn references_to_members_of_linked_packages() {
    let card = "import { InputSignal, ɵɵComponentDeclaration } from '@angular/core'
export declare class Card { readonly header: InputSignal<string>; static ɵcmp: ɵɵComponentDeclaration<Card, 'lib-card', never, { 'header': { 'alias': 'header'; 'required': false; 'isSignal': true } }, {}, never, never, true, never>; }
";
    let page = "import { Component } from '@angular/core'
import { Card } from 'card'
@Component({ templateUrl: './page.html', imports: [Card] })
export class Page { title = ''; read(card: Card) { return card.header } }
";
    let found = |template: &str| {
        let project = Project::new(&[
            ("package.json", r#"{"dependencies":{"@angular/core":"22.0.0","card":"1.0.0"}}"#),
            ("node_modules/@angular/core/index.d.ts", DECLARATIONS),
            ("node_modules/card", "link:/p/node_modules/.pnpm/card@1.0.0/node_modules/card"),
            (
                "node_modules/.pnpm/card@1.0.0/node_modules/card/package.json",
                r#"{"name":"card","types":"index.d.ts","dependencies":{"@angular/core":"22.0.0"}}"#,
            ),
            ("node_modules/.pnpm/card@1.0.0/node_modules/card/index.d.ts", card),
            ("tsconfig.json", CONFIG),
            ("page.ts", page),
            ("page.html", template),
        ]);
        let found = references(&project);
        project.close();
        found
    };
    let header = found("<lib-card [hea/*|*/der]=\"title\" />");
    assert!(header.contains(&"page.ts:4:header".to_string()), "{header:?}");
    assert!(header.iter().any(|own| own.starts_with("page.html:1:")), "{header:?}");
    let class = found("<lib-/*|*/card [header]=\"title\" />");
    assert!(class.iter().filter(|own| own.starts_with("page.ts:")).count() >= 2, "{class:?}");
}

fn found(project: &Project, method: Method) -> Vec<String> {
    project.show_targets(project.typed(method, ""))
}

#[test]
fn events_of_the_browser() {
    for (template, definition, type_definition) in [
        (
            "<p (cl/*|*/ick)=\"pick($event)\"></p>",
            vec!["dom.d.ts:4:'click'"],
            vec!["dom.d.ts:2:PointerEvent"],
        ),
        (
            "<p on-cl/*|*/ick=\"pick($event)\"></p>",
            vec!["dom.d.ts:4:'click'"],
            vec!["dom.d.ts:2:PointerEvent"],
        ),
        (
            "<p (key/*|*/down.enter)=\"pick($event)\"></p>",
            vec!["dom.d.ts:4:'keydown'"],
            vec!["dom.d.ts:3:KeyboardEvent"],
        ),
        (
            "<p (window:re/*|*/size)=\"pick($event)\"></p>",
            vec!["dom.d.ts:6:'resize'"],
            vec!["dom.d.ts:1:Event"],
        ),
        (
            "<app-row (cl/*|*/ick)=\"pick($event)\" />",
            vec!["dom.d.ts:4:'click'"],
            vec!["dom.d.ts:2:PointerEvent"],
        ),
        // The output of the component, and not the event.
        (
            "<app-row (cha/*|*/nge)=\"pick($event)\" />",
            vec!["page.ts:5:change"],
            vec!["node_modules/@angular/core/index.d.ts:6:EventEmitter"],
        ),
        ("<p (no/*|*/ne)=\"pick($event)\"></p>", vec![], vec![]),
        ("<p (toS/*|*/tring)=\"pick($event)\"></p>", vec![], vec![]),
    ] {
        let project = project(&[("page.html", template)]);
        assert_eq!(found(&project, Method::TEXT_DOCUMENT_DEFINITION), definition, "{template}");
        let types = found(&project, Method::TEXT_DOCUMENT_TYPE_DEFINITION);
        assert_eq!(types, type_definition, "{template}");
        project.close();
    }
    let project = project(&[
        (
            "page.html",
            "<p (cl/*|*/ick)=\"pick(1)\"></p>\n<p (keydown)=\"pick(1)\"></p>\n<app-row (click)=\"pick(1)\" />",
        ),
        ("use.ts", "document.addEventListener('keydown', () => {})\nnew HTMLElement().click()\n"),
    ]);
    assert_eq!(
        references(&project),
        ["dom.d.ts:4:click", "page.html:1:click", "page.html:3:click"]
    );
    let refused = project.request(Method::TEXT_DOCUMENT_RENAME, r#","newName":"other""#);
    assert!(refused.unwrap_err().contains("You cannot rename this element."));
    project.close();

    // An output with a name that is no event of the DOM.
    let template = "<p (key/*|*/down)=\"pick(1)\"></p>\n<app-keys (keydown.enter)=\"pick(1)\" />\n<p (keydown.tab)=\"pick(1)\"></p>";
    let project = crate::angular_navigation_test::project(&[("page.html", template)]);
    assert_eq!(
        references(&project),
        ["dom.d.ts:4:keydown", "page.html:1:keydown", "page.html:3:keydown"]
    );
    project.close();
}

#[test]
fn names_that_lead_nowhere_are_no_problem() {
    for template in [
        "/*|*/<p (area²)=\"pick(1)\" (none)=\"pick(1)\" (toString)=\"pick(1)\"></p>",
        "/*|*/@let HTMLElement = 1; {{ HTMLElement }}<ng-container></ng-container>",
    ] {
        let found = errors(project(&[("page.html", template)]));
        assert!(found.is_empty(), "{template} {found:?}");
    }
}

#[test]
fn stubs_are_not_what_they_stand_in_for() {
    let host = "import { Component, Input } from '@angular/core'
@Component({ selector: 'app-keys', template: '' })
class Stub { @Input() wide = 1 }
const Keys = Stub
@Component({ imports: [Keys], template: '<app-keys [wide]=\"1\" />' })
class Host {}
";
    let template = "<app-keys [wi/*|*/de]=\"1\" />";
    let project = project(&[("page.html", template), ("host.spec.ts", host)]);
    assert_eq!(references(&project), ["page.html:1:wide", "page.ts:9:width"]);
    project.close();
}

/// `[(name)]` is an input and an output.
#[test]
fn two_way_bindings() {
    let pager = "import { Component, Directive, EventEmitter, Input, Output, model } from '@angular/core'
export class Line {}
@Component({ selector: 'app-pager', template: '' })
export class Pager { @Input() page = 1; @Output() pageChange = new EventEmitter<number>()
  @Input() line!: Line; @Output() lineChange = new EventEmitter<Line>(); next() { this.pageChange.emit(this.page) } }
@Component({ selector: 'app-book', imports: [Pager], template: '<app-pager (pageChange)=\"n = 1\" [page]=\"n\" />' })
export class Book { n = 1 }
@Directive({ selector: '[audit]' })
export class Audit { @Output('pageChange') logged = new EventEmitter<Line>(); @Output('sizeChange') sized = new EventEmitter<Line>()
  @Output('basicChange') based = new EventEmitter<Line>() }
@Directive() export class Base { @Input() basic!: Line }
@Component({ selector: 'app-late', template: '' })
export class Late extends Base { size = model(1); @Output() basicChange = new EventEmitter<Line>() }
@Component({ selector: 'app-relay', template: '' })
export class Relay { @Input() on!: EventEmitter<number>; @Output() onChange = new EventEmitter<EventEmitter<number>>() }
";
    let page = PAGE.replace("imports: [", "imports: [Audit, Late, Pager, Relay, ").replace(
        "@Directive({ selector: '[appSized]' })",
        "import { Audit, Late, Pager, Relay } from './pager'\n@Directive({ selector: '[appSized]' })",
    );
    let project = |template: &str| {
        project(&[("page.html", template), ("page.ts", &page), ("pager.ts", pager)])
    };
    let emitter = "node_modules/@angular/core/index.d.ts:6:EventEmitter";
    let paged = project("<app-pager [(pa/*|*/ge)]=\"n\" />");
    assert_eq!(found(&paged, Method::TEXT_DOCUMENT_TYPE_DEFINITION), [emitter]);
    assert_eq!(
        references(&paged),
        [
            "page.html:1:page",
            "pager.ts:4:page",
            "pager.ts:4:pageChange",
            "pager.ts:5:page",
            "pager.ts:5:pageChange",
            "pager.ts:6:page",
            "pager.ts:6:pageChange",
        ]
    );
    paged.close();
    let line = project("<app-pager [(li/*|*/ne)]=\"n\" />");
    assert_eq!(found(&line, Method::TEXT_DOCUMENT_TYPE_DEFINITION), [emitter, "pager.ts:2:Line"]);
    line.close();
    // Both have the same type.
    let relay = project("<app-relay [(o/*|*/n)]=\"n\" />");
    assert_eq!(found(&relay, Method::TEXT_DOCUMENT_TYPE_DEFINITION), [emitter]);
    relay.close();
    // The output is that of the component, not the one of a directive that comes before it.
    for (template, expected) in [
        ("<app-pager audit [(pa/*|*/ge)]=\"n\" />", "pager.ts:4:pageChange"),
        ("<app-late audit [(ba/*|*/sic)]=\"n\" />", "pager.ts:13:basicChange"),
        ("<app-late audit [(si/*|*/ze)]=\"n\" />", "pager.ts:13:size"),
    ] {
        let project = project(template);
        let found = references(&project);
        assert!(found.iter().any(|own| own == expected), "{template} {found:?}");
        assert!(
            !found
                .iter()
                .any(|own| ["logged", "sized", "based"].iter().any(|name| own.ends_with(name))),
            "{template} {found:?}"
        );
        project.close();
    }
    for template in [
        "<app-pager [(pa/*|*/ge)]=\"n\" />",
        "<app-pager (page/*|*/Change)=\"n\" [(page)]=\"n\" />",
    ] {
        let project = project(template);
        let renamed = project.request(Method::TEXT_DOCUMENT_RENAME, r#","newName":"sheet""#);
        let reason = "'[(page)]' in a template needs both 'page' and 'pageChange'.";
        assert!(renamed.unwrap_err().contains(reason), "{template}");
        project.close();
    }
    // The input alone.
    let single = project("<app-pager [pa/*|*/ge]=\"n\" />");
    assert_eq!(found(&single, Method::TEXT_DOCUMENT_TYPE_DEFINITION), NOTHING);
    assert!(!references(&single).iter().any(|own| own.ends_with("pageChange")));
    single.close();
}

#[test]
fn elements_of_angular() {
    for (template, expected) in [
        (
            "<ng-con/*|*/tainer *ngIf=\"1\"></ng-container>",
            vec!["dom.d.ts:7:HTMLElement", "dom.d.ts:8:HTMLElement"],
        ),
        ("<ng-tem/*|*/plate></ng-template>", vec![]),
        ("<ng-con/*|*/tent />", vec![]),
    ] {
        let project = project(&[("page.html", template)]);
        assert_eq!(found(&project, Method::TEXT_DOCUMENT_DEFINITION), expected, "{template}");
        assert_eq!(found(&project, Method::TEXT_DOCUMENT_TYPE_DEFINITION), expected, "{template}");
        project.close();
    }
}

#[test]
fn type_definitions_of_methods() {
    for (template, expected) in [
        ("<p (click)=\"pi/*|*/ck($event)\"></p>", "page.ts:7:pick"),
        ("<p (click)=\"ma/*|*/ke()\"></p>", "page.ts:5:Row"),
    ] {
        let project = project(&[("page.html", template)]);
        let found = found(&project, Method::TEXT_DOCUMENT_TYPE_DEFINITION);
        assert_eq!(found, [expected], "{template}");
        project.close();
    }
}

#[test]
fn type_definitions_of_functions() {
    for (script, expected) in [
        ("declare function pre/*|*/sent<T>(value: T): NonNullable<T>\n", "use.ts:1:T"),
        ("declare function no/*|*/ne(): void\n", "use.ts:1:none"),
    ] {
        let config = r#"{"compilerOptions":{"lib":["es5"],"strict":true}}"#;
        let project = Project::new(&[("tsconfig.json", config), ("use.ts", script)]);
        let found = found(&project, Method::TEXT_DOCUMENT_TYPE_DEFINITION);
        assert!(found.iter().any(|own| own == expected), "{script} {found:?}");
        project.close();
    }
}

/// A stub, the host that uses it and one that uses the component, in a test.
fn stubs(prefix: &str) -> String {
    format!(
        "import {{ Component, Directive, EventEmitter, Input, Output }} from '@angular/core'
import {{ Row, Sized }} from './page'
@Component({{ selector: 'app-row', template: '' }})
{prefix}class RowStub {{ @Input() size = ''; @Output() change = new EventEmitter<string>() }}
@Directive({{ selector: '[appSized]' }})
{prefix}class SizedStub {{ @Input() edges = '' }}
@Component({{ imports: [Row, Sized], template: `<app-row [size]=\"1\" /><p appSized [edges]=\"1\"></p>` }})
class Host {{}}
@Component({{ imports: [RowStub, SizedStub], template: `<app-row [size]=\"'a'\" (change)=\"1\" /><p appSized [edges]=\"'a'\"></p>` }})
class StubHost {{}}
"
    )
}

/// The line of the file's first `[size]` after `imports: [${first}`, with the cursor there.
fn marked_after(text: &str, first: &str, name: &str) -> String {
    let start = text.find(first).unwrap();
    let at = start + text[start..].find(name).unwrap() + 2;
    format!("{}/*|*/{}", &text[..at], &text[at..])
}

#[test]
fn stubs_in_tests() {
    for prefix in ["", "export "] {
        let spec = stubs(prefix);
        for (host, name, expected) in [
            ("imports: [RowStub", "size", "page.spec.ts:4:size"),
            ("imports: [RowStub", "change", "page.spec.ts:4:change"),
            ("imports: [RowStub", "app-row", "page.spec.ts:4:RowStub"),
            ("imports: [RowStub", "edges", "page.spec.ts:6:edges"),
            ("imports: [Row,", "size", "page.ts:5:size"),
            ("imports: [Row,", "app-row", "page.ts:5:Row"),
            ("imports: [Row,", "edges", "page.ts:3:edges"),
        ] {
            let marked = marked_after(&spec, host, name);
            let project =
                project(&[("page.html", "<app-row [size]=\"1\" />"), ("page.spec.ts", &marked)]);
            let found = found(&project, Method::TEXT_DOCUMENT_DEFINITION);
            assert_eq!(found, [expected], "{prefix}{host} {name}");
            project.close();
        }
    }
}

#[test]
fn references_and_renames_of_stubs() {
    let template = "<app-row [size]=\"1\" />";
    for prefix in ["", "export "] {
        let spec = stubs(prefix);
        let real = PAGE.replace("@Input() size", "@Input() si/*|*/ze");
        let stub = spec.replace("@Input() size", "@Input() si/*|*/ze");
        // A rename keeps the stub like what it stands in for.
        let all = [
            "page.html:1:size",
            "page.spec.ts:4:size",
            "page.spec.ts:7:size",
            "page.spec.ts:9:size",
            "page.ts:5:size",
        ];
        let of_real = vec!["page.html:1:size", "page.spec.ts:7:size", "page.ts:5:size"];
        let of_stub = vec!["page.spec.ts:4:size", "page.spec.ts:9:size"];
        for (page, spec, expected, renamed) in
            [(&*real, &*spec, of_real, all.to_vec()), (PAGE, &*stub, of_stub.clone(), of_stub)]
        {
            let project =
                project(&[("page.html", template), ("page.ts", page), ("page.spec.ts", spec)]);
            let mut found: Vec<String> =
                references(&project).iter().map(|own| own.replace("[size]", "size")).collect();
            found.sort();
            assert_eq!(found, expected, "{prefix}");
            let edit: lsproto::WorkspaceEdit =
                project.typed(Method::TEXT_DOCUMENT_RENAME, r#","newName":"wide""#);
            let mut lines = Vec::new();
            for (name, text) in project.apply(edit) {
                let changed = text.lines().enumerate().filter(|(_, line)| line.contains("wide"));
                let is_changed =
                    |line: &str| line.contains("@Input() wide") || line.contains("[wide]");
                lines.extend(
                    changed
                        .filter(|own| is_changed(own.1))
                        .map(|own| format!("{name}:{}:size", own.0 + 1)),
                );
            }
            lines.sort();
            assert_eq!(lines, renamed, "{prefix}");
            project.close();
        }
    }
}

/// Without `imports` a standalone component has nothing, and a name that is written in the decorator stays.
#[test]
fn names_that_stubs_do_not_have() {
    let host = "import { Component, Directive, EventEmitter, Input, Output } from '@angular/core'
@Directive({ selector: '[fancy]' })
class Fancy { @Output() click = new EventEmitter<number>(); @Input('size') size = 1; @Input() wide = 1 }
@Component({ standalone: true, template: `<p fancy (click)=\"1\"></p>` })
class Alone {}
@Component({ imports: [Fancy], template: `<p fancy [size]=\"1\" [wide]=\"1\"></p>` })
class Host {}
";
    for (name, expected) in [("click", 1), ("size", 1), ("wide", 2)] {
        let at = host.find(&format!(" {name} =")).unwrap() + 3;
        let marked = format!("{}/*|*/{}", &host[..at], &host[at..]);
        let project = project(&[("host.spec.ts", &marked)]);
        let edit: lsproto::WorkspaceEdit =
            project.typed(Method::TEXT_DOCUMENT_RENAME, r#","newName":"other""#);
        let changed = project.apply(edit);
        assert_eq!(changed[0].1.matches("other").count(), expected, "{name} {changed:?}");
        project.close();
    }
}

/// The last of the imports with the name is the one that Angular takes.
#[test]
fn pipes_with_the_same_name() {
    let host = "import { Component, Pipe } from '@angular/core'
@Pipe({ name: 'dup' })
export class Beta { transform(value: number): string { return '' } }
@Pipe({ name: 'dup' })
export class Alpha { transform(value: number): number { return 1 } }
@Component({ imports: [Alpha, Beta], template: `{{ 1 | du/*|*/p }}` })
export class Host {}
";
    let project = project(&[("host.ts", host)]);
    assert_eq!(found(&project, Method::TEXT_DOCUMENT_DEFINITION), ["host.ts:3:transform"]);
    project.close();
}

/// Only what is found in `node_modules` has the path that a link leads to.
#[test]
fn references_to_members_of_linked_files() {
    let kid = "import { Component, Input } from '@angular/core'
@Component({ selector: 'app-kid', template: '' })
export class Kid { @Input() size = 1 }
";
    let page = "import { Component } from '@angular/core'
import { Kid } from './kid'
@Component({ templateUrl: './page.html', imports: [Kid] })
export class Page { read(kid: Kid) { return kid.size } }
";
    let config = CONFIG.replacen('{', "{\"files\":[\"page.ts\"],", 1);
    let project = Project::new(&[
        ("package.json", PACKAGE),
        ("node_modules/@angular/core/index.d.ts", DECLARATIONS),
        ("tsconfig.json", &config),
        ("shared/kid.ts", kid),
        ("kid.ts", "link:/p/shared/kid.ts"),
        ("page.ts", page),
        ("page.html", "<app-kid [si/*|*/ze]=\"1\" />"),
    ]);
    let found = references(&project);
    assert!(found.contains(&"page.ts:4:size".to_string()), "{found:?}");
    project.close();
}
