//! A project with TypeScript before 6 loads `@types` packages and finds its root directory as that version does.

use crate::harness::Project;
use crate::vue_test::{current_errors, errors};

const FIVE: (&str, &str) = ("node_modules/typescript/package.json", r#"{"version":"5.9.3"}"#);
const SIX: (&str, &str) = ("node_modules/typescript/package.json", r#"{"version":"6.0.2"}"#);
const UNSET: (&str, &str) = ("tsconfig.json", r#"{"compilerOptions":{"noLib":true}}"#);
const TEST: (&str, &str) = ("a.ts", "/*|*/describe('a')\n");
const JEST: (&str, &str) =
    ("node_modules/@types/jest/index.d.ts", "declare function describe(name: any): void\n");
const LIB: (&str, &str) = ("lib/b.ts", "export const b = 1\n");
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
    // The first package can be reported as a change of `@types`.
    let project = Project::new(&[TEST, UNSET, FIVE, JEST]);
    assert_eq!(current_errors(&project), [""; 0]);
    project.replace_directory("node_modules/@types", &[], 0);
    assert_eq!(current_errors(&project), INSTALL);
    project.replace_directory("node_modules/@types", &[("jest/index.d.ts", JEST.1)], 0);
    assert_eq!(current_errors(&project), [""; 0]);
    project.close();
    for (directory, name, others) in [
        ("node_modules/@types/jest", "index.d.ts", 0),
        ("node_modules/@types/jest", "index.d.ts", 2000),
        ("node_modules/@types", "jest/index.d.ts", 0),
        ("node_modules", "@types/jest/index.d.ts", 0),
    ] {
        for before in [&[TEST, UNSET, FIVE][..], &[TEST, UNSET, FIVE, node]] {
            let project = Project::new(before);
            assert_eq!(current_errors(&project), INSTALL);
            project.create_in(directory, name, JEST.1, others);
            assert_eq!(current_errors(&project), [""; 0], "{directory} {others} {before:?}");
            project.close();
        }
    }
    // All packages are installed again, or for the first time. The built-in watcher reports a change.
    for before in [&[TEST, UNSET, FIVE][..], &[TEST, UNSET, node]] {
        let project = Project::new(before);
        assert_ne!(current_errors(&project), [""; 0]);
        let new = [("typescript/package.json", FIVE.1), ("@types/jest/index.d.ts", JEST.1)];
        project.replace_directory("node_modules", &new, 0);
        assert_eq!(current_errors(&project), [""; 0], "{before:?}");
        project.close();
    }
}

#[test]
fn a_package_that_is_removed() {
    let node = ("node_modules/@types/node/index.d.ts", "declare const process: any\n");
    let project = Project::new(&[TEST, UNSET, FIVE, node, JEST]);
    assert_eq!(current_errors(&project), [""; 0]);
    let before = project.published("tsconfig.json");
    project.replace_directory("node_modules/@types/jest", &[], 0);
    assert_eq!(current_errors(&project), INSTALL);
    // The configuration does not ask for it. The wrong option ends the wait.
    let options = r#"{"compilerOptions":{"noLib":true,"target":"none"}}"#;
    project.change_on_disk("tsconfig.json", Some(options));
    assert_eq!(current_errors(&project), INSTALL);
    loop {
        let after = project.published("tsconfig.json");
        assert!(!after.contains(&2688), "{after:?}");
        if after != before {
            break;
        }
    }
    project.close();
}

#[test]
fn a_package_whose_directory_is_removed_last() {
    let project = Project::new(&[TEST, UNSET, FIVE, JEST]);
    assert_eq!(current_errors(&project), [""; 0]);
    // An empty directory is an error, as in TypeScript 5.
    project.change_on_disk(JEST.0, None);
    assert_eq!(current_errors(&project), INSTALL);
    while !project.published("tsconfig.json").contains(&2688) {}
    project.replace_directory("node_modules/@types/jest", &[], 0);
    assert_eq!(current_errors(&project), INSTALL);
    while project.published("tsconfig.json").contains(&2688) {}
    project.close();
}

#[test]
fn a_version_that_changes() {
    let app = ("app/a.ts", "/*|*/import { b } from '../lib/b'\nb\ndescribe('a')\n");
    let config = ("app/tsconfig.json", r#"{"compilerOptions":{"noLib":true,"outDir":"out"}}"#);
    let unused = ("tsconfig.json", r#"{"files":[]}"#);
    let project = Project::new(&[app, LIB, config, unused, JEST, FIVE]);
    assert_eq!(current_errors(&project), [""; 0]);
    project.change_on_disk(SIX.0, Some(SIX.1));
    assert_eq!(current_errors(&project), ["6059 '../lib/b'", "2593 describe"]);
    project.change_on_disk(FIVE.0, Some(FIVE.1));
    assert_eq!(current_errors(&project), [""; 0]);
    project.change_on_disk(FIVE.0, None);
    assert_eq!(current_errors(&project), ["6059 '../lib/b'", "2593 describe"]);
    project.close();
}

#[test]
fn root_directory() {
    let app = ("app/a.ts", "/*|*/import { b } from '../lib/b'\nb\n");
    let unused = ("tsconfig.json", r#"{"files":[]}"#);
    let outside = ["6059 '../lib/b'"];
    for (options, typescript, expected) in [
        (r#""outDir":"out""#, FIVE, &[][..]),
        (r#""outDir":"out""#, SIX, &outside),
        (r#""outDir":"out","rootDir":".""#, FIVE, &outside),
        (r#""outDir":"out","composite":true"#, FIVE, &["6059 '../lib/b'", "6307 '../lib/b'"]),
        (r#""outDir":"out","rootDir":"..""#, SIX, &[]),
    ] {
        let config = format!(r#"{{"compilerOptions":{{"noLib":true,{options}}}}}"#);
        check(&[app, LIB, unused, ("app/tsconfig.json", &config), typescript], expected);
    }
    // TypeScript 6 also wants `rootDir` if all files are in one directory.
    let config = r#"{"compilerOptions":{"noLib":true,"outDir":"out"}}"#;
    for (typescript, expected) in [(FIVE, false), (SIX, true)] {
        let project = Project::new(&[("src/a.ts", TEST.1), ("tsconfig.json", config), typescript]);
        current_errors(&project);
        assert_eq!(project.published("tsconfig.json").contains(&5011), expected);
        project.close();
    }
}
