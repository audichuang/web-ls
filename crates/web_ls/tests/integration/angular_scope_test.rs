//! What the templates of a component can use depends on what the component, or the module that declares it, imports.

use crate::harness::Project;
use crate::vue_test::{CONFIG, current_errors, errors};

const CORE: &str = "
export declare const ɵINPUT_SIGNAL_BRAND_WRITE_TYPE: unique symbol
export interface InputSignalWithTransform<T, W> { (): T; [ɵINPUT_SIGNAL_BRAND_WRITE_TYPE]: W }
export interface InputSignal<T> extends InputSignalWithTransform<T, T> {}
export interface Signal<T> { (): T }
export interface WritableSignal<T> extends Signal<T> { set(value: T): void }
export interface ModelSignal<T> extends InputSignal<T> { set(value: T): void; subscribe(next: (value: T) => void): void }
export interface Type<T> extends Function { new (...args: any[]): T }
export interface ModuleWithProviders<T> { ngModule: Type<T> }
export declare class EventEmitter<T> { emit(value?: T): void }
export declare const input: { <T>(value: T, options?: { alias?: string }): InputSignal<T>; required<T>(options?: { alias?: string }): InputSignal<T> }
export declare const model: { <T>(value: T): ModelSignal<T>; required<T>(): ModelSignal<T> }
export declare function Component(options: any): (target: any) => any
export declare function Directive(options?: any): (target: any) => any
export declare function NgModule(options: any): (target: any) => any
export declare function Pipe(options: any): (target: any) => any
export declare function Input(options?: any): (target: any, key: string) => void
export declare function Output(options?: any): (target: any, key: string) => void
export declare function forwardRef(type: () => any): any
export declare const CUSTOM_ELEMENTS_SCHEMA: any
export declare const NO_ERRORS_SCHEMA: any
";
/// Since Angular 19 components are standalone if they do not say so.
const LATEST: &str = "export declare const linkedSignal: any\n";

const COMMON: &str = "import * as i0 from '@angular/core'
export declare class NgClass { set ngClass(value: any); static ɵdir: i0.ɵɵDirectiveDeclaration<NgClass, \"[ngClass]\", never, { \"ngClass\": { \"alias\": \"ngClass\"; \"required\": false; }; }, {}, never, never, true, never>; }
export declare class UpperCasePipe { transform(value: string): string; static ɵpipe: i0.ɵɵPipeDeclaration<UpperCasePipe, \"uppercase\", true>; }
export declare class CommonModule { static ɵmod: i0.ɵɵNgModuleDeclaration<CommonModule, never, [typeof NgClass, typeof UpperCasePipe], [typeof NgClass, typeof UpperCasePipe]>; }
";
/// A package whose parts are in a file of their own, with shorter names.
const UI: &str = "import * as i1 from './parts'
import { F as FormModule } from './parts'
import * as i0 from '@angular/core'
export declare const UI: readonly [typeof i1.B, typeof FormModule]
export declare class UiModule { static forRoot(): i0.ModuleWithProviders<UiModule>; static forChild(): any; static ɵmod: i0.ɵɵNgModuleDeclaration<UiModule, never, never, [typeof i1.B, typeof FormModule]>; }
export { F as Form, F as FormModule, B as Button, Bar } from './parts'
";
const PARTS: &str = "import * as i0 from '@angular/core'
declare class Button { tone: string; static ɵcmp: i0.ɵɵComponentDeclaration<Button, \"ui-button\", never, { \"tone\": { \"alias\": \"tone\"; \"required\": true; }; }, {}, never, never, true, [{ directive: typeof Ripple; inputs: { \"uiRipple\": \"ripple\"; }; outputs: {}; }]>; }
declare class Bar { protected static ngAcceptInputType_flat: boolean | ''; flat: boolean; static ɵcmp: i0.ɵɵComponentDeclaration<Bar, \"ui-bar\", never, { \"flat\": { \"alias\": \"flat\"; \"required\": false; }; }, {}, never, never, true, never>; }
declare class Ripple { uiRipple: number; static ɵdir: i0.ɵɵDirectiveDeclaration<Ripple, \"[uiRipple]\", never, { \"uiRipple\": { \"alias\": \"uiRipple\"; \"required\": false; }; }, {}, never, never, true, never>; }
declare class Form { formTone: string; static ɵdir: i0.ɵɵDirectiveDeclaration<Form, \"form:not([plain])\", never, { \"formTone\": { \"alias\": \"formTone\"; \"required\": false; }; }, {}, never, never, false, never>; }
declare class FormModule { static ɵmod: i0.ɵɵNgModuleDeclaration<FormModule, [typeof Form], never, [typeof Form]>; }
export { Button as B, FormModule as F, Ripple, Bar, Form as ɵForm }
";

const PARTS_OF_PROJECT: &str = "import { Component, Directive, EventEmitter, Input, NgModule, Output, Pipe, input, model } from '@angular/core'
@Component({ selector: 'app-card', template: '', standalone: true })
export class Card { @Input() title = ''; @Input({ alias: 'size' }) width = 1; @Output() picked = new EventEmitter<number>() }
@Component({ selector: 'app-user', template: '', standalone: true })
export class User { @Input({ required: true }) id!: number; name = input.required<string>(); page = model.required<number>() }
@Component({ selector: 'app-admin', template: '', standalone: true })
export class Admin extends User { rights = input.required<string>(); @Input() override id = 1 }
@Directive({ selector: '[appTip]', standalone: true })
export class Tip { @Input({ required: true }) appTip!: string; @Input() tipSize = 1 }
@Directive({ selector: '[appMark]', standalone: true })
export class Mark { @Input({ required: true }) appMark!: string; @Input() color = ''; @Output() marked = new EventEmitter<number>() }
@Component({ selector: 'app-host', template: '', standalone: true, hostDirectives: [Tip, { directive: Mark, inputs: ['appMark: mark'], outputs: ['marked: hostMarked'] }] })
export class Host { @Input() own = '' }
@Directive({ standalone: true, hostDirectives: [{ directive: Mark, inputs: ['appMark: mark', 'color'] }] })
export class WithMark { @Input() hidden = 1 }
@Directive({ selector: '[appDeep]', standalone: true, hostDirectives: [WithMark] })
export class Deep {}
@Directive({ selector: '[appDeeper]', standalone: true })
export class Deeper extends Deep {}
@Directive({ selector: '[appListed]', standalone: true, inputs: ['size', 'tone: listedTone'] })
export class Listed { size = 1; tone = '' }
@Pipe({ name: 'shout', standalone: true })
export class ShoutPipe { transform(value: string): string { return value } }
@NgModule({ imports: [Card], exports: [Card, ShoutPipe] })
export class PartsModule {}
@NgModule({ exports: [PartsModule, Outer] })
export class Outer {}
export const SHARED = [Card, PartsModule] as const
";
/// Another component with the selector of `Card`.
const OTHER: &str = "import { Component, Input } from '@angular/core'
@Component({ selector: 'app-card', template: '', standalone: true })
export class Card { @Input() title = 1; @Input() other = 1 }
export const PLAIN = [Card, 'text']
";

fn project(core: &str, imports: &str, options: &str, files: &[(&str, &str)]) -> Project {
    let page = format!(
        "import {{ Component, CUSTOM_ELEMENTS_SCHEMA, NO_ERRORS_SCHEMA, forwardRef }} from '@angular/core'
import {{ CommonModule, NgClass, UpperCasePipe }} from '@angular/common'
import {{ Bar, Button, Form, FormModule, UI, UiModule }} from '@scope/ui'
import * as parts from './parts'
import {{ Card, Card as Renamed, User, Admin, Tip, Mark, Host, Deep, Deeper, Listed, ShoutPipe, PartsModule, Outer, SHARED }} from './parts'
import {{ Card as OtherCard, PLAIN }} from './other'
import {{ Missing }} from './missing'
const LOCAL = [Card, [User]]
@Component({{ templateUrl: './page.html', imports: [{imports}]{options} }})
export class Page {{ text = ''; count = 1 }}
"
    );
    let config =
        CONFIG.replacen('{', "{\"angularCompilerOptions\": { \"strictTemplates\": true }, ", 1);
    let mut all = vec![
        ("node_modules/@angular/core/index.d.ts", core),
        ("node_modules/@angular/common/index.d.ts", COMMON),
        ("node_modules/@scope/ui/index.d.ts", UI),
        ("node_modules/@scope/ui/parts.d.ts", PARTS),
        ("tsconfig.json", &config),
        ("page.ts", &page),
        ("parts.ts", PARTS_OF_PROJECT),
        ("other.ts", OTHER),
    ];
    all.extend_from_slice(files);
    Project::new(&all)
}

fn found(imports: &str, options: &str, template: &str) -> Vec<String> {
    let template = format!("/*|*/{template}\n");
    let core = format!("{CORE}{LATEST}");
    errors(project(&core, imports, options, &[("page.html", &template)]))
}

#[test]
fn pipes_by_import() {
    let shout = "{{ text | shout }}";
    let both = "{{ text | uppercase }}{{ text | shout }}<!-- {{ text | nope }} -->";
    for (imports, template, expected) in [
        ("ShoutPipe", shout, vec![]),
        ("Outer", shout, vec![]),
        ("...SHARED", shout, vec![]),
        ("PartsModule", both, vec!["8004 uppercase"]),
        ("CommonModule", both, vec!["8004 shout"]),
        ("Card", "{{ text | nope }}", vec!["8004 nope"]),
        // What is not known can have anything.
        ("Missing", "{{ text | nope }}", vec![]),
        ("UiModule.forChild()", "{{ text | nope }}", vec![]),
    ] {
        assert_eq!(found(imports, "", template), expected, "{imports}: {template}");
    }
}

/// Everything that a component in `imports` brings.
const ALL: &str =
    "Card, User, Admin, Tip, Mark, Host, Deep, Deeper, Listed, ShoutPipe, NgClass, UiModule";

#[test]
fn unknown_names() {
    for (template, expected) in [
        ("<app-card [title]=\"text\" [size]=\"1\" (picked)=\"count = $event\" />", vec![]),
        ("<app-card [titel]=\"text\" width=\"1\" />", vec!["8002 titel"]),
        ("<app-card [(titel)]=\"text\" tone=\"{{ text }}\" />", vec!["8002 titel", "8002 tone"]),
        (
            "<app-crad [title]=\"text\"></app-crad><nothing />",
            vec!["8001 app-crad", "8001 nothing"],
        ),
        (
            "<app-card [hidden]=\"true\" [id]=\"text\" [class.a]=\"1\" [attr.b]=\"1\" [style.top.px]=\"1\" />",
            vec![],
        ),
        (
            "<p [ngClass]=\"text\" [innerHtml]=\"text\" [tabindex]=\"1\" [class]=\"text\" [nope]=\"1\"></p>",
            vec!["8002 nope"],
        ),
        ("<ng-container [title]=\"text\" [ngClass]=\"text\"></ng-container>", vec!["8002 title"]),
        (
            "<svg viewBox=\"0 0 1 1\"><linearGradient /><circle [attr.r]=\"1\" [cy]=\"1\" /></svg>",
            vec![],
        ),
        ("<svg><rect /><polygon [nope]=\"1\" /></svg><math><mi>x</mi></math>", vec!["8002 nope"]),
        ("<p [tipSize]=\"1\"></p><p appTip=\"a\" [tipSize]=\"1\"></p>", vec!["8002 tipSize"]),
        ("<p appListed [size]=\"1\" [listedTone]=\"text\" [tone]=\"1\"></p>", vec!["8002 tone"]),
        (
            "<input [value]=\"text\" [readonly]=\"true\" [checkd]=\"true\"><label [for]=\"text\"></label>",
            vec!["8002 checkd"],
        ),
        // Angular knows more of these in some versions than in others.
        (
            "<p [aria-label]=\"text\" data-a=\"{{ text }}\" [elementTiming]=\"1\"></p><marquee></marquee>",
            vec![],
        ),
        // The types of the DOM do not have these elements, so nothing is known about their properties.
        (
            "<param [value]=\"text\"><font [color]=\"text\"></font><svg [zoomAndPan]=\"text\"><image [decoding]=\"text\" /></svg>",
            vec![],
        ),
        // Without a directive for the form there is no such input.
        (
            "<form [formTone]=\"text\"></form><form plain [formTone]=\"text\"></form>",
            vec!["8002 formTone"],
        ),
        (
            "@if (count) { <app-crad /> }<ng-template><p [nope]=\"1\"></p></ng-template>",
            vec!["8001 app-crad", "8002 nope"],
        ),
    ] {
        let mut found = found(ALL, "", template);
        let mut expected = expected;
        found.retain(|error| !error.starts_with("8008"));
        found.sort();
        expected.sort_unstable();
        assert_eq!(found, expected, "{template}");
    }
}

#[test]
fn missing_inputs() {
    for (template, expected) in [
        ("<app-user />", vec!["8008 app-user"]),
        ("<app-user [id]=\"1\" name=\"a\" [(page)]=\"count\" />", vec![]),
        ("<app-user [id]=\"1\" name=\"a\" />", vec!["8008 app-user"]),
        // A class that declares an input again decides whether it is required.
        ("<app-admin name=\"a\" [page]=\"1\" rights=\"a\" />", vec![]),
        ("<app-admin rights=\"a\" [page]=\"1\" />", vec!["8008 app-admin"]),
        ("<p appTip></p><p [appTip]=\"text\"></p><p appTip=\"{{ text }}\"></p>", vec![]),
        ("<app-card /><p></p>", vec![]),
        ("<ui-button /><ui-button tone=\"a\" />", vec!["8008 ui-button"]),
        // Those of a host directive have the names that the component gives them.
        ("<app-host />", vec!["8008 app-host"]),
        ("<app-host mark=\"a\" />", vec![]),
    ] {
        assert_eq!(found(ALL, "", template), expected, "{template}");
    }
}

#[test]
fn host_directives() {
    for (template, expected) in [
        ("<app-host [mark]=\"text\" [own]=\"text\" (hostMarked)=\"count = 1\" />", vec![]),
        (
            "<app-host mark=\"a\" [appMark]=\"text\" [color]=\"text\" />",
            vec!["8002 appMark", "8002 color"],
        ),
        // Those that a host directive has itself.
        ("<p appDeep [mark]=\"text\" [color]=\"text\"></p>", vec![]),
        ("<p appDeeper mark=\"a\" [color]=\"text\"></p>", vec![]),
        ("<p appDeep [appMark]=\"text\"></p>", vec!["8002 appMark", "8008 p"]),
        ("<p appDeeper [hidden]=\"1\" [marked]=\"1\"></p>", vec!["8002 marked", "8008 p"]),
        ("<ui-button tone=\"a\" [ripple]=\"1\" />", vec![]),
        ("<ui-button tone=\"a\" [uiRipple]=\"1\" />", vec!["8002 uiRipple"]),
    ] {
        let mut found = found(ALL.replace("Tip, Mark, ", "").as_str(), "", template);
        found.sort();
        assert_eq!(found, expected, "{template}");
    }
}

/// Each template is wrong if the scope is known and does not have the class.
#[test]
fn ways_to_import() {
    let card = "<app-card [title]=\"text\" />";
    for (imports, template, expected) in [
        ("Card", card, vec![]),
        ("OtherCard", "<app-card [other]=\"1\" [size]=\"1\" />", vec!["8002 size"]),
        ("Renamed", card, vec![]),
        ("parts.Card", card, vec![]),
        ("forwardRef(() => Card)", card, vec![]),
        ("PartsModule", card, vec![]),
        ("Outer", card, vec![]),
        ("SHARED", card, vec![]),
        ("...SHARED", card, vec![]),
        ("LOCAL", card, vec![]),
        ("...LOCAL", "<app-user />", vec!["8008 app-user"]),
        ("User", card, vec!["8001 app-card"]),
        ("CommonModule", card, vec!["8001 app-card"]),
        ("CommonModule", "<p [ngClass]=\"text\">{{ text | uppercase }}</p>", vec![]),
        ("PartsModule", "{{ text | shout }}{{ text | uppercase }}", vec!["8004 uppercase"]),
        ("NgClass", "{{ text | shout }}", vec!["8004 shout"]),
        (
            "ShoutPipe",
            "{{ (text | shout).nope }}<!-- {{ text | uppercase }} -->",
            vec!["2339 nope"],
        ),
        ("UiModule", "<ui-button [tone]=\"text\" /><form [formTone]=\"text\"></form>", vec![]),
        ("UiModule.forRoot()", "<ui-button tone=\"a\" /><app-card />", vec!["8001 app-card"]),
        ("...UI", "<ui-button tone=\"a\" /><app-card />", vec!["8001 app-card"]),
        ("Button", "<ui-button tone=\"a\" /><app-card />", vec!["8001 app-card"]),
        ("FormModule", "<form [formTone]=\"text\"></form><ui-button />", vec!["8001 ui-button"]),
        // The package has two names for it.
        ("Form", "<form [formTone]=\"text\"></form><ui-button />", vec!["8001 ui-button"]),
        // What is not known can have anything, and the other checks stay.
        ("Missing, Card", "<app-user [id]=\"text\" /><app-crad />", vec!["2345 text"]),
        ("UiModule.forChild()", "<app-card /><app-crad [a]=\"1\" />{{ text | nope }}", vec![]),
        ("Missing", "<app-card /><app-crad [a]=\"1\" />{{ text | nope }}", vec![]),
        ("...PLAIN", "<app-crad [a]=\"1\" />", vec![]),
        ("...(1 ? [Card] : [])", "<app-crad [a]=\"1\" />", vec![]),
        ("Page", "<app-crad />", vec!["8001 app-crad"]),
    ] {
        assert_eq!(found(imports, "", template), expected, "{imports}: {template}");
    }
}

#[test]
fn schemas() {
    let template = "<my-element [a]=\"1\" /><p [b]=\"1\"></p><ng-container [c]=\"1\" /><nothing />";
    for (options, expected) in [
        ("", vec!["8001 my-element", "8001 nothing", "8002 a", "8002 b", "8002 c"]),
        (", schemas: [CUSTOM_ELEMENTS_SCHEMA]", vec!["8001 nothing", "8002 b", "8002 c"]),
        (", schemas: [NO_ERRORS_SCHEMA]", vec![]),
        (", schemas: SCHEMAS", vec![]),
        (", schemas: []", vec!["8001 my-element", "8001 nothing", "8002 a", "8002 b", "8002 c"]),
        // Options that are written elsewhere can have a schema.
        (", ...OPTIONS", vec![]),
    ] {
        let mut found = found("Card", options, template);
        found.sort();
        assert_eq!(found, expected, "{options}");
    }
}

#[test]
fn declared_in_modules() {
    let module = |lists: &str| {
        format!(
            "import {{ NgModule, CUSTOM_ELEMENTS_SCHEMA }} from '@angular/core'
import {{ Page }} from './page'
import {{ Card, PartsModule }} from './parts'
const OWN = [Page]
@NgModule({{ {lists} }})
export class AppModule {{}}
"
        )
    };
    let template = "/*|*/<app-card [titel]=\"text\" /><app-user />{{ text | shout }}";
    let core = format!("{CORE}{LATEST}");
    let all = vec!["8002 titel", "8001 app-user", "8004 shout"];
    for (core, options, lists, expected) in [
        (
            CORE,
            "",
            "declarations: [Page], imports: [PartsModule]",
            vec!["8002 titel", "8001 app-user"],
        ),
        (CORE, "", "declarations: OWN, imports: [Card]", all.clone()),
        (&*core, ", standalone: false", "declarations: [...OWN], imports: [Card]", all.clone()),
        (
            CORE,
            "",
            "declarations: [Page], imports: [Card], schemas: [CUSTOM_ELEMENTS_SCHEMA]",
            vec!["8004 shout"],
        ),
        // The component is not a part of the module.
        (CORE, "", "imports: [Card]", vec![]),
        (
            &core,
            "",
            "imports: [PartsModule]",
            vec!["8001 app-card", "8002 titel", "8001 app-user", "8004 shout"],
        ),
        // What it imports counts, but the module does not say all.
        (CORE, "", "declarations: [Page], imports: [Card, Missing]", vec![]),
    ] {
        let module = module(lists);
        let files = [("page.html", template), ("app.module.ts", &*module)];
        let mut found = errors(project(core, "", options, &files));
        let mut expected = expected;
        found.sort();
        expected.sort_unstable();
        assert_eq!(found, expected, "{options} {lists}");
    }
}

#[test]
fn messages() {
    let core = format!("{CORE}{LATEST}");
    let template = "/*|*/<app-user [titel]=\"1\" /><app-crad />{{ text | nope }}";
    let project = project(&core, "User", "", &[("page.html", template)]);
    let report: tsrs_lsproto::RelatedFullDocumentDiagnosticReport =
        project.typed(tsrs_lsproto::Method::TEXT_DOCUMENT_DIAGNOSTIC, "");
    let mut messages: Vec<String> =
        report.items.into_iter().filter_map(|item| item.message.string).collect();
    messages.sort();
    assert_eq!(
        messages,
        [
            "'app-crad' is not a known element.",
            "Can't bind to 'titel' since it isn't a known property of 'app-user'.",
            "No pipe found with name 'nope'.",
            "Required inputs 'id', 'name', 'page' from component User must be specified.",
        ]
    );
    project.close();
}

/// Inputs that cannot be read here can have any name, and a selector that cannot be read any element.
#[test]
fn what_is_not_known() {
    for (class, template, expected) in [
        (
            "@Component({ selector: 'app-a', template: '' }) export class A extends mixin(Object) {}",
            "<app-a [b]=\"1\" />",
            vec![],
        ),
        (
            "@Component({ selector: 'app-a', template: '' }) export class A extends Base {}",
            "<app-a [b]=\"1\" />",
            vec!["8002 b"],
        ),
        (
            "@Component({ selector: 'app-a', template: '', ...OPTIONS }) export class A {}",
            "<app-a [b]=\"1\" />",
            vec![],
        ),
        (
            "@Component({ selector: 'app-a', template: '', inputs: NAMES }) export class A {}",
            "<app-a [b]=\"1\" />",
            vec![],
        ),
        (
            "@Component({ selector: 'app-a', template: '' }) export class A { @Input(NAME) c = 1 }",
            "<app-a [b]=\"1\" />",
            vec![],
        ),
        (
            "@Component({ selector: 'app-a', template: '', hostDirectives: LIST }) export class A {}",
            "<app-a [b]=\"1\" />",
            vec![],
        ),
        ("@Component({ selector: NAME, template: '' }) export class A {}", "<app-b />", vec![]),
        ("@Pipe({ name: NAME }) export class A {}", "{{ 1 | b }}", vec![]),
        ("export const NAME = 'app-a'\n@Component({ selector: NAME, template: '' }) export class A {}".replace("NAME", "OWN").leak(), "<app-a [b]=\"1\" /><app-b />", vec!["8002 b", "8001 app-b"]),
        // One that other modules cannot name has inputs, too.
        (
            "@Component({ selector: 'app-a', template: '' }) class A { @Input() b = 1 }\n@NgModule({ exports: [A] }) export class M {}",
            "<app-a [b]=\"'a'\" [c]=\"1\" />",
            vec!["8002 c"],
        ),
    ] {
        let source = format!(
            "import {{ Component, Input, NgModule, Pipe }} from '@angular/core'
declare function mixin(base: any): any
declare const OPTIONS: any, NAMES: any, NAME: any, LIST: any
class Base {{}}
{class}
"
        );
        let imported = if class.contains("class M") { "M" } else { "A" };
        let page = format!(
            "import {{ Component }} from '@angular/core'
import {{ {imported} }} from './a'
@Component({{ templateUrl: './page.html', imports: [{imported}] }})
export class Page {{}}
"
        );
        let core = format!("{CORE}{LATEST}");
        let template = format!("/*|*/{template}\n");
        let project = Project::new(&[
            ("node_modules/@angular/core/index.d.ts", &core),
            ("tsconfig.json", CONFIG),
            ("a.ts", &source),
            ("page.ts", &page),
            ("page.html", &template),
        ]);
        assert_eq!(errors(project), expected, "{class}");
    }
}

/// Correct code that says less directly what it declares, or that Angular reads in a way of its own.
#[test]
fn unusual_declarations() {
    let loops = [
        ("loop-a.ts", "export * from './loop-b'\nexport * from './loop-c'\n"),
        ("loop-b.ts", "export * from './loop-a'\nexport * from './loop-c'\n"),
        ("loop-c.ts", "export * from './loop-a'\nexport * from './loop-b'\n"),
        ("loops.ts", "export * from './loop-a'\nexport * from './parts'\n"),
    ];
    for (declared, template, expected) in [
        (
            "@Component({ selector: 'app-a', template: '' }) export class A { @In() b = 1; c = field(1); @ng.Input() d = 1 }",
            "<app-a [b]=\"1\" [c]=\"1\" [d]=\"1\" />",
            vec![],
        ),
        (
            "const MORE = { alias: 'b' }
@Component({ selector: 'app-a', template: '' }) export class A { @Input({ ...MORE, required: true }) c!: string }",
            "<app-a b=\"a\" />",
            vec![],
        ),
        (
            "@Component({ selector: 'app-a', template: '' }) export class A { b = input({ alias: 'c' }); d = input(1, { alias: 'e' }) }",
            "<app-a [b]=\"{ alias: 'a' }\" [e]=\"1\" /><app-a [d]=\"1\" />",
            vec!["8002 d"],
        ),
        (
            "@Component({ template: '' }) export class A { @Input() b = 1 }",
            "<ng-component [b]=\"1\"></ng-component>",
            // The page has no selector either.
            vec!["8023 ng-component"],
        ),
        (
            "const inputs = ['b: c']
@Directive() export class B { @Input() b = 1 }
@Component({ selector: 'app-a', template: '', hostDirectives: [{ directive: B, inputs }] }) export class A {}",
            "<app-a [c]=\"1\" />",
            vec![],
        ),
        (
            "const inputs = ['b']
@Component({ selector: 'app-a', template: '', inputs }) export class A { b = 1 }",
            "<app-a [b]=\"1\" />",
            vec![],
        ),
        (
            "const MORE = { alias: 'c' }
@Component({ selector: 'app-a', template: '', inputs: [{ name: 'b', ...MORE }] }) export class A { b = 1 }",
            "<app-a [c]=\"1\" />",
            vec![],
        ),
        // What a list or a constant says about a host directive is not read.
        (
            "@Directive() export class B { @Input() b = 1 }
const HOST = { directive: B, inputs: ['b: c'] }
@Component({ selector: 'app-a', template: '', hostDirectives: [HOST] }) export class A {}",
            "<app-a [c]=\"1\" />",
            vec![],
        ),
        (
            "@Directive() export class B { @Input() b = 1 }
const HOSTS = [{ directive: B, inputs: ['b: c'] }]
@Component({ selector: 'app-a', template: '', hostDirectives: [...HOSTS] }) export class A {}",
            "<app-a [c]=\"1\" />",
            vec![],
        ),
        // `ref-` is another way to write `#`.
        (
            "@Directive({ selector: '[ref-b], [c]' }) export class A { @Input({ required: true }) d!: string }",
            "<p c d=\"a\"></p><p ref-b></p>",
            vec![],
        ),
        (
            "export const A = []",
            "{{ /a|b|c/.test('a') && !/d|e/.test('a') }}{{ 4 / 2 | f }}",
            vec!["8004 f"],
        ),
        // Those that lead to themselves are wrong, but one can be about to be changed.
        (
            "@Component({ selector: 'app-a', template: '', hostDirectives: [forwardRef(() => A), forwardRef(() => A)] }) export class A {}",
            "<app-a [b]=\"1\" />",
            vec!["8002 b"],
        ),
        (
            "@Component({ selector: 'app-a', template: '' }) export class A extends A {}",
            "<app-a [b]=\"1\" />",
            vec![],
        ),
        ("export const A: any[] = [A, A]", "<app-a />", vec!["8001 app-a"]),
        // The method of an instance is another one.
        (
            "@Component({ selector: 'app-c', template: '' }) export class C {}
@NgModule({}) export class Empty {}
@NgModule({ exports: [C] }) export class M {
  forRoot(): ModuleWithProviders<Empty> { return { ngModule: Empty } }
  static forRoot(): ModuleWithProviders<M> { return { ngModule: M } }
}
export const A = [M.forRoot()]",
            "<app-c />",
            vec![],
        ),
        ("export { Card as A } from './loops'", "<app-card /><app-crad />", vec!["8001 app-crad"]),
        (
            "export const A = []",
            "<p ngNonBindable [id]=\"1\"><span [b]=\"1\" c=\"{{ 1 | d }}\">{{ 1 | e }}</span><app-crad /></p>{{ 1 | f }}",
            vec!["8001 app-crad", "8004 f"],
        ),
        (
            "export const A = []",
            "<svg><lineargradient></lineargradient><clippath></clippath></svg>",
            vec![],
        ),
    ] {
        let source = format!(
            "import * as ng from '@angular/core'
import {{ Component, Directive, Input as In, input as field }} from '@angular/core'
{declared}
"
        );
        let source = if declared.contains("@In()") {
            source
        } else {
            format!("import {{ Component, Directive, Input, ModuleWithProviders, NgModule, forwardRef, input }} from '@angular/core'\n{declared}\n")
        };
        let page = "import { Component } from '@angular/core'
import { A } from './a'
@Component({ templateUrl: './page.html', imports: [A] })
export class Page {}
";
        let core = format!("{CORE}{LATEST}");
        let template = format!("/*|*/{template}\n");
        let mut files = vec![
            ("node_modules/@angular/core/index.d.ts", &*core),
            ("tsconfig.json", CONFIG),
            ("a.ts", &source),
            ("parts.ts", PARTS_OF_PROJECT),
            ("page.ts", page),
            ("page.html", &template),
        ];
        files.extend(loops);
        assert_eq!(errors(Project::new(&files)), expected, "{declared}");
    }
}

/// The module that declares a component is found after a list that has itself.
#[test]
fn modules_after_endless_lists() {
    let module = "import { NgModule } from '@angular/core'
import { Page } from './page'
const LOOP: any[] = [LOOP, LOOP]
@NgModule({ declarations: [LOOP, Page] })
export class AppModule {}
";
    let files = [("page.html", "/*|*/<app-crad />"), ("app.module.ts", module)];
    let found = errors(project(CORE, "", "", &files));
    assert_eq!(found, ["8001 app-crad"]);
    // A shorthand can have any value.
    let core = format!("{CORE}{LATEST}");
    let found = errors(project(&core, "", ", standalone", &files));
    assert!(found.is_empty(), "{found:?}");
}

/// The errors of a template follow the files that its component imports.
#[test]
fn changed_files() {
    let core = format!("{CORE}{LATEST}");
    let card = |selector: &str, input: &str| {
        format!(
            "import {{ Component, Input }} from '@angular/core'
@Component({{ selector: '{selector}', template: '' }}) export class Card {{ @Input() {input} = 1 }}
"
        )
    };
    let module = |exports: &str| {
        format!(
            "import {{ NgModule }} from '@angular/core'
import {{ Card }} from './card'
import {{ User }} from './user'
@NgModule({{ exports: [{exports}] }}) export class PartsModule {{}}
"
        )
    };
    let user = card("app-user", "id").replace("Card", "User");
    let project = Project::new(&[
        ("node_modules/@angular/core/index.d.ts", &core),
        ("tsconfig.json", CONFIG),
        ("card.ts", &card("app-card", "size")),
        ("user.ts", &user),
        ("parts.ts", &module("Card, User")),
        (
            "page.ts",
            "import { Component } from '@angular/core'\nimport { PartsModule } from './parts'\n@Component({ templateUrl: './page.html', imports: [PartsModule] })\nexport class Page {}\n",
        ),
        ("page.html", "/*|*/<app-card [size]=\"1\" /><app-user />"),
    ]);
    let none = Vec::<&str>::new();
    assert_eq!(current_errors(&project), none);
    // An edit that says nothing new for Angular, and then one that does.
    let edited = format!("{}export class Other {{ size = 1 }}\n", card("app-card", "size"));
    project.change_on_disk("card.ts", Some(&format!("{edited}// More\n")));
    assert_eq!(current_errors(&project), none);
    // The selector and the inputs of what a module exports.
    project.change_on_disk("card.ts", Some(&card("app-crad", "size")));
    assert_eq!(current_errors(&project), ["8001 app-card", "8002 size"]);
    project.change_on_disk("card.ts", Some(&card("app-card", "width")));
    assert_eq!(current_errors(&project), ["8002 size"]);
    project.change_on_disk("card.ts", Some(&card("app-card", "size")));
    assert_eq!(current_errors(&project), none);
    // What the module exports.
    project.change_on_disk("parts.ts", Some(&module("User")));
    assert_eq!(current_errors(&project), ["8001 app-card", "8002 size"]);
    project.change_on_disk("parts.ts", Some(&module("Card")));
    assert_eq!(current_errors(&project), ["8001 app-user"]);
    // Without its file not all is known.
    project.change_on_disk("card.ts", None);
    assert_eq!(current_errors(&project), none);
    project.change_on_disk("card.ts", Some(&card("app-card", "width")));
    assert_eq!(current_errors(&project), ["8002 size", "8001 app-user"]);
    project.close();
}

/// Where the name of a module leads to can change without a change of the scripts.
#[test]
fn changed_paths() {
    let config = |to: &str| {
        CONFIG.replacen(
            "\"compilerOptions\":{",
            &format!("\"compilerOptions\": {{ \"paths\": {{ \"@card\": [\"./{to}.ts\"] }}, "),
            1,
        )
    };
    assert_ne!(config("a"), CONFIG);
    let core = format!("{CORE}{LATEST}");
    let declared = |name: &str| {
        format!(
            "import {{ Component }} from '@angular/core'\n@Component({{ selector: 'x-{name}', template: '' }}) export class Card {{}}\n"
        )
    };
    let project = Project::new(&[
        ("node_modules/@angular/core/index.d.ts", &core),
        ("tsconfig.json", &config("a")),
        ("a.ts", &declared("a")),
        ("b.ts", &declared("b")),
        (
            "page.ts",
            "import { Component } from '@angular/core'\nimport { Card } from '@card'\n@Component({ templateUrl: './page.html', imports: [Card] })\nexport class Page {}\n",
        ),
        ("page.html", "/*|*/<x-b />"),
    ]);
    assert_eq!(current_errors(&project), ["8001 x-b"]);
    project.change_on_disk("tsconfig.json", Some(&config("b")));
    assert_eq!(current_errors(&project), Vec::<String>::new());
    project.close();
}

/// The same for a change of the package.
#[test]
fn changed_package_imports() {
    let manifest = |to: &str| format!("{{ \"imports\": {{ \"#card\": \"./{to}.ts\" }} }}");
    let core = format!("{CORE}{LATEST}");
    let declared = |name: &str| {
        format!(
            "import {{ Component }} from '@angular/core'
@Component({{ selector: 'x-{name}', template: '' }}) export class Card {{}}
"
        )
    };
    let page = "import { Component } from '@angular/core'
import { Card } from '#card'
@Component({ templateUrl: './page.html', imports: [Card] })
export class Page {}
";
    let project = Project::new(&[
        ("node_modules/@angular/core/index.d.ts", &core),
        ("tsconfig.json", CONFIG),
        ("package.json", &manifest("a")),
        ("a.ts", &declared("a")),
        ("b.ts", &declared("b")),
        ("page.ts", page),
        ("page.html", "/*|*/<x-b />"),
    ]);
    assert_eq!(current_errors(&project), ["8001 x-b"]);
    project.change_on_disk("package.json", Some(&manifest("b")));
    assert_eq!(current_errors(&project), Vec::<String>::new());
    project.close();
}

/// A host directive can bring others twice, and these others twice.
#[test]
fn many_host_directives() {
    let hosts = (1..40).map(|at| {
        let host = format!("D{}", at - 1);
        format!("@Directive({{ hostDirectives: [{host}, {host}] }}) export class D{at} {{}}\n")
    });
    let declared = format!(
        "import {{ Component, Directive }} from '@angular/core'
@Directive({{}}) export class D0 {{}}
{}@Component({{ selector: 'app-card', template: '', hostDirectives: [D39] }}) export class Card {{}}
",
        hosts.collect::<Vec<_>>().concat()
    );
    let files = [("page.html", "/*|*/<app-card [a]=\"1\" />"), ("parts.ts", &*declared)];
    let core = format!("{CORE}{LATEST}");
    assert_eq!(errors(project(&core, "Card", "", &files)), ["8002 a"]);
}

/// The template of a component with other brackets says something else.
#[test]
fn other_brackets() {
    let files = [("page.html", "/*|*/<p a=\"{{ text }}\">[[ text ]]</p>")];
    let core = format!("{CORE}{LATEST}");
    let found = errors(project(&core, "", ", interpolation: ['[[', ']]']", &files));
    assert_eq!(found, Vec::<String>::new());
    assert_eq!(errors(project(&core, "", "", &files)), ["8002 a"]);
    let module = "import { NgModule } from '@angular/core'
import { Page } from './page'
@NgModule({ declarations: [Page] })
export class AppModule {}
";
    let files = [files[0], ("app.module.ts", module)];
    let found = errors(project(CORE, "", ", interpolation: ['[[', ']]']", &files));
    assert_eq!(found, Vec::<String>::new());
    assert_eq!(errors(project(CORE, "", "", &files)), ["8002 a"]);
}

/// Without the types of the DOM nothing is known about elements, but pipes do not need them.
#[test]
fn without_dom() {
    let config = CONFIG.replacen("\"es2020\",\"dom\"", "\"es2020\"", 1);
    assert_ne!(config, CONFIG);
    let files = [("page.html", "/*|*/<app-crad />{{ text | nope }}"), ("tsconfig.json", &*config)];
    let core = format!("{CORE}{LATEST}");
    assert_eq!(errors(project(&core, "", "", &files)), ["8004 nope"]);
}

/// Class components of Vue have a decorator with the same name.
#[test]
fn components_of_vue() {
    let source = "/*|*/<script lang=\"ts\">\n@Component({ template: '<x-a />' })\nexport default class App {}\n</script>\n";
    let found = errors(Project::new(&[("tsconfig.json", CONFIG), ("App.vue", source)]));
    assert!(!found.iter().any(|error| error.starts_with("8001")), "{found:?}");
}

/// Only with `fullTemplateTypeCheck` or `strictTemplates`, Angular looks at views inside of others: at the names that
/// start with `inner`, and `app-admin`. The code of pipes is another one without that, too.
#[test]
fn views_and_pipes_by_option() {
    let template = "{{ text | nope1 | nope2 }}{{ text | uppercase }}{{ text | shout }}<nope-a [nopeB]=\"1\" /><app-user />
        @if (text | nope3) { {{ text | inner1 }}<inner-a /><app-admin /> } @else { <p [innerB]=\"1\"></p> }
        @defer { {{ text | nope4 }}<nope-c /> } @placeholder { {{ text | nope5 }}<p [nopeD]=\"1\"></p> }
        <inner-e *ngIf=\"text | nope6\" [innerF]=\"text | inner3\">{{ text | inner4 }}</inner-e>
        <ng-template>{{ text | inner5 }}<inner-g /></ng-template><p>{{ text | nope7 }}<nope-h /></p>";
    let core = format!("{CORE}{LATEST}");
    for (options, is_full) in [
        ("\"strictTemplates\": false", false),
        ("\"fullTemplateTypeCheck\": true", true),
        ("\"strictTemplates\": true", true),
    ] {
        let config =
            CONFIG.replacen('{', &format!("{{\"angularCompilerOptions\": {{ {options} }}, "), 1);
        let mut expected = vec![
            "8001 nope-a",
            "8001 nope-c",
            "8001 nope-h",
            "8002 nopeB",
            "8002 nopeD",
            "8004 nope1",
            "8004 nope2",
            "8004 nope3",
            "8004 nope4",
            "8004 nope5",
            "8004 nope6",
            "8004 nope7",
            "8004 shout",
            "8004 uppercase",
            "8008 app-user",
        ];
        if is_full {
            expected.extend([
                "8001 inner-a",
                "8001 inner-e",
                "8001 inner-g",
                "8002 innerB",
                "8002 innerF",
                "8004 inner1",
                "8004 inner3",
                "8004 inner4",
                "8004 inner5",
                "8008 app-admin",
            ]);
        }
        expected.sort_unstable();
        let file = format!("/*|*/{template}\n");
        let class = format!(
            "import {{ Component }} from '@angular/core'
import {{ Admin, User }} from './parts'
@Component({{ template: `/*|*/{template}`, imports: [User, Admin] }})
export class Page {{ text = '' }}
"
        );
        for files in [[("page.html", &*file)], [("own.ts", &*class)]] {
            let files = [("tsconfig.json", &*config), files[0]];
            let mut found = errors(project(&core, "User, Admin", "", &files));
            found.sort();
            assert_eq!(found, expected, "{options}: {}", files[1].0);
        }
    }
}

/// What only one of the components that share a template lacks is a problem of the template, too.
#[test]
fn a_template_of_several_components() {
    let second = "import { Component } from '@angular/core'
import { User } from './parts'
@Component({ selector: 'app-second', templateUrl: './page.html', imports: [User] })
export class Second { text = ''; count = 1 }
";
    let core = format!("{CORE}{LATEST}");
    let template = "/*|*/<app-card [other]=\"1\" /><app-nope />{{ text | shout }}\n";
    let files = [("page.html", template), ("second.ts", second)];
    let project = project(&core, "Card, ShoutPipe", "", &files);
    let report: tsrs_lsproto::RelatedFullDocumentDiagnosticReport =
        project.typed(tsrs_lsproto::Method::TEXT_DOCUMENT_DIAGNOSTIC, "");
    project.close();
    let messages = report.items.iter().filter_map(|item| item.message.string.as_deref());
    let mut messages: Vec<&str> = messages.collect();
    messages.sort_unstable();
    let of_second = " Error occurs in the template of component Second.";
    assert_eq!(
        messages,
        [
            &*format!("'app-card' is not a known element.{of_second}"),
            "'app-nope' is not a known element.",
            // The first one lacks it, too.
            "Can't bind to 'other' since it isn't a known property of 'app-card'.",
            &format!("No pipe found with name 'shout'.{of_second}"),
        ]
    );
}

#[test]
fn a_template_of_components_with_other_directives_of_the_same_name() {
    let row = |name: &str| {
        format!(
            "import {{ Component, Directive, Input }} from '@angular/core'
@Directive({{ selector: '[row]' }}) export class Row {{ @Input({{ required: true }}) {name} = 1 }}
@Component({{ selector: 'app-{name}', templateUrl: './row.html', imports: [Row] }}) export class Of{name} {{}}
"
        )
    };
    let (user, item) = (row("user"), row("item"));
    let core = format!("{CORE}{LATEST}");
    let files = [
        ("page.html", ""),
        ("row.html", "/*|*/<p row></p>\n"),
        ("row.ts", &*user),
        ("b.ts", &*item),
    ];
    let project = project(&core, "", "", &files);
    let report: tsrs_lsproto::RelatedFullDocumentDiagnosticReport =
        project.typed(tsrs_lsproto::Method::TEXT_DOCUMENT_DIAGNOSTIC, "");
    project.close();
    let messages = report.items.iter().filter_map(|item| item.message.string.as_deref());
    let mut messages: Vec<&str> = messages.collect();
    messages.sort_unstable();
    assert_eq!(
        messages,
        [
            "Required input 'item' from directive Row must be specified. Error occurs in the template of component Ofitem.",
            "Required input 'user' from directive Row must be specified.",
        ]
    );
}

/// A signal input has a symbol in its type that each copy of `@angular/core` declares.
#[test]
fn several_copies_of_angular() {
    let config =
        CONFIG.replacen('{', "{\"angularCompilerOptions\": { \"strictTemplates\": true }, ", 1);
    for own in ["one", "two"] {
        let component = |name: &str| {
            format!(
                "import {{ Component, input }} from '@angular/core'
@Component({{ selector: '{name}-meter', template: '' }})
export class Meter<T> {{ count = input.required<number>(); all = input<T[]>([]); item = input<T>(undefined!) }}
@Component({{ selector: '{name}-page', templateUrl: './page.html', imports: [Meter] }})
export class Page {{ list = [{{ id: 1 }}] }}
"
            )
        };
        let template = |name: &str| {
            let marker = if name == own { "/*|*/" } else { "" };
            format!(
                "{marker}<{name}-meter [count]=\"1\" [all]=\"list\" [item]=\"list[0]\" /><{name}-meter [count]=\"'a'\" />"
            )
        };
        let found = errors(Project::new(&[
            ("tsconfig.json", &config),
            ("node_modules/@angular/core/index.d.ts", CORE),
            ("one/node_modules/@angular/core/index.d.ts", CORE),
            ("two/node_modules/@angular/core/index.d.ts", CORE),
            ("one/page.ts", &component("one")),
            ("two/page.ts", &component("two")),
            ("one/page.html", &template("one")),
            ("two/page.html", &template("two")),
        ]));
        assert_eq!(found, ["2345 'a'"], "{own}");
    }
}
