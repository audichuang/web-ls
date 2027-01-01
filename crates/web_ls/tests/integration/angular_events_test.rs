//! The type of `$event`. All of it is what `ngc` 22.3.4 reports.

use crate::angular_test::DECLARATIONS;
use crate::harness::Project;
use crate::vue_test::{CONFIG, errors};

const PARTS: &str = "import { Component, Directive, EventEmitter, Input, Output } from '@angular/core'
@Directive({ selector: '[tip]' })
export class Tip { @Output() picked = new EventEmitter<number>() }
@Directive({ selector: '[outer]', hostDirectives: [{ directive: Tip, outputs: ['picked: chosen'] }] })
export class Outer {}
@Directive({ selector: '[heir]' })
export class Heir extends Outer {}
@Directive({ selector: '[open]', hostDirectives: [Missing] })
export class Open {}
@Component({ selector: 'app-kid', template: '' })
export class Kid { @Output() picked = new EventEmitter<number>() }
@Component({ selector: 'app-rows', template: '' })
export class Rows<T> { @Input() items: T[] = []; @Output() chosen = new EventEmitter<T>(); @Output() key = new EventEmitter<keyof T>() }
";
/// `Form` is on every form, and `select2` is no element of HTML.
const PACKAGE: &str = "import * as i0 from '@angular/core'
export declare class Form {
  sent: i0.EventEmitter<number>
  static ɵdir: i0.ɵɵDirectiveDeclaration<Form, \"form:not([plain]), ui-form\", never, {}, { \"sent\": \"sent\"; }, never, never, true, never>
}
export declare class Select {
  update: i0.EventEmitter<number>
  load: i0.EventEmitter<number>
  static ɵcmp: i0.ɵɵComponentDeclaration<Select, \"select2, ui-select2\", never, {}, { \"update\": \"update\"; \"load\": \"load\"; }, never, never, true, never>
}
";
const PAGE: &str = "import { Component } from '@angular/core'
import 'ui'
@Component({ templateUrl: './page.html' })
export class Page { key(event: KeyboardEvent) {} num(event: number) {} text(event: string) {} }
";

#[test]
fn events_that_no_class_has() {
    let config =
        CONFIG.replacen('{', "{\"angularCompilerOptions\": { \"strictTemplates\": true }, ", 1);
    for (template, expected) in [
        ("<p (keydown)=\"key($event)\" (window:keydown)=\"key($event)\"></p>", ""),
        ("<p (keydown.enter)=\"key($event)\"></p>", "'Event'"),
        ("<p (window:keydown.enter)=\"key($event)\"></p>", "'Event'"),
        ("<p (foo)=\"key($event)\"></p>", "'Event'"),
        ("<p (picked)=\"num($event)\"></p>", "'Event'"),
        ("<p tip (picked)=\"text($event)\"></p>", "'number'"),
        ("<p (window:storage)=\"key($event)\"></p>", "'StorageEvent'"),
        ("<p (window:foo)=\"key($event)\"></p>", "'Event'"),
        ("<p (document:DOMContentLoaded)=\"num($event)\"></p>", "'Event'"),
        ("<video (encrypted)=\"num($event)\"></video>", "'MediaEncryptedEvent'"),
        ("<video (enterpictureinpicture)=\"num($event)\"></video>", "'PictureInPictureEvent'"),
        ("<app-kid (picked)=\"num($event)\" (keydown)=\"key($event)\" />", ""),
        ("<app-kid (click)=\"num($event)\" />", "'PointerEvent'"),
        ("<app-kid (gone)=\"num($event)\" />", "'Event'"),
        ("<select2 (update)=\"text($event)\"></select2>", "'number'"),
        ("<form plain (sent)=\"num($event)\"></form>", "'Event'"),
        // A directive for elements of HTML may not be in scope.
        ("<form (sent)=\"num($event)\"></form>", ""),
        // The type of the output is not known without the type parameter, and with it can be `never`.
        (
            "<app-rows (key)=\"num($event)\" /><app-rows [items]=\"[]\" (chosen)=\"num($event)\" />",
            "",
        ),
        ("<p outer (chosen)=\"num($event)\"></p><p heir (chosen)=\"num($event)\"></p>", ""),
        ("<p outer (chosen)=\"text($event)\"></p>", "'number'"),
        ("<p heir (chosen)=\"text($event)\"></p>", "'number'"),
        ("<p outer (picked)=\"num($event)\"></p>", "'Event'"),
        // An output of a component comes before the event of the DOM.
        ("<select2 (load)=\"num($event)\" />", ""),
        ("<select2 (load)=\"text($event)\" />", "'number'"),
        // What is not found can have any.
        ("<p open (gone)=\"num($event)\"></p>", ""),
        ("<app-other (gone)=\"num($event)\" />", ""),
    ] {
        let project = Project::new(&[
            ("node_modules/@angular/core/index.d.ts", DECLARATIONS),
            ("node_modules/ui/index.d.ts", PACKAGE),
            ("tsconfig.json", &config),
            ("parts.ts", PARTS),
            ("page.ts", PAGE),
            ("page.html", &format!("/*|*/{template}\n")),
        ]);
        let report = project.request(tsrs_lsproto::Method::TEXT_DOCUMENT_DIAGNOSTIC, "").unwrap();
        let report = format!("{report:?}");
        assert!(report.contains(expected), "{template} {report}");
        assert_eq!(errors(project).len(), usize::from(!expected.is_empty()), "{template} {report}");
    }
}
