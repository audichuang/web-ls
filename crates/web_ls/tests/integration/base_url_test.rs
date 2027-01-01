//! Projects that still set `baseUrl`, which TypeScript 7 no longer reads.

use tsrs_lsproto::{self as lsproto, Method};

use crate::harness::{Project, changed_files};
use crate::vue_test::errors;

const SHARED: (&str, &str) = ("src/app/shared.ts", "export class Shared {}");

fn config(options: &str) -> String {
    format!(
        r#"{{"compilerOptions":{{"noLib":true,"module":"es2022","moduleResolution":"bundler"{options}}}}}"#
    )
}

/// The errors in a file that has these imports.
fn problems(files: &[(&str, &str)], imports: &str) -> Vec<String> {
    let text = format!("/*|*/{imports}");
    let mut all = files.to_vec();
    all.push(("src/use.ts", &text));
    errors(Project::new(&all))
}

#[test]
fn rename_changes_every_import() {
    for (options, import) in [
        (r#","baseUrl":"./""#, "src/app/shared"),
        (r#","baseUrl":"./src""#, "app/shared"),
        (r#","baseUrl":"./src","paths":{"@app/*":["app/*"]}"#, "@app/shared"),
        (r#","baseUrl":"./src","paths":{"@app/*":["app/*"]}"#, "app/shared"),
    ] {
        let project = Project::new(&[
            ("tsconfig.json", &config(options)),
            ("src/app/shared.ts", "export class /*|*/Shared {}"),
            ("src/app/relative.ts", "import { Shared } from './shared';\nnew Shared();"),
            ("src/app/base.ts", &format!("import {{ Shared }} from '{import}';\nnew Shared();")),
        ]);
        let edit: lsproto::RenameResponse =
            project.typed(Method::TEXT_DOCUMENT_RENAME, r#","newName":"Renamed""#);
        assert_eq!(
            changed_files(&edit.workspace_edit.expect("no edit")),
            ["src/app/base.ts", "src/app/relative.ts", "src/app/shared.ts"],
            "{options} {import}"
        );
        project.close();
    }
}

#[test]
fn options_from_extended_configurations() {
    let extending =
        |options: &str| config(options).replacen('{', r#"{"extends":"./config/base.json","#, 1);
    let both = "import { Shared } from '@app/shared';\nimport * as all from 'app/shared';";
    for (own, base, imports) in [
        // The directory is that of the file that has the option.
        ("", r#","baseUrl":"../src""#, "import { Shared } from 'app/shared';"),
        (r#","paths":{"@app/*":["app/*"]}"#, r#","baseUrl":"../src""#, both),
        (r#","baseUrl":"src""#, r#","paths":{"@app/*":["app/*"]}"#, both),
        (r#","baseUrl":"src""#, r#","baseUrl":"../other","paths":{"@app/*":["app/*"]}"#, both),
        ("", r#","baseUrl":"${configDir}/src","paths":{"@app/*":["app/*"]}"#, both),
    ] {
        let files =
            [SHARED, ("tsconfig.json", &extending(own)), ("config/base.json", &config(base))];
        assert_eq!(problems(&files, imports), [""; 0], "{own} {base}");
    }
}

#[test]
fn packages_and_own_patterns() {
    let package = [
        ("node_modules/pkg/package.json", r#"{"name":"pkg","types":"index.d.ts"}"#),
        ("node_modules/pkg/index.d.ts", "export const fromPackage: 1;"),
    ];
    let with = |options: &str, more: &[(&str, &str)], imports: &str| {
        let config = config(options);
        let mut files = vec![SHARED, ("tsconfig.json", &config)];
        files.extend(package);
        files.extend(more);
        problems(&files, imports)
    };
    let base = r#","baseUrl":"src""#;
    assert_eq!(with(base, &[], "import { fromPackage } from 'pkg';"), [""; 0]);
    assert_eq!(with(base, &[], "import 'app/shared';\nimport x from 'none';"), ["2307 'none'"]);
    // As in TypeScript 6, a directory comes before the package with its name.
    let directory = [("src/pkg/index.ts", "export const fromDirectory = 1;")];
    assert_eq!(with(base, &directory, "import { fromDirectory } from 'pkg';"), [""; 0]);
    // The project's own pattern for all names is the only one.
    let own = r#","baseUrl":"src","paths":{"*":["types/*"]}"#;
    let types = [("src/types/one.ts", "export const one = 1;")];
    assert_eq!(
        with(own, &types, "import { one } from 'one';\nimport { fromPackage } from 'pkg';"),
        [""; 0]
    );
    assert_eq!(with(own, &types, "import { Shared } from 'app/shared';"), ["2307 'app/shared'"]);
    // Without the option nothing changes.
    let paths = r#","paths":{"@app/*":["./src/app/*"]}"#;
    assert_eq!(
        with(paths, &[], "import { Shared } from '@app/shared';\nimport * as a from 'app/shared';"),
        ["2307 'app/shared'"]
    );
}

#[test]
fn packages_with_the_resolution_node() {
    let node = |options: &str| config(options).replace("bundler", "node");
    let text = "/*|*/import { ui } from '@org/ui';\nimport { icon } from '@org/ui/icons';\n\
                import { a } from 'untyped';\nimport { listed } from '@org/ui/listed';";
    let with = |config: &str| {
        errors(Project::new(&[
            ("node_modules/@org/config/tsconfig.json", r#"{"compilerOptions":{"baseUrl":"./"}}"#),
            (
                "node_modules/@org/ui/package.json",
                r#"{"name":"@org/ui","types":"index.d.ts","exports":{"./listed":{"types":"./a/b.d.ts"}}}"#,
            ),
            ("node_modules/@org/ui/index.d.ts", "export const ui: 1;"),
            ("node_modules/@org/ui/icons.d.ts", "export const icon: 1;"),
            ("node_modules/@org/ui/a/b.d.ts", "export const listed: 1;"),
            (
                "node_modules/untyped/package.json",
                r#"{"name":"untyped","types":"types/a.d.ts","exports":{".":"./js/a.js"}}"#,
            ),
            ("node_modules/untyped/js/a.js", "export const a = 1;"),
            ("node_modules/untyped/types/a.d.ts", "export const a: 1;"),
            ("tsconfig.json", config),
            ("src/use.ts", text),
        ]))
    };
    // As in TypeScript 5 and 6, an import can lead to what `exports` do not list.
    let base = r#","baseUrl":"src""#;
    assert_eq!(with(&node(base)), [""; 0]);
    // `paths` are relative to the package with the option, so they lead to nothing.
    let paths = node(r#","paths":{"@org/ui":["ui/index"]}"#);
    assert_eq!(with(&paths.replacen('{', r#"{"extends":"@org/config","#, 1)), [""; 0]);

    let refused = ["2307 '@org/ui'", "2307 '@org/ui/icons'", "7016 'untyped'"];
    assert_eq!(with(&config(base)), refused);
    // Without `baseUrl` nothing changes.
    assert_eq!(with(&node("")), refused);
}

#[test]
fn problems_of_the_configuration() {
    let of = |options: &str| {
        let project = Project::new(&[
            ("tsconfig.json", &config(options)),
            ("src/app/shared.ts", "/*|*/export class Shared {}"),
        ]);
        let codes = project.published("tsconfig.json");
        project.close();
        codes
    };
    assert_eq!(of(r#","baseUrl":"src","paths":{"@app/*":["app/*"]}"#), [5102]);
    assert_eq!(of(r#","paths":{"@app/*":["app/*"]}"#), [5090]);
}

#[test]
fn added_imports() {
    let import = |options: &str, file: &str| {
        let project = Project::new(&[
            SHARED,
            ("tsconfig.json", &config(options)),
            (file, "/*|*/new Shared();"),
        ]);
        let actions = project.code_actions("source.addMissingImports", "[]");
        let edit = actions[0].edit.clone().expect("no edit");
        let text = project.apply(edit).remove(0).1;
        project.close();
        text.lines().next().unwrap().to_string()
    };
    let base = r#","baseUrl":"src""#;
    assert_eq!(import(base, "src/app/use.ts"), r#"import { Shared } from "./shared";"#);
    assert_eq!(import(base, "src/a/b/use.ts"), r#"import { Shared } from "app/shared";"#);
    let paths = r#","baseUrl":"src","paths":{"@app/*":["app/*"]}"#;
    assert_eq!(import(paths, "src/a/b/use.ts"), r#"import { Shared } from "@app/shared";"#);
}

#[test]
fn added_imports_of_a_referenced_project() {
    let project = Project::new(&[
        (
            "tsconfig.json",
            &config(r#","baseUrl":".""#).replacen(
                '{',
                r#"{"include":["packages/ui/app"],"references":[{"path":"./packages/ui/lib"}],"#,
                1,
            ),
        ),
        (
            "packages/ui/lib/tsconfig.json",
            &config(r#","composite":true,"rootDir":"src","outDir":"dist""#),
        ),
        ("packages/ui/lib/src/shared.ts", "export class Shared {}"),
        ("packages/ui/app/other.ts", "import { Shared } from '../lib/src/shared';\nnew Shared();"),
        ("packages/ui/app/use.ts", "/*|*/new Shared();"),
    ]);
    let actions = project.code_actions("source.addMissingImports", "[]");
    let edit = actions[0].edit.clone().expect("no edit");
    // Not "packages/ui/lib/dist/shared", the output.
    assert_eq!(
        project.apply(edit)[0].1.lines().next(),
        Some(r#"import { Shared } from "../lib/src/shared";"#)
    );
    project.close();
}
