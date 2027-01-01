//! Where the names in a template lead to, and what else uses them.

use tsrs_lsproto::{self as lsproto, Method};

use crate::angular_test::{DECLARATIONS, PACKAGE};
use crate::harness::Project;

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
