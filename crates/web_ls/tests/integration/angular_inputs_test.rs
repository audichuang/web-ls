//! What the inputs of components and directives take. All of it is what `ngc` reports.

use crate::angular_test::DECLARATIONS;
use crate::harness::Project;
use crate::vue_test::{CONFIG, errors};

const PACKAGE: &str = "import * as i0 from '@angular/core'
import { Text } from './text'
import * as i1 from './text'
export type Flag = boolean | 'on' | null
type Own = 'own'
declare class Panel<T> {
  get wide(): boolean
  set wide(value: Flag)
  get rows(): number
  set rows(value: Text)
  get size(): number
  set size(value: i1.Text | null)
  get item(): string
  set item(value: T)
  get own(): string
  set own(value: Own)
  static ɵcmp: i0.ɵɵComponentDeclaration<Panel<any>, \"ui-panel\", never, { \"wide\": { \"alias\": \"wide\"; \"required\": false; }; \"rows\": { \"alias\": \"rows\"; \"required\": false; }; \"size\": { \"alias\": \"uiSize\"; \"required\": false; }; \"item\": { \"alias\": \"item\"; \"required\": false; }; \"own\": { \"alias\": \"own\"; \"required\": false; }; }, {}, never, never, true, never>;
}
export declare class Flagged {
  flag: boolean
  static ɵdir: i0.ɵɵDirectiveDeclaration<Flagged, never, never, { \"flag\": { \"alias\": \"flag\"; \"required\": false; }; }, {}, never, never, true, never>;
}
export declare class UiHost {
  get lines(): boolean
  set lines(value: boolean)
  protected static ngAcceptInputType_lines: boolean | ''
  static ɵcmp: i0.ɵɵComponentDeclaration<UiHost, \"ui-host\", never, { \"lines\": { \"alias\": \"lines\"; \"required\": false; }; }, {}, never, never, true, [{ directive: typeof Flagged; inputs: { \"flag\": \"uiFlag\"; }; outputs: {}; }]>;
}
export { Panel as P };
";
const KINDS: &str = "export type Mode = 'a' | 'b'
export interface User { id: number }
export function toNumber(value: string | User): number { return 1 }
export function always(): number { return 1 }
export default (value: Mode) => 1
";
const KID: &str = "import { Component, Input } from '@angular/core'
import fromMode, { always, toNumber as convert, type Mode, type User } from './kinds'
import * as kinds from './kinds'
interface Hidden { id: number }
function local(value: Mode) { return 1 }
const arrow = (value: User | null) => 1
const transform = function (value: kinds.Mode) { return 1 }
@Component({ selector: 'app-kid', template: '', inputs: [{ name: 'listed', transform: convert }] })
export class Kid<T> {
  @Input() get mode(): string { return '' }
  set mode(value: Mode | User) {}
  @Input() get only() { return 1 }
  set only(value: Mode) {}
  @Input() get item(): string { return '' }
  set item(value: T) {}
  @Input() get secret(): string { return '' }
  set secret(value: Hidden) {}
  @Input({ transform: convert }) imported = 1
  @Input({ transform: fromMode }) other = 1
  @Input({ transform: always }) any = 1
  @Input({ transform: local }) local = 1
  @Input({ transform: arrow }) arrow = 1
  @Input({ transform }) short = 1
  @Input({ transform: (value: User) => 1 }) inline = 1
  listed = 1
}
";
const PAGE: &str = "import { Component } from '@angular/core'
import 'ui'
@Component({ templateUrl: './page.html' })
export class Page { flag = true; one = 1; text = ''; user = { id: 1 } }
";

fn found(template: &str) -> Vec<String> {
    with(KID, template)
}

fn with(kid: &str, template: &str) -> Vec<String> {
    with_files(kid, &[], template)
}

fn with_files(kid: &str, files: &[(&str, &str)], template: &str) -> Vec<String> {
    let config =
        CONFIG.replacen('{', "{\"angularCompilerOptions\": { \"strictTemplates\": true }, ", 1);
    let page = format!("/*|*/{template}\n");
    let mut all = vec![
        ("node_modules/@angular/core/index.d.ts", DECLARATIONS),
        ("node_modules/ui/index.d.ts", PACKAGE),
        ("node_modules/ui/text.d.ts", "export type Text = number | '1'\n"),
        ("tsconfig.json", &*config),
        ("kinds.ts", KINDS),
        ("kid.ts", kid),
        ("page.ts", PAGE),
        ("page.html", &page),
    ];
    all.extend_from_slice(files);
    errors(Project::new(&all))
}

#[test]
fn types_with_names_of_setters_and_transforms() {
    for (template, expected) in [
        ("<ui-panel [wide]=\"'on'\" [rows]=\"'1'\" [uiSize]=\"null\" wide=\"on\" />", vec![]),
        (
            "<ui-panel [wide]=\"'a'\" [rows]=\"text\" [uiSize]=\"flag\" />",
            vec!["2345 'a'", "2345 text", "2345 flag"],
        ),
        ("<ui-panel wide />", vec!["1360 wide"]),
        // What a parameter of the class or a type of the module alone stands for is not known.
        (
            "<ui-panel [item]=\"one\" [own]=\"one\" /><app-kid [item]=\"one\" secret=\"a\" />",
            vec![],
        ),
        ("<app-kid [mode]=\"'a'\" [only]=\"'b'\" /><app-kid [mode]=\"user\" only=\"a\" />", vec![]),
        (
            "<app-kid [mode]=\"text\" [only]=\"1\" /><app-kid mode=\"c\" only=\"d\" />",
            vec!["2345 text", "2345 1", "1360 c", "1360 d"],
        ),
        (
            "<app-kid [imported]=\"user\" other=\"a\" [any]=\"user\" [local]=\"'b'\" [arrow]=\"null\" short=\"a\" [inline]=\"user\" listed=\"1\" />",
            vec![],
        ),
        (
            "<app-kid [imported]=\"one\" [other]=\"text\" [local]=\"one\" [arrow]=\"text\" [short]=\"flag\" [inline]=\"flag\" [listed]=\"flag\" />",
            vec![
                "2345 one",
                "2345 text",
                "2345 one",
                "2345 text",
                "2345 flag",
                "2345 flag",
                "2345 flag",
            ],
        ),
    ] {
        assert_eq!(found(template), expected, "{template}");
    }
}

#[test]
fn names_that_are_constants_of_the_file() {
    let kid = "import { Component, Directive, Input } from '@angular/core'
export const kidSelector = 'app-kid'
const selector = `[appMark]` as const
const NAME = 'size'
@Component({ selector: kidSelector, template: '' })
export class Kid { @Input() num = 1; @Input({ alias: NAME }) width = 1 }
@Directive({ selector })
export class Mark { @Input() appMark = 1 }
";
    let template = "<app-kid [num]=\"text\" [size]=\"text\" /><p [appMark]=\"text\"></p>";
    assert_eq!(with(kid, template), ["2345 text", "2345 text", "2345 text"]);
}

#[test]
fn an_input_of_several_directives() {
    let kid = "import { Directive, Input } from '@angular/core'
@Directive({ selector: '[one]' })
export class One { @Input() off = true; @Input() size: string | number = 1; @Input() own = 1; @Input() any: any }
@Directive({ selector: '[two]' })
export class Two {
  @Input() get off(): boolean { return true }
  set off(value: boolean | string) {}
  @Input() size: string | boolean = ''; @Input() own = ''; @Input() any = 1
}
";
    for (template, expected) in [
        ("<p one two [off]=\"flag\" [size]=\"text\" [any]=\"flag\"></p>", vec![]),
        // Angular checks each of them.
        (
            "<p one two off [size]=\"one\"></p><p one two [size]=\"flag\"></p>",
            vec!["1360 off", "2345 one", "2345 flag"],
        ),
        ("<p two off></p>", vec![]),
        // No value would do, so one of them may not be in scope.
        ("<p one two [own]=\"one\"></p><p one two [own]=\"flag\"></p>", vec!["2345 flag"]),
    ] {
        assert_eq!(with(kid, template), expected, "{template}");
    }
}

#[test]
fn classes_of_tests_are_only_in_their_templates() {
    let kid = "import { Component, EventEmitter, Input, Output, Pipe } from '@angular/core'
@Component({ selector: 'app-kid', template: '' })
export class Kid { @Input() num = 1; @Output() picked = new EventEmitter<number>() }
@Pipe({ name: 'shout' })
export class ShoutPipe { transform(value: string): string { return value } }
";
    let spec = "import { Component, EventEmitter, Input, Output, Pipe } from '@angular/core'
@Component({ selector: 'app-kid', template: '' })
export class KidStub { @Input() num: unknown; @Input() stub = 1; @Output() picked = new EventEmitter<unknown>() }
@Component({ selector: 'app-only', template: '' })
export class Only { @Input() num = 1 }
@Pipe({ name: 'shout' })
export class ShoutPipeStub { transform(value: unknown): any { return value } }
@Component({ template: '<app-only [num]=\"text\" /><app-kid [stub]=\"text\" (picked)=\"num = $event\" />{{ (num | shout).own }}' })
export class Host { text = ''; num = 1 }
";
    let config =
        CONFIG.replacen('{', "{\"angularCompilerOptions\": { \"strictTemplates\": true }, ", 1);
    let check = |page: (&str, &str), spec: (&str, &str)| {
        errors(Project::new(&[
            ("node_modules/@angular/core/index.d.ts", DECLARATIONS),
            ("tsconfig.json", &config),
            ("kid.ts", kid),
            ("page.ts", PAGE),
            page,
            spec,
        ]))
    };
    let page = "<app-kid [num]=\"text\" (picked)=\"one = $event; text = $event\" />{{ (one | shout).nope }}\n";
    let marked = format!("/*|*/{page}");
    assert_eq!(
        check(("page.html", &marked), ("kid.spec.ts", spec)),
        ["2345 text", "2322 text", "2345 one", "2339 nope"]
    );
    // There both classes can be meant.
    let marked = format!("/*|*/{spec}");
    let mut found = check(("page.html", page), ("kid.spec.ts", &marked));
    found.retain(|error| !error.starts_with("1240 "));
    assert_eq!(found, ["2345 text", "2345 text", "2322 num"]);
}

#[test]
fn members_that_are_not_public_or_readonly() {
    let kid = "import { Component, Directive, EventEmitter, Input, Output, input } from '@angular/core'
@Directive({ selector: '[tip]' })
export class Tip {
  @Input() readonly flag = false; @Input() readonly name = 'a'; @Input() readonly con = 'a' as const; @Input() readonly typed: false = false
  @Input() protected own = ''; @Input() private hidden = 1; protected sig = input(1)
  @Output() protected readonly gone = new EventEmitter<number>(); @Output() protected old = new EventEmitter<number>()
}
@Component({ selector: 'app-heir', template: '' })
export class Heir extends Tip {}
";
    for (template, expected) in [
        (
            "<p tip [flag]=\"flag\" [name]=\"text\" [own]=\"text\" [hidden]=\"one\" [sig]=\"one\" (gone)=\"one = $event\"></p>",
            vec![],
        ),
        (
            "<p tip [flag]=\"text\" [con]=\"text\" [typed]=\"flag\"></p>",
            vec!["2345 text", "2345 text", "2345 flag"],
        ),
        (
            "<p tip [own]=\"one\" [hidden]=\"text\" [sig]=\"text\"></p>",
            vec!["2345 one", "2345 text", "2345 text"],
        ),
        (
            "<p tip (gone)=\"text = $event\" (old)=\"text = $event\"></p>",
            vec!["2322 text", "2322 text"],
        ),
        (
            "<app-heir [own]=\"one\" (gone)=\"text = $event\" [flag]=\"flag\" />",
            vec!["2345 one", "2322 text"],
        ),
    ] {
        assert_eq!(with(kid, template), expected, "{template}");
    }
}

#[test]
fn names_that_are_no_identifiers() {
    let kid = "import { Component, Directive, Input } from '@angular/core'
@Directive({ selector: '[tip]' })
export class Tip { @Input('aria-label') label = ''; @Input('some.xs') small = 1; @Input() list$ = '' }
@Component({ selector: 'app-kid', template: '' })
export class Kid { @Input() 'other-tabs' = '' }
";
    let template = "<p tip [aria-label]=\"one\" [some.xs]=\"text\" [list$]=\"one\" [attr.title]=\"one\" [class.a]=\"one\"></p><app-kid [other-tabs]=\"one\" />";
    assert_eq!(with(kid, template), ["2345 one", "2345 text", "2345 one", "2345 one"]);
    let template = "<p tip [aria-label]=\"text\" [some.xs]=\"one\" [list$]=\"text\"></p><p [aria-label]=\"one\"></p>";
    assert_eq!(with(kid, template), [""; 0]);
}

#[test]
fn inputs_of_host_directives() {
    let kid = "import { Component, Directive, Input } from '@angular/core'
import { Far } from './far'
import * as far from './far'
@Directive({ selector: '[near]', hostDirectives: [{ directive: Far, inputs: ['size'] }] })
export class Near { @Input() near = '' }
@Component({ selector: 'app-kid', template: '', hostDirectives: [{ directive: Near, inputs: ['near: name'] }, { directive: far.Far, inputs: ['size: own'] }] })
export class Kid { @Input() num = 1 }
@Component({ selector: 'app-heir', template: '' })
export class Heir extends Kid {}
";
    let far = (
        "far.ts",
        "import { Directive, Input } from '@angular/core'
@Directive()
export class Far { @Input() size = 1; @Input() hidden = 1 }
",
    );
    for (template, expected) in [
        (
            "<app-kid name=\"a\" [own]=\"one\" [size]=\"one\" [num]=\"one\" /><p near=\"a\" [size]=\"one\"></p>",
            vec![],
        ),
        (
            "<app-kid [name]=\"one\" [own]=\"text\" size=\"b\" />",
            vec!["2345 one", "2345 text", "1360 b"],
        ),
        (
            "<app-heir [name]=\"one\" [own]=\"text\" [size]=\"flag\" />",
            vec!["2345 one", "2345 text", "2345 flag"],
        ),
        ("<p near [size]=\"text\"></p>", vec!["2345 text"]),
        ("<ui-host [uiFlag]=\"text\" lines />", vec!["2345 text"]),
        ("<ui-host [lines]=\"text\" />", vec!["2345 text"]),
    ] {
        assert_eq!(with_files(kid, &[far], template), expected, "{template}");
    }
}

#[test]
fn inputs_and_outputs_that_are_written_in_other_ways() {
    let kid = "import { Component, EventEmitter, Input, Output } from '@angular/core'
const { some } = { some: 1 }; const [other] = [1]
const SELECTOR = 'app-kid'; const PICK = 'picked'; const defaults = { caption: '' }
enum Kind { A, B }
function parse(this: void, value: string) { return +value + some + other }
@Component({ selector: SELECTOR, template: '' })
export class Kid {
  @Output(PICK) result = new EventEmitter<number>()
  @Input({ transform: parse }) amount = 0
  @Input() readonly caption = defaults.caption
  @Input() readonly kind = Kind.A
  @Input() readonly low = -1
}
export class Base {
  @Input() get value(): number { return 1 }
  set value(value: number | string) {}
}
@Component({ selector: 'app-heir', template: '' })
export class Heir extends Base {
  override get value(): number { return 1 }
  override set value(value: number | string | boolean) {}
}
";
    for (template, expected) in [
        (
            "<app-kid (picked)=\"one = $event\" amount=\"1\" caption=\"a\" [kind]=\"1\" [low]=\"2\" />",
            vec![],
        ),
        ("<app-kid [amount]=\"flag\" [caption]=\"flag\" />", vec!["2345 flag", "2345 flag"]),
        ("<app-kid [kind]=\"text\" [low]=\"text\" />", vec!["2345 text", "2345 text"]),
        ("<app-heir [value]=\"flag\" />", vec![]),
    ] {
        assert_eq!(with(kid, template), expected, "{template}");
    }
}
