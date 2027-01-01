//! The default of `strict` follows the version of TypeScript that the project has installed.

use crate::harness::Project;
use crate::vue_test::errors;

const TYPESCRIPT: &str = "node_modules/typescript/package.json";
const UNSET: &str = r#"{"compilerOptions":{"noLib":true}}"#;
const CODE: &str = "/*|*/class A { name: string }\nlet text: string = null;\n";
const STRICT: [&str; 2] = ["2564 name", "2322 text"];

fn check(files: &[(&str, &str)], expected: &[&str]) {
    assert_eq!(errors(Project::new(files)), expected, "{files:?}");
}

#[test]
fn installed_version() {
    for (package, expected) in [
        (r#"{"name":"typescript","version":"5.9.3"}"#, &[][..]),
        (r#"{"name":"typescript","version":"4.9.5"}"#, &[]),
        (r#"{"name":"typescript","version":"5.9.0-dev.20250601"}"#, &[]),
        (r#"{"name":"typescript","version":"5.9.3-dev.2a7c91f"}"#, &[]),
        (r#"{"name":"typescript","version":"6.0.0-beta"}"#, &STRICT),
        (r#"{"name":"typescript","version":"6.0.2"}"#, &STRICT),
        (r#"{"name":"typescript","version":"7.1.2"}"#, &STRICT),
        (r#"{"name":"typescript"}"#, &STRICT),
        (r#"{"name":"typescript","version":"five"}"#, &STRICT),
        (r#"{"name":"typescript","version":5}"#, &STRICT),
        (r#"{"version":"5.9.3""#, &STRICT),
        ("", &STRICT),
    ] {
        check(&[("a.ts", CODE), ("tsconfig.json", UNSET), (TYPESCRIPT, package)], expected);
    }
    check(&[("a.ts", CODE), ("tsconfig.json", UNSET)], &STRICT);
}

const FIVE: (&str, &str) = (TYPESCRIPT, r#"{"name":"typescript","version":"5.9.3"}"#);

#[test]
fn options_that_are_set() {
    for (config, expected) in [
        (r#"{"compilerOptions":{"noLib":true,"strict":true}}"#, &STRICT[..]),
        (r#"{"compilerOptions":{"noLib":true,"strict":false}}"#, &[]),
        (r#"{"compilerOptions":{"noLib":true,"strictNullChecks":true}}"#, &["2322 text"]),
        (r#"{"extends":"./base.json","compilerOptions":{"noLib":true}}"#, &STRICT),
        (r#"{"extends":"./unset.json"}"#, &[]),
    ] {
        check(
            &[
                ("a.ts", CODE),
                ("tsconfig.json", config),
                ("base.json", r#"{"compilerOptions":{"strict":true}}"#),
                ("unset.json", UNSET),
                FIVE,
            ],
            expected,
        );
    }
}

#[test]
fn directories() {
    let six = r#"{"name":"typescript","version":"6.0.2"}"#;
    let unused = ("tsconfig.json", r#"{"files":[]}"#);
    // Installed in a directory above, and the nearest one counts.
    let app = [("packages/app/a.ts", CODE), ("packages/app/tsconfig.json", UNSET), unused, FIVE];
    check(&app, &[]);
    let nearest = ("packages/app/node_modules/typescript/package.json", six);
    check(&[app[0], app[1], app[2], app[3], nearest], &STRICT);
    check(&[app[0], app[1], app[2], app[3], (nearest.0, "{")], &STRICT);
    // The directory of the configuration counts, not that of the file it extends.
    let extending = ("packages/app/tsconfig.json", r#"{"extends":"../../shared/base.json"}"#);
    let base = ("shared/base.json", UNSET);
    let shared = ("shared/node_modules/typescript/package.json", six);
    check(&[app[0], extending, base, shared, unused, FIVE], &[]);
}

#[test]
fn javascript_project() {
    let config = ("app/jsconfig.json", r#"{"compilerOptions":{"noLib":true},"files":["a.ts"]}"#);
    check(&[("app/a.ts", CODE), config, FIVE], &[]);
    check(&[("app/a.ts", CODE), config], &STRICT);
}

#[test]
fn project_references() {
    let solution = ("tsconfig.json", r#"{"files":[],"references":[{"path":"a"},{"path":"b"}]}"#);
    let set = r#"{"compilerOptions":{"noLib":true,"composite":true,"strict":true}}"#;
    let unset = r#"{"compilerOptions":{"noLib":true,"composite":true}}"#;
    for (a, b, expected) in [(set, unset, &STRICT[..]), (unset, set, &[])] {
        let configs = [("a/tsconfig.json", a), ("b/tsconfig.json", b)];
        check(&[("a/a.ts", CODE), solution, configs[0], configs[1], FIVE], expected);
    }
}

#[test]
fn without_configuration() {
    let config = ("other/tsconfig.json", UNSET);
    let file = "/*|*/export class A { name: string }\n";
    // The harness adds a configuration, which must not include the file.
    let none = ("tsconfig.json", r#"{"files":["b.ts"]}"#);
    check(&[("a.ts", file), ("b.ts", ""), none, config, FIVE], &["2564 name"]);
}

#[test]
fn components_and_templates() {
    let config = r#"{"compilerOptions":{"lib":["es2020","dom"],"module":"esnext","moduleResolution":"bundler"}}"#;
    let set = config.replace("\"lib\"", "\"strict\":true,\"lib\"");
    let vue = ("node_modules/vue/index.d.ts", include_str!("vue.d.ts"));
    let svelte = ("svelte.d.ts", include_str!("svelte.d.ts"));
    let core = (
        "node_modules/@angular/core/index.d.ts",
        "export declare function Component(options: any): (target: any) => any\n",
    );
    let user = "const user = null as { name: string } | null";
    let vue_file = format!(
        "/*|*/<script setup lang=\"ts\">\n{user}\n</script>\n<template>{{{{ user.name }}}}</template>\n"
    );
    let svelte_file = format!("/*|*/<script lang=\"ts\">\n{user}\n</script>\n{{user.name}}\n");
    let component = "import { Component } from '@angular/core'
@Component({ templateUrl: './a.component.html' })
export class AComponent { user: { name: string } | null = null }
";
    for (files, error) in [
        (vec![vue, ("A.vue", vue_file.as_str())], "18047 user"),
        (vec![svelte, ("A.svelte", svelte_file.as_str())], "18047 user"),
        (
            vec![core, ("a.component.ts", component), ("a.component.html", "/*|*/{{ user.name }}")],
            "2531 user",
        ),
    ] {
        for (config, expected) in [(config, &[][..]), (set.as_str(), &[error])] {
            let mut all = vec![("tsconfig.json", config), FIVE];
            all.extend_from_slice(&files);
            check(&all, expected);
        }
    }
}
