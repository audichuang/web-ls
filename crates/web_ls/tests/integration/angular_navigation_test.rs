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
            ("node_modules/card", "symlink:/p/node_modules/.pnpm/card@1.0.0/node_modules/card"),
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
    let response: lsproto::DefinitionResponse = project.typed(method, "");
    project.show(response.locations)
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
    let renamed = project.request(Method::TEXT_DOCUMENT_RENAME, r#","newName":"other""#);
    assert_eq!(renamed.unwrap(), tsrs_lsproto::Value::Null);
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
