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
@Component({ selector: 'app-kid', template: '' })
export class Kid { @Output() picked = new EventEmitter<number>() }
@Component({ selector: 'app-rows', template: '' })
export class Rows<T> { @Input() items: T[] = []; @Output() chosen = new EventEmitter<T>(); @Output() key = new EventEmitter<keyof T>() }
";
const PAGE: &str = "import { Component } from '@angular/core'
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
        // The type of the output is not known without the type parameter, and with it can be `never`.
        (
            "<app-rows (key)=\"num($event)\" /><app-rows [items]=\"[]\" (chosen)=\"num($event)\" />",
            "",
        ),
        // The outputs of host directives and of what is not found are not known here.
        ("<p outer (chosen)=\"num($event)\"></p><p heir (chosen)=\"num($event)\"></p>", ""),
        ("<app-other (gone)=\"num($event)\" />", ""),
    ] {
        let project = Project::new(&[
            ("node_modules/@angular/core/index.d.ts", DECLARATIONS),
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
