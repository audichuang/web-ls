//! Going to the implementations of a type that many declarations use.

use std::time::{Duration, Instant};

use tsrs_lsproto::{self as lsproto, Method};

use crate::harness::Project;

const USES: usize = 400;

fn lines(line: impl Fn(usize) -> String) -> String {
    (0..USES).map(line).collect::<Vec<_>>().join("\n")
}

/// Going to all implementations must cost a few searches for references, not one for each answer. Takes the shortest of
/// three rounds: the first also checks the files, and another process can slow one down.
fn assert_few_searches(files: &[(&str, &str)], references: usize) {
    let project = Project::new(files);
    let timed = |method, extra, expected| {
        let start = Instant::now();
        let found: lsproto::Value = project.request(method, extra).expect("the request failed");
        let time = start.elapsed();
        assert!(matches!(found, lsproto::Value::Array(all) if all.len() == expected));
        time
    };
    let (mut one_search, mut all_searches) = (Duration::MAX, Duration::MAX);
    for _ in 0..3 {
        let extra = r#","context":{"includeDeclaration":true}"#;
        one_search = one_search.min(timed(Method::TEXT_DOCUMENT_REFERENCES, extra, references));
        all_searches = all_searches.min(timed(Method::TEXT_DOCUMENT_IMPLEMENTATION, "", USES));
    }
    project.close();
    assert!(
        all_searches < one_search * (USES as u32 / 10),
        "{all_searches:?}, and {one_search:?} for one search"
    );
}

#[test]
fn answers_with_the_same_symbol_are_searched_once() {
    let uses =
        lines(|i| format!("export declare const part{i}: import('./signal').Signal<number>;"));
    let files = [
        ("signal.d.ts", "export interface Signal<T> { value: T }\n"),
        ("parts.d.ts", &uses),
        ("a.ts", "import { Signal } from './signal';\nexport let a: Sig/*|*/nal<number>;\n"),
    ];
    assert_few_searches(&files, USES + 3);
}

#[test]
fn searches_share_the_imports_of_the_project() {
    let shapes = lines(|i| format!("export class Shape{i} implements Shape {{ size = {i}; }}"));
    let shapes = format!("export interface Sha/*|*/pe {{ size: number }}\n{shapes}");
    let imports = "import './other';\n".repeat(20_000);
    let files = [("shapes.ts", &*shapes), ("other.ts", "export {};\n"), ("imports.ts", &*imports)];
    assert_few_searches(&files, USES + 1);
}
