//! A project with TypeScript before 6 loads `@types` packages and finds its root directory as that version does.

use crate::harness::Project;
use crate::vue_test::{current_errors, errors};

const FIVE: (&str, &str) = ("node_modules/typescript/package.json", r#"{"version":"5.9.3"}"#);
const SIX: (&str, &str) = ("node_modules/typescript/package.json", r#"{"version":"6.0.2"}"#);
const UNSET: (&str, &str) = ("tsconfig.json", r#"{"compilerOptions":{"noLib":true}}"#);
const TEST: (&str, &str) = ("a.ts", "/*|*/describe('a')\n");
const JEST: (&str, &str) =
    ("node_modules/@types/jest/index.d.ts", "declare function describe(name: any): void\n");
const UNKNOWN: [&str; 1] = ["2593 describe"];
// Tells to install the package, since that is enough.
const INSTALL: [&str; 1] = ["2582 describe"];

fn check(files: &[(&str, &str)], expected: &[&str]) {
    assert_eq!(errors(Project::new(files)), expected, "{files:?}");
}

#[test]
fn installed_version() {
    check(&[TEST, UNSET, JEST, FIVE], &[]);
    check(&[TEST, UNSET, JEST, SIX], &UNKNOWN);
    check(&[TEST, UNSET, JEST], &UNKNOWN);
}

#[test]
fn options_that_are_set() {
    let node = ("node_modules/@types/node/index.d.ts", "declare const process: any\n");
    let own = ("typings/own/index.d.ts", "declare function describe(name: any): void\n");
    for (config, expected) in [
        (r#"{"compilerOptions":{"noLib":true,"types":[]}}"#, &UNKNOWN[..]),
        (r#"{"compilerOptions":{"noLib":true,"types":["node"]}}"#, &UNKNOWN),
        (r#"{"compilerOptions":{"noLib":true,"types":["jest"]}}"#, &[]),
        (r#"{"extends":"./none.json"}"#, &UNKNOWN),
        (r#"{"extends":"./jest.json"}"#, &[]),
        (r#"{"extends":"./unset.json"}"#, &[]),
        // Only the directories in `typeRoots` count.
        (r#"{"compilerOptions":{"noLib":true,"typeRoots":["empty"]}}"#, &INSTALL),
    ] {
        let files = [
            TEST,
            ("tsconfig.json", config),
            ("none.json", r#"{"compilerOptions":{"noLib":true,"types":[]}}"#),
            ("jest.json", r#"{"compilerOptions":{"noLib":true,"types":["jest"]}}"#),
            ("unset.json", UNSET.1),
            JEST,
            node,
            FIVE,
        ];
        check(&files, expected);
    }
    let roots = r#"{"compilerOptions":{"noLib":true,"typeRoots":["typings"]},"files":["a.ts"]}"#;
    check(&[TEST, ("tsconfig.json", roots), own, FIVE], &[]);
}

#[test]
fn directories_above() {
    let unused = ("tsconfig.json", r#"{"files":[]}"#);
    let test = ("packages/app/a.ts", TEST.1);
    let config = ("packages/app/tsconfig.json", UNSET.1);
    check(&[test, config, unused, JEST, FIVE], &[]);
    // An installed version 6 that is nearer counts.
    let nearer = ("packages/app/node_modules/typescript/package.json", SIX.1);
    check(&[test, config, unused, JEST, FIVE, nearer], &UNKNOWN);
}

#[test]
fn types_that_are_installed_later() {
    let node = ("node_modules/@types/node/index.d.ts", "declare const process: any\n");
    for before in [&[TEST, UNSET, FIVE][..], &[TEST, UNSET, FIVE, node]] {
        let project = Project::new(before);
        assert_eq!(current_errors(&project), INSTALL);
        project.change_on_disk(JEST.0, Some(JEST.1));
        assert_eq!(current_errors(&project), [""; 0], "{before:?}");
        project.change_on_disk(JEST.0, None);
        assert_eq!(current_errors(&project), INSTALL);
        project.close();
    }
    for (directory, name) in
        [("node_modules/@types/jest", "index.d.ts"), ("node_modules/@types", "jest/index.d.ts")]
    {
        let project = Project::new(&[TEST, UNSET, FIVE]);
        assert_eq!(current_errors(&project), INSTALL);
        project.create_in(directory, name, JEST.1);
        assert_eq!(current_errors(&project), [""; 0], "{directory}");
        project.close();
    }
}

#[test]
fn root_directory() {
    let app = ("app/a.ts", "/*|*/import { b } from '../lib/b'\nb\n");
    let lib = ("lib/b.ts", "export const b = 1\n");
    let unused = ("tsconfig.json", r#"{"files":[]}"#);
    let outside = ["6059 '../lib/b'"];
    for (options, typescript, expected) in [
        (r#""outDir":"out""#, FIVE, &[][..]),
        (r#""outDir":"out""#, SIX, &outside),
        (r#""outDir":"out","rootDir":".""#, FIVE, &outside),
        (r#""outDir":"out","rootDir":"..""#, SIX, &[]),
    ] {
        let config = format!(r#"{{"compilerOptions":{{"noLib":true,{options}}}}}"#);
        check(&[app, lib, unused, ("app/tsconfig.json", &config), typescript], expected);
    }
}
