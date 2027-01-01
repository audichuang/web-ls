//! What the names in a template lead to: the class of an element or a directive, and the members that are its inputs and
//! outputs, whatever they are called in templates. The expected places are those of Angular's language server 22.3.4.

use tsrs_lsproto::{self as lsproto, Method};

use crate::angular_test::{LIBRARY, PACKAGE, VERSION};
use crate::harness::Project;
use crate::vue_test::CONFIG;

const PARTS: &str = "import { Component, Directive, EventEmitter, Input, Output, input, model, Pipe, TemplateRef } from '@angular/core'
@Directive()
export abstract class Listing { @Input() selectedId = ''; @Output() clearSelection = new EventEmitter<void>() }
/** Shows an error. */
@Component({ selector: 'app-banner', template: '' })
export class Banner extends Listing {
  @Input() context!: string
  @Input('aliased') own = 1
  private _rows: string[] = []
  @Input() get rows(): string[] { return this._rows }
  set rows(value: string[]) { this._rows = value }
  sig = input<number>(0)
  sigOwn = input<number>(0, { alias: 'sigAlias' })
  two = model<string>('')
  @Input() old = 1
  @Output() oldChange = new EventEmitter<number>()
  @Output('renamed') fired = new EventEmitter<number>()
}
@Directive({ selector: '[appTip]' })
export class Tip { @Input('appTip') text = ''; @Input() tipSide = 'left'; @Output() tipShown = new EventEmitter<boolean>() }
@Directive({})
export class Hosted { @Input() level = 1; @Output() sunk = new EventEmitter<number>() }
@Directive({ selector: '[appHost]', hostDirectives: [{ directive: Hosted, inputs: ['level: hostLevel'], outputs: ['sunk: hostSunk'] }] })
export class Host {}
@Directive({ selector: '[appUnless]' })
export class Unless { @Input() appUnless: any; @Input('appUnlessElse') other: any; constructor(template: TemplateRef<any>) {} }
@Pipe({ name: 'loud' })
export class LoudPipe { transform(value: string): string { return value } }
";
const CORE: &str = "export declare function Component(options: any): (target: any) => any
export declare function Directive(options?: any): (target: any) => any
export declare function Pipe(options: any): (target: any) => any
export declare function Input(options?: any): any
export declare function Output(options?: any): any
export declare class EventEmitter<T> { emit(value?: T): void; subscribe(next: (value: T) => void): void }
export interface InputSignal<T> { (): T }
export interface ModelSignal<T> { (): T; subscribe(next: (value: T) => void): void }
export declare function input<T>(value: T, options?: any): InputSignal<T>
export declare function model<T>(value: T, options?: any): ModelSignal<T>
export declare class TemplateRef<C> { context: C }
export declare const linkedSignal: any
";
/// In the form that packages have.
const TABLE: &str = r#"import * as i0 from '@angular/core';
export declare class BaseTable<T> { get dataSource(): T[]; set dataSource(value: T[]); static ɵdir: i0.ɵɵDirectiveDeclaration<BaseTable<any>, "[base-table]", never, { "dataSource": { "alias": "dataSource"; "required": false; }; }, {}, never, never, true, never>; }
export declare class Table<T> extends BaseTable<T> { sorted: i0.EventEmitter<string>; direction: string; static ɵcmp: i0.ɵɵComponentDeclaration<Table<any>, "table[mat-table]", never, { "direction": { "alias": "matSortDirection"; "required": false; }; }, { "sorted": "matSortChange"; }, never, never, true, never>; }
"#;

fn project(template: &str, parts: &str) -> Project {
    let page = "import { Component } from '@angular/core'
import { NgClass, UpperCasePipe } from '@angular/common'
import { Table } from '@angular/common/table'
import { Banner, Tip, Host, Unless, LoudPipe } from './parts'
@Component({ templateUrl: './page.html', imports: [NgClass, UpperCasePipe, Table, Banner, Tip, Host, Unless, LoudPipe] })
export class Page { text = 'x'; n = 1; list: string[] = []; go(value: any) {} }
";
    files(&[("page.html", template), ("page.ts", page), ("parts.ts", parts)])
}

fn files(own: &[(&str, &str)]) -> Project {
    files_with(CONFIG, own)
}

fn files_with(config: &str, own: &[(&str, &str)]) -> Project {
    let packages = [
        ("package.json", PACKAGE),
        ("tsconfig.json", config),
        ("node_modules/@angular/core/package.json", VERSION),
        ("node_modules/@angular/common/index.d.ts", LIBRARY),
        ("node_modules/@angular/core/index.d.ts", CORE),
        ("node_modules/@angular/common/table.d.ts", TABLE),
        (
            "node_modules/@angular/common/package.json",
            r#"{ "name": "@angular/common", "types": "index.d.ts", "exports": { ".": { "types": "./index.d.ts" }, "./table": { "types": "./table.d.ts" } }, "peerDependencies": { "@angular/core": "21" } }"#,
        ),
    ];
    Project::new(&[&packages, own].concat())
}

/// The name with the cursor in it, what hover says, and where the definitions are.
const NAMES: &[(&str, &str, &[&str])] = &[
    ("<app-/*|*/banner />", "class Banner", &["parts.ts:6:Banner"]),
    ("<app-banner></app-/*|*/banner>", "class Banner", &["parts.ts:6:Banner"]),
    ("<app-banner [con/*|*/text]=\"text\" />", "Banner.context: string", &["parts.ts:7:context"]),
    ("<app-banner con/*|*/text=\"a\" />", "Banner.context: string", &["parts.ts:7:context"]),
    ("<app-banner [ali/*|*/ased]=\"n\" />", "Banner.own: number", &["parts.ts:8:own"]),
    (
        "<app-banner [ro/*|*/ws]=\"list\" />",
        "Banner.rows: string[]",
        &["parts.ts:10:rows", "parts.ts:11:rows"],
    ),
    ("<app-banner [si/*|*/g]=\"n\" />", "Banner.sig: InputSignal<number>", &["parts.ts:12:sig"]),
    (
        "<app-banner [sig/*|*/Alias]=\"n\" />",
        "Banner.sigOwn: InputSignal<number>",
        &["parts.ts:13:sigOwn"],
    ),
    (
        "<app-banner [(tw/*|*/o)]=\"text\" />",
        "Banner.two: ModelSignal<string>",
        &["parts.ts:14:two"],
    ),
    (
        "<app-banner [(ol/*|*/d)]=\"n\" />",
        "Banner.old: number",
        &["parts.ts:15:old", "parts.ts:16:oldChange"],
    ),
    (
        "<app-banner (ren/*|*/amed)=\"go($event)\" />",
        "Banner.fired: EventEmitter<number>",
        &["parts.ts:17:fired"],
    ),
    (
        "<app-banner (clear/*|*/Selection)=\"go(1)\" />",
        "Listing.clearSelection: EventEmitter<void>",
        &["parts.ts:3:clearSelection"],
    ),
    (
        "<p [app/*|*/Tip]=\"text\"></p>",
        "Tip.text: string",
        &["parts.ts:20:Tip", "parts.ts:20:text"],
    ),
    ("<p appTip=\"a\" tip/*|*/Side=\"b\"></p>", "Tip.tipSide: string", &["parts.ts:20:tipSide"]),
    (
        "<p appTip (tip/*|*/Shown)=\"go($event)\"></p>",
        "Tip.tipShown: EventEmitter<boolean>",
        &["parts.ts:20:tipShown"],
    ),
    ("<p app/*|*/Host></p>", "class Host", &["parts.ts:24:Host"]),
    ("<p appHost [host/*|*/Level]=\"n\"></p>", "Hosted.level: number", &["parts.ts:22:level"]),
    (
        "<p appHost (host/*|*/Sunk)=\"go($event)\"></p>",
        "Hosted.sunk: EventEmitter<number>",
        &["parts.ts:22:sunk"],
    ),
    (
        "<p *app/*|*/Unless=\"n; else text\"></p>",
        "Unless.appUnless: any",
        &["parts.ts:26:Unless", "parts.ts:26:appUnless"],
    ),
    ("<p *appUnless=\"n; el/*|*/se text\"></p>", "Unless.other: any", &["parts.ts:26:other"]),
    (
        "{{ text | lo/*|*/ud }}",
        "LoudPipe.transform(value: string): string",
        &["parts.ts:28:transform"],
    ),
    (
        "{{ text | upper/*|*/case }}",
        "UpperCasePipe.transform(value: string): string",
        &["node_modules/@angular/common/index.d.ts:2:transform"],
    ),
    (
        "{{ `${text | lo/*|*/ud}!` }}",
        "LoudPipe.transform(value: string): string",
        &["parts.ts:28:transform"],
    ),
    (
        "@if (text | lo/*|*/ud; as own) {}",
        "LoudPipe.transform(value: string): string",
        &["parts.ts:28:transform"],
    ),
    (
        "<ta/*|*/ble mat-table></table>",
        "class Table<T>",
        &["node_modules/@angular/common/table.d.ts:3:Table"],
    ),
    (
        "<table mat-table [data/*|*/Source]=\"list\"></table>",
        "BaseTable<T>.dataSource: T[]",
        &[
            "node_modules/@angular/common/table.d.ts:2:dataSource",
            "node_modules/@angular/common/table.d.ts:2:dataSource",
        ],
    ),
    (
        "<table mat-table matSort/*|*/Direction=\"asc\"></table>",
        "Table<T>.direction: string",
        &["node_modules/@angular/common/table.d.ts:3:direction"],
    ),
    (
        "<table mat-table (matSort/*|*/Change)=\"go($event)\"></table>",
        "Table<T>.sorted: ",
        &["node_modules/@angular/common/table.d.ts:3:sorted"],
    ),
];

#[test]
fn hover_and_definition() {
    let mut problems = Vec::new();
    for &(template, hover, definitions) in NAMES {
        let project = project(template, PARTS);
        let found: lsproto::HoverOrNull = project.typed(Method::TEXT_DOCUMENT_HOVER, "");
        let (text, range) = found.hover.map_or_else(Default::default, |hover| {
            let text = hover.contents.markup_content.map_or_else(String::new, |own| own.value);
            (text, hover.range)
        });
        let marked = range.map_or("", |range| project.marked(range));
        // The range is the name in the template and not that in the class.
        let at = template.find("/*|*/").unwrap();
        let start =
            template[..at].rfind(|c: char| !c.is_alphanumeric() && c != '-').map_or(0, |i| i + 1);
        let is_marked =
            !marked.is_empty() && template.replace("/*|*/", "")[start..].starts_with(marked);
        if !text.contains(hover) || text.contains("__VLS_") || !is_marked {
            problems.push(format!("{template}: {text:?} at {marked:?}"));
        }
        let response: lsproto::DefinitionResponse =
            project.typed(Method::TEXT_DOCUMENT_DEFINITION, "");
        let found = project.show(response.locations);
        if found != definitions {
            problems.push(format!("{template}: {found:?}"));
        }
        project.close();
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn type_definition() {
    for (template, expected) in [
        ("<app-/*|*/banner />", "parts.ts:6:Banner"),
        ("<p app/*|*/Host></p>", "parts.ts:24:Host"),
        ("{{ text | lo/*|*/ud }}", "parts.ts:28:transform"),
        ("<p *app/*|*/Unless=\"n\"></p>", "parts.ts:26:Unless"),
        (
            "<p appTip (tip/*|*/Shown)=\"go($event)\"></p>",
            "node_modules/@angular/core/index.d.ts:6:EventEmitter",
        ),
    ] {
        let project = project(template, PARTS);
        let response: lsproto::DefinitionResponse =
            project.typed(Method::TEXT_DOCUMENT_TYPE_DEFINITION, "");
        assert_eq!(project.show(response.locations), [expected], "{template}");
        project.close();
    }
}

#[test]
fn references() {
    let references = |template: &str, parts: &str| {
        let project = project(template, parts);
        let response: lsproto::ReferencesResponse = project
            .typed(Method::TEXT_DOCUMENT_REFERENCES, r#","context":{"includeDeclaration":true}"#);
        let found = project.show(response.locations);
        project.close();
        found
    };
    for (template, expected) in [
        (
            "<app-banner [ali/*|*/ased]=\"n\" /><app-banner aliased=\"1\" /><p [aliased]=\"n\"></p>",
            vec!["page.html:1:aliased", "page.html:1:aliased", "parts.ts:8:own"],
        ),
        (
            "<p [app/*|*/Tip]=\"text\"></p>\n<p appTip=\"a\"></p>",
            vec!["page.html:1:appTip", "page.html:2:appTip", "parts.ts:20:text"],
        ),
        (
            "<p appHost [host/*|*/Level]=\"n\"></p>",
            vec!["page.html:1:hostLevel", "parts.ts:22:level"],
        ),
        ("<p *appUnless=\"n; el/*|*/se text\"></p>", vec!["page.html:1:else", "parts.ts:26:other"]),
        (
            "<table mat-table (matSort/*|*/Change)=\"go(1)\"></table>\n<table mat-table (matSortChange)=\"go(2)\"></table>",
            vec![
                "node_modules/@angular/common/table.d.ts:3:sorted",
                "page.html:1:matSortChange",
                "page.html:2:matSortChange",
            ],
        ),
    ] {
        assert_eq!(references(template, PARTS), expected, "{template}");
    }
    // From the class, too.
    let marked = PARTS.replace(" own = 1", " o/*|*/wn = 1");
    assert_eq!(
        references("<app-banner [aliased]=\"n\" />", &marked),
        ["page.html:1:aliased", "parts.ts:8:own"]
    );
}

#[test]
fn completion_has_inherited_members() {
    for (template, expected) in [
        ("<app-banner /*|*/ />", vec!["(clearSelection)", "[selectedId]", "[rows]", "[aliased]"]),
        ("<table mat-table /*|*/></table>", vec!["[dataSource]", "(matSortChange)"]),
        ("<p appHost /*|*/></p>", vec!["[hostLevel]", "(hostSunk)"]),
    ] {
        let project = project(template, PARTS);
        let response: lsproto::CompletionResponse =
            project.typed(Method::TEXT_DOCUMENT_COMPLETION, "");
        project.close();
        let items = response.list.map(|list| list.items).or(response.items).unwrap_or_default();
        for name in expected {
            assert!(items.iter().any(|item| item.label == name), "{template}: {name}");
        }
    }
}

/// Classes that say what they accept in other ways.
const FORMS: &str = "import { Component, Directive, EventEmitter, Input, Output, Pipe, TemplateRef } from '@angular/core'
import { Base as Renamed } from './barrel'
/** class Card */
@Directive()
export class Base { @Input('legacy') size = 0; @Input() value = 0 }
@Directive()
export class Wide { width = 0 }
@Component({ selector: 'app-card', template: '', inputs: ['width: wide'] })
export class  Card extends Wide { static value = ''; @Input() value = 1; @Input('big') Size = 1 }
@Component({ selector: 'app-editor', template: '' })
export class Editor extends Renamed { @Input('current') override size = 0; @Output() valueChange = new EventEmitter<number>() }
@Directive({ selector: 'button[uiMode=primary]' })
export class Primary {}
@Directive()
export class Mark { @Input() mark = '' }
@Directive({ hostDirectives: [{ directive: Mark, inputs: ['mark: seen'] }] })
export class WithMark {}
@Directive({ selector: '[deep]', hostDirectives: [WithMark] })
export class Deep {}
@Directive({ selector: 'button[hint]:not([disabled])' })
export class Hint {}
@Directive()
export class Rows { @Input('listOf') rows: any; constructor(template: TemplateRef<any>) {} }
@Directive({ selector: '[list][listOf]' })
export class List extends Rows { constructor(template: TemplateRef<any>) { super(template) } }
@Pipe({ name: 'loud' })
export class Loud { transform(value: string): string { return value } }
@Component({ selector: 'app-tree', template: '@if (n > 0) { <app-tree [depth]=\"n - 1\" /> }' })
export class Tree { @Input('depth') n = 0 }
@Directive({ selector: 'app-card[help]' })
export class Help {}
export class Plain { transform(value: string): string { return value } }
@Pipe({ name: 'echo' })
export class Echo extends Plain {}
@Directive({ selector: '[saved]' })
export class Saved { @Output() saved = new EventEmitter<void>() }
@Component({ selector: 'avatar', template: '' })
export class Avatar {}
@Directive()
export class Shows { @Input('show') condition: any; constructor(template: TemplateRef<any>) {} }
@Directive({ selector: 'ng-template[show]' })
export class Show extends Shows {}
@Directive({ selector: '[each][eachOf]' })
export class Each extends Rows { @Input('eachOf') items: any }
";
const BARREL: &str = "export { Base } from './forms'";
const USED: &str = "imports: [Help, Card, Editor, Primary, Deep, Hint, List, Loud, Tree, Echo, Saved, Avatar, Show, Each]";

fn forms(template: &str, inline: &str, forms: &str) -> Project {
    let page = format!(
        "import {{ Component }} from '@angular/core'
import {{ Card, Editor, Primary, Deep, Hint, List, Loud, Tree, Help, Echo, Saved, Avatar, Show, Each }} from './forms'
{inline}
@Component({{ templateUrl: './page.html', {USED} }})
export class Page {{ text = 'x'; n = 1; list: string[] = [] }}
"
    );
    files(&[
        ("page.html", template),
        ("page.ts", &page),
        ("forms.ts", forms),
        ("barrel.ts", BARREL),
    ])
}

#[test]
fn definition_of_other_forms() {
    for (template, expected) in [
        ("<app-ca/*|*/rd />", vec!["forms.ts:9:Card"]),
        ("<app-card [wi/*|*/de]=\"n\" />", vec!["forms.ts:7:width"]),
        ("<app-card [val/*|*/ue]=\"n\" />", vec!["forms.ts:9:value"]),
        ("<app-editor [leg/*|*/acy]=\"n\" />", vec![]),
        ("<app-editor [cur/*|*/rent]=\"n\" />", vec!["forms.ts:11:size"]),
        (
            "<app-editor [(val/*|*/ue)]=\"n\" />",
            vec!["forms.ts:11:valueChange", "forms.ts:5:value"],
        ),
        ("<button ui/*|*/Mode=\"primary\"></button>", vec!["forms.ts:13:Primary"]),
        ("<p deep [se/*|*/en]=\"text\"></p>", vec!["forms.ts:15:mark"]),
        (
            "<p *list=\"let x o/*|*/f list &amp;&amp; list\"></p>",
            vec!["forms.ts:23:rows", "forms.ts:25:List"],
        ),
        ("{{ /quiet|lo/*|*/ud/.test(text) }}", vec![]),
        ("<app-card legacy=\"quiet | lo/*|*/ud\" binding=\"a\" />", vec![]),
        ("<app-card binding=\"quiet | lo/*|*/ud\" />", vec![]),
        ("{{ text | ec/*|*/ho }}", vec!["forms.ts:34:Echo"]),
        ("<app-/*|*/card help />", vec!["forms.ts:31:Help", "forms.ts:9:Card"]),
    ] {
        let project = forms(template, "", FORMS);
        let response: lsproto::DefinitionResponse =
            project.typed(Method::TEXT_DOCUMENT_DEFINITION, "");
        assert_eq!(project.show(response.locations), expected, "{template}");
        project.close();
    }
    // The component comes first, and the directive that is in the template and not the class that it extends.
    let project = forms("<app-/*|*/card help />", "", FORMS);
    let found: lsproto::HoverOrNull = project.typed(Method::TEXT_DOCUMENT_HOVER, "");
    let text = found.hover.and_then(|hover| hover.contents.markup_content).unwrap().value;
    assert!(text.contains("class Card"), "{text}");
    project.close();
    let project = forms("<p *sh/*|*/ow=\"n\"></p>", "", FORMS);
    let response: lsproto::DefinitionResponse =
        project.typed(Method::TEXT_DOCUMENT_TYPE_DEFINITION, "");
    assert_eq!(project.show(response.locations), ["forms.ts:42:Show"]);
    project.close();
    let project = forms("<app-editor [(val/*|*/ue)]=\"n\" />", "", FORMS);
    let found: lsproto::HoverOrNull = project.typed(Method::TEXT_DOCUMENT_HOVER, "");
    let text = found.hover.and_then(|hover| hover.contents.markup_content).unwrap().value;
    assert!(text.contains("Base.value: number"), "{text}");
    project.close();
}

#[test]
fn references_of_other_forms() {
    let unfinished = format!(
        "@Component({{ template: '<textarea>' }}) export class First {{}}
@Component({{ {USED}, template: `<app-card [big]=\"1\" /><p *list=\"let x of a &amp;&amp; a\"></p>` }})
export class Second {{ a: any }}"
    );
    for (template, inline, name, expected) in [
        (
            "<button hint></button><button hint disabled></button><div hint></div>",
            "",
            "class Hi/*|*/nt",
            vec!["forms.ts:21:Hint", "page.html:1:hint", "page.ts:2:Hint", "page.ts:4:Hint"],
        ),
        (
            "<p *list=\"let x of list\"></p>",
            "",
            "'listOf') ro/*|*/ws",
            vec!["forms.ts:23:rows", "page.html:1:of"],
        ),
        (
            "<app-card [big]=\"1\" />",
            "",
            "'big') Si/*|*/ze",
            vec!["forms.ts:9:Size", "page.html:1:big"],
        ),
        ("", &unfinished, "'big') Si/*|*/ze", vec!["forms.ts:9:Size", "page.ts:4:big"]),
        ("", &unfinished, "'listOf') ro/*|*/ws", vec!["forms.ts:23:rows", "page.ts:4:of"]),
        (
            "<button (saved)=\"n\"></button>",
            "",
            "class Sa/*|*/ved",
            vec!["forms.ts:36:Saved", "page.html:1:saved", "page.ts:2:Saved", "page.ts:4:Saved"],
        ),
        (
            "<avatar></avatar>",
            "@Component({ template: '<textarea>' }) export class First {}
@Component({ imports: [Avatar], template: '<avatar></avatar>' }) export class Second {}",
            "class Ava/*|*/tar",
            vec![
                "forms.ts:38:Avatar",
                "page.html:1:avatar",
                "page.html:1:avatar",
                "page.ts:2:Avatar",
                "page.ts:4:Avatar",
                "page.ts:4:avatar",
                "page.ts:4:avatar",
                "page.ts:5:Avatar",
            ],
        ),
        (
            "<p *show=\"n\"></p>",
            "",
            "class Sh/*|*/ow ",
            vec!["forms.ts:42:Show", "page.html:1:show", "page.ts:2:Show", "page.ts:4:Show"],
        ),
        (
            "<p *each=\"let x of list\"></p>",
            "",
            "'eachOf') it/*|*/ems",
            vec!["forms.ts:44:items", "page.html:1:of"],
        ),
        (
            "",
            "",
            "'depth') n/*|*/ ",
            vec!["forms.ts:28:depth", "forms.ts:28:n", "forms.ts:28:n", "forms.ts:29:n"],
        ),
    ] {
        let marked = FORMS.replacen(&name.replace("/*|*/", ""), name, 1);
        assert_ne!(marked, FORMS, "{name}");
        let project = forms(template, inline, &marked);
        let response: lsproto::ReferencesResponse = project
            .typed(Method::TEXT_DOCUMENT_REFERENCES, r#","context":{"includeDeclaration":true}"#);
        assert_eq!(project.show(response.locations), expected, "{template} {name}");
        project.close();
    }
}

/// Each asks for the one before it twice: to follow all ways would not end.
#[test]
fn many_host_directives() {
    let mut parts = "import { Component, Directive, Input } from '@angular/core'
@Directive() export class D0 { @Input() a = 1 }
"
    .to_string();
    let directives = (1..40).map(|i| {
        let before = format!("{{ directive: D{}, inputs: ['a'] }}", i - 1);
        format!("@Directive({{ hostDirectives: [{before}, {before}] }}) export class D{i} {{}}\n")
    });
    parts.extend(directives);
    parts += "@Component({ selector: 'app-card', template: '', hostDirectives: [{ directive: D39, inputs: ['a'] }] })
export class Card {}
";
    let page = "import { Component } from '@angular/core'
import { Card } from './parts'
@Component({ templateUrl: './page.html', imports: [Card] })
export class Page {}
";
    let project = files(&[
        ("page.html", "<app-card [/*|*/a]=\"1\" />"),
        ("page.ts", page),
        ("parts.ts", &parts),
    ]);
    let response: lsproto::DefinitionResponse = project.typed(Method::TEXT_DOCUMENT_DEFINITION, "");
    assert_eq!(project.show(response.locations), ["parts.ts:2:a"]);
    project.close();
}

/// With `paths` it is not known which of the classes it is, so definition has both.
#[test]
fn classes_with_the_same_name() {
    let config = r#"{ "compilerOptions": { "strict": true, "module": "esnext", "moduleResolution": "bundler", "target": "esnext", "experimentalDecorators": true, "paths": { "@app/*": ["./*"] } } }"#;
    let one = "import { Component, Input } from '@angular/core'
@Component({ selector: 'app-card', template: '' })
export class Card { @Input() size = 0 }
";
    let page = "import { Component } from '@angular/core'
import { Card } from '@app/a'
@Component({ templateUrl: './page.html', imports: [Card] })
export class Page {}
";
    let own = [
        ("page.html", "<app-card [si/*|*/ze]=\"1\" />"),
        ("page.ts", page),
        ("a.ts", one),
        ("b.ts", one),
    ];
    let project = files_with(config, &own);
    let response: lsproto::DefinitionResponse = project.typed(Method::TEXT_DOCUMENT_DEFINITION, "");
    assert_eq!(project.show(response.locations), ["a.ts:3:size", "b.ts:3:size"]);
    project.close();
}
