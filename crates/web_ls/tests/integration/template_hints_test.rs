//! Inlay hints in the templates of Angular.

use crate::angular_test::{CARD, COMMON, DECLARATIONS};
use crate::harness::Project;
use crate::vue_test::CONFIG;

const CLASS: &str = "import { Component } from '@angular/core'
import { Card, ShoutPipe } from './card'
@Component({ templateUrl: './page.html', imports: [Card, ShoutPipe] })
export class Page {
  users: { id: number; name: string }[] = []
  count = 1
  name = 'a'
  loose: any
  take(first: number, second: string) {}
}
";

/// The template is one in which the hints are written, so it is without them what the server gets.
#[track_caller]
fn check(expected: &str) {
    let mut template = "/*|*/".to_string();
    for part in expected.split('‹') {
        template.push_str(part.split_once('›').map_or(part, |(_, rest)| rest));
    }
    let strict =
        CONFIG.replacen('{', "{\"angularCompilerOptions\": { \"strictTemplates\": true }, ", 1);
    let project = Project::new(&[
        ("node_modules/@angular/core/index.d.ts", DECLARATIONS),
        ("node_modules/@angular/common/index.d.ts", COMMON),
        ("tsconfig.json", &strict),
        ("page.html", &template),
        ("page.ts", CLASS),
        ("card.ts", CARD),
    ]);
    assert_eq!(project.with_hints(), expected);
    project.close();
}

/// Each one once, however many parts the template has.
#[test]
fn names_of_parameters() {
    check(
        "<p>{{ take(‹first:›count, ‹second:›name) }}{{ name }}</p>\n{{ take(‹first:›1, ‹second:›'a') }}\n",
    );
}

/// Those of the functions that only the generated code calls are not in the source.
#[test]
fn names_in_generated_code() {
    check(
        "<app-card [title]=\"name\" [size]=\"1\" title=\"a\" [(page)]=\"count\" />@if (users[0]) {{{ count }}}{{ name | shout }}\n",
    );
}
