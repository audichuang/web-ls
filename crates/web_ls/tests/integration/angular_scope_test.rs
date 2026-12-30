//! What the templates of a component can use depends on what the component, or the module that declares it, imports.

use crate::harness::Project;
use crate::vue_test::{CONFIG, errors};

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
import {{ Card, Card as Renamed, User, Admin, Tip, Mark, Host, Listed, ShoutPipe, PartsModule, Outer, SHARED }} from './parts'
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

/// Only with `fullTemplateTypeCheck` or `strictTemplates`, Angular looks at views inside of others: at the names that
/// start with `inner`. The code of pipes is another one without that, too.
#[test]
fn views_and_pipes_by_option() {
    let template = "{{ text | nope1 | nope2 }}{{ text | uppercase }}{{ text | shout }}
        @if (text | nope3) { {{ text | inner1 }} } @else { {{ text | inner2 }} }
        @defer { {{ text | nope4 }} } @placeholder { {{ text | nope5 }} }
        <p *ngIf=\"text | nope6\" [title]=\"text | inner3\">{{ text | inner4 }}</p>
        <ng-template>{{ text | inner5 }}</ng-template><p>{{ text | nope7 }}</p>";
    let core = format!("{CORE}{LATEST}");
    for (options, is_full) in [
        ("\"strictTemplates\": false", false),
        ("\"fullTemplateTypeCheck\": true", true),
        ("\"strictTemplates\": true", true),
    ] {
        let config =
            CONFIG.replacen('{', &format!("{{\"angularCompilerOptions\": {{ {options} }}, "), 1);
        let mut expected = vec![
            "8004 nope1",
            "8004 nope2",
            "8004 nope3",
            "8004 nope4",
            "8004 nope5",
            "8004 nope6",
            "8004 nope7",
            "8004 shout",
            "8004 uppercase",
        ];
        if is_full {
            expected.extend([
                "8004 inner1",
                "8004 inner2",
                "8004 inner3",
                "8004 inner4",
                "8004 inner5",
            ]);
        }
        expected.sort_unstable();
        let file = format!("/*|*/{template}\n");
        let class = format!(
            "import {{ Component }} from '@angular/core'
import {{ User }} from './parts'
@Component({{ template: `/*|*/{template}`, imports: [User] }})
export class Page {{ text = '' }}
"
        );
        for files in [[("page.html", &*file)], [("own.ts", &*class)]] {
            let files = [("tsconfig.json", &*config), files[0]];
            let mut found = errors(project(&core, "User", "", &files));
            found.sort();
            assert_eq!(found, expected, "{options}: {}", files[1].0);
        }
    }
}
