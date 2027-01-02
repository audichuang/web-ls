//! Projects whose `tsconfig.json` lists a config for the application, one for its tests and often one for the editor.

use tsrs_lsproto::{self as lsproto, Method};

use crate::harness::Project;

const APP: &str = r#"{"extends":"./tsconfig.json","files":["src/main.ts"],"include":[]}"#;
const SPEC: &str = r#"{"extends":"./tsconfig.json","include":["src/**/*.spec.ts"]}"#;
const EDITOR: &str = r#"{"extends":"./tsconfig.json","include":["src/**/*.ts"]}"#;

fn solution(references: &str) -> String {
    format!(
        r#"{{"files":[],"include":[],"compilerOptions":{{"noLib":true}},"references":[{references}]}}"#
    )
}

/// The first references are those of Nx, the others those of the Angular CLI.
fn solutions() -> [String; 2] {
    let (app, spec) = (r#"{"path":"./tsconfig.app.json"}"#, r#"{"path":"./tsconfig.spec.json"}"#);
    [
        solution(&format!(r#"{app},{spec},{{"path":"./tsconfig.editor.json"}}"#)),
        solution(&format!("{app},{spec}")),
    ]
}

fn project(solution: &str, app: &str, spec: &str) -> Project {
    Project::new(&[
        ("tsconfig.json", solution),
        ("tsconfig.app.json", app),
        ("tsconfig.spec.json", spec),
        ("tsconfig.editor.json", EDITOR),
        ("src/main.ts", "import { Shared } from './shared';\nnew Shared();\nimport './other';\n"),
        ("src/shared.ts", "export class /*|*/Shared {}\n"),
        ("src/shared.spec.ts", "import { Shared } from './shared';\nnew Shared();\n"),
        ("src/other.ts", "export {};\n"),
    ])
}

fn references(project: &Project) -> Vec<String> {
    let response: lsproto::ReferencesResponse = project
        .typed(Method::TEXT_DOCUMENT_REFERENCES, r#","context":{"includeDeclaration":true}"#);
    project.show(response.locations)
}

/// For files that the harness does not know. Once for each place.
fn files_with_references(project: &Project) -> Vec<String> {
    let response: lsproto::ReferencesResponse = project
        .typed(Method::TEXT_DOCUMENT_REFERENCES, r#","context":{"includeDeclaration":true}"#);
    let places = response.locations.unwrap_or_default();
    places.iter().map(|place| place.uri.file_name().replacen("/p/", "", 1)).collect()
}

const IN_APP: [&str; 3] =
    ["src/main.ts:1:Shared", "src/main.ts:2:Shared", "src/shared.ts:1:Shared"];

fn references_reach_tests(solution: &str) {
    let project = project(solution, APP, SPEC);
    let mut everywhere = IN_APP.to_vec();
    everywhere.extend(["src/shared.spec.ts:1:Shared", "src/shared.spec.ts:2:Shared"]);
    everywhere.sort_unstable();
    assert_eq!(references(&project), everywhere);
    // The other projects are loaded now.
    assert_eq!(references(&project), everywhere);
    project.close();
}

fn rename_reaches_tests(solution: &str) {
    let project = project(solution, APP, SPEC);
    let rename: lsproto::RenameResponse =
        project.typed(Method::TEXT_DOCUMENT_RENAME, r#","newName":"Common""#);
    let renamed = project.apply(rename.workspace_edit.unwrap());
    let names: Vec<&str> = renamed.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["src/main.ts", "src/shared.spec.ts", "src/shared.ts"]);
    assert!(renamed.iter().all(|(_, text)| !text.contains("Shared")));
    project.close();
}

#[test]
fn references_with_a_config_for_the_editor() {
    references_reach_tests(&solutions()[0]);
}

#[test]
fn references_without_a_config_for_the_editor() {
    references_reach_tests(&solutions()[1]);
}

#[test]
fn rename_with_a_config_for_the_editor() {
    rename_reaches_tests(&solutions()[0]);
}

#[test]
fn rename_without_a_config_for_the_editor() {
    rename_reaches_tests(&solutions()[1]);
}

/// A config that was read before the search would not have the new file, of which the server was not told.
#[test]
fn only_a_search_loads_the_other_configs() {
    for solution in solutions() {
        let mut project = project(&solution, APP, SPEC);
        project.visit("src/shared.ts");
        project.edit_script("src/main.ts", "import { Shared } from './shared';\nShared;\n");
        project.type_text("Typed");
        for method in [
            Method::TEXT_DOCUMENT_COMPLETION,
            Method::TEXT_DOCUMENT_DIAGNOSTIC,
            Method::TEXT_DOCUMENT_DOCUMENT_SYMBOL,
            Method::TEXT_DOCUMENT_DEFINITION,
        ] {
            project.request(method, "").unwrap();
        }
        project.write_unnoticed("src/new.spec.ts", "import { TypedShared } from './shared';\n");
        let found = files_with_references(&project);
        assert!(found.contains(&"src/new.spec.ts".to_string()), "{found:?}");
        project.close();
    }
}

/// As above, only a config that is read again has the new file.
#[test]
fn the_other_configs_are_unloaded_with_the_last_file_that_needs_them() {
    for solution in solutions() {
        let project = Project::new(&[
            ("tsconfig.json", &solution),
            ("tsconfig.app.json", APP),
            ("tsconfig.spec.json", SPEC),
            ("tsconfig.editor.json", EDITOR),
            ("src/main.ts", "import './shared';\n"),
            ("src/shared.ts", "export class /*|*/Shared {}\n"),
            ("src/old.spec.ts", "import { Shared } from './shared';\n"),
            ("elsewhere/tsconfig.json", r#"{"compilerOptions":{"noLib":true}}"#),
            ("elsewhere/a.ts", "export {};\n"),
            ("elsewhere/b.ts", "export {};\n"),
        ]);
        let old = ["src/old.spec.ts", "src/shared.ts"];
        let found = || {
            let mut found = files_with_references(&project);
            found.sort();
            found
        };
        assert_eq!(found(), old);
        project.write_unnoticed("src/new.spec.ts", "import { Shared } from './shared';\n");
        // What is not needed is unloaded when a file is opened.
        project.open_script("src/main.ts");
        project.close_script("src/shared.ts");
        project.open_script("elsewhere/a.ts");
        project.visit("elsewhere/a.ts");
        project.open_script("src/shared.ts");
        assert_eq!(found(), old);

        project.close_script("src/shared.ts");
        project.close_script("src/main.ts");
        project.open_script("elsewhere/b.ts");
        project.visit("elsewhere/b.ts");
        project.open_script("src/shared.ts");
        assert_eq!(found(), ["src/new.spec.ts", "src/old.spec.ts", "src/shared.ts"]);
        project.close();
    }
}

#[test]
fn a_moved_file_is_followed_by_tests_that_are_not_open() {
    for solution in solutions() {
        let project = project(&solution, APP, SPEC);
        let files =
            r#","files":[{"oldUri":"file:///p/src/shared.ts","newUri":"file:///p/src/common.ts"}]"#;
        let edit: lsproto::WillRenameFilesResponse =
            project.typed(Method::WORKSPACE_WILL_RENAME_FILES, files);
        let edit = edit.workspace_edit.unwrap();
        assert_eq!(crate::harness::changed_files(&edit), ["src/main.ts", "src/shared.spec.ts"]);
        project.close();
    }
}

/// What a search loaded stays while a file of the same solution is open: a config that is read again would find the new
/// file, of which the server was not told.
#[test]
fn the_other_configs_are_read_once() {
    for solution in solutions() {
        let project = project(&solution, APP, SPEC);
        let found = references(&project);
        project.write_unnoticed("src/new.spec.ts", "import { Shared } from './shared';\n");
        // Opening a file unloads what no open file needs. The second time, nothing searched since the first.
        for name in ["src/main.ts", "src/other.ts"] {
            project.edit_script(name, project.text(&format!("/p/{name}")));
            project.visit(name);
        }
        assert_eq!(references(&project), found);
        project.close();
    }
}

/// The project of the tests is only read by a search, and then follows all changes since the last one.
#[test]
fn several_files_change_between_two_searches() {
    for solution in solutions() {
        let project = project(&solution, APP, SPEC);
        references(&project);
        let without = "import { Shared } from './shared';\n";
        project.edit_script("src/shared.spec.ts", without);
        project.edit_script("src/main.ts", without);
        let once =
            ["src/main.ts:1:Shared", "src/shared.spec.ts:1:Shared", "src/shared.ts:1:Shared"];
        assert_eq!(references(&project), once);
        // The second change brings a new import, for which the program is built again.
        project.replace_script("src/main.ts", "import { Shared } from './shared';\n    Shared;\n");
        project.replace_script("src/shared.spec.ts", "import './other';\n");
        assert_eq!(references(&project), IN_APP);
        project.close();
    }
}

#[test]
fn a_changed_import_without_quotes_is_followed() {
    let project = Project::new(&[
        ("src/main.ts", "import(`/*|*/./old`);\n"),
        ("src/old.ts", "export const a = 1;\n"),
        ("src/new.ts", "export const a = 1;\n"),
    ]);
    let target = || {
        let found = project.request(Method::TEXT_DOCUMENT_DEFINITION, "");
        format!("{found:?}")
    };
    assert!(target().contains("src/old.ts"), "{}", target());
    project.edit_script("src/old.ts", "export const a = 2;\n");
    project.replace_script("src/main.ts", "import(`./new`);\n");
    assert!(target().contains("src/new.ts"), "{}", target());
    project.close();
}

#[test]
fn tests_that_are_added_later_are_found() {
    let [nx, _] = solutions();
    let project = project(&nx, APP, SPEC);
    let found = references(&project).len();
    project.change_on_disk("src/new.spec.ts", Some("import { Shared } from './shared';\n"));
    assert_eq!(files_with_references(&project).len(), found + 1);
    project.close();
}

/// Each config can be the only one that leads to a file.
#[test]
fn configs_that_differ_are_all_searched() {
    let [nx, cli] = solutions();
    // Only the tests know where `@helper` is.
    let paths = r#"{"extends":"./tsconfig.json","files":["src/shared.spec.ts"],"compilerOptions":{"paths":{"@helper":["./tests/helper.ts"]}}}"#;
    let composite = r#"{"extends":"./tsconfig.json","files":["src/shared.ts","src/shared.spec.ts"],"compilerOptions":{"composite":true}}"#;
    for (solution, spec, place) in
        [(&nx, paths, "tests/helper.ts:1:Shared"), (&cli, composite, "src/shared.spec.ts:1:Shared")]
    {
        let project = Project::new(&[
            ("tsconfig.json", solution),
            ("tsconfig.app.json", APP),
            ("tsconfig.spec.json", spec),
            ("tsconfig.editor.json", EDITOR),
            ("src/main.ts", "import { Shared } from './shared';\nnew Shared();\n"),
            ("src/shared.ts", "export class /*|*/Shared {}\n"),
            ("src/shared.spec.ts", "import { Shared } from './shared';\nimport '@helper';\n"),
            ("tests/helper.ts", "import { Shared } from '../src/shared';\n"),
        ]);
        let found = references(&project);
        assert!(found.iter().any(|one| one == place), "{found:?}");
        project.close();
    }
}

/// The same `paths` lead elsewhere from another directory.
#[test]
fn the_same_paths_in_another_directory() {
    let config = |main: &str| {
        format!(
            r#"{{"files":[{main}],"compilerOptions":{{"noLib":true,"paths":{{"@helper":["./helper.ts"]}}}}}}"#
        )
    };
    let listed = solution(r#"{"path":"./app.json"},{"path":"./spec/tsconfig.json"}"#);
    let project = Project::new(&[
        ("tsconfig.json", &listed),
        ("app.json", &config(r#""src/main.ts","src/shared.ts""#)),
        ("spec/tsconfig.json", &config(r#""../src/main.ts""#)),
        ("src/main.ts", "import '@helper';\n"),
        ("src/shared.ts", "export class /*|*/Shared {}\n"),
        ("helper.ts", "export {};\n"),
        ("spec/helper.ts", "import { Shared } from '../src/shared';\n"),
    ]);
    assert_eq!(references(&project), ["spec/helper.ts:1:Shared", "src/shared.ts:1:Shared"]);
    project.close();
}

/// The nearest `tsconfig.json` of the configs is not always the one that lists them.
#[test]
fn a_solution_above_another_config() {
    let listed = solution(r#"{"path":"./configs/app.json"},{"path":"./configs/spec.json"}"#);
    let project = Project::new(&[
        ("tsconfig.json", &listed),
        ("configs/tsconfig.json", r#"{"files":["tool.ts"],"compilerOptions":{"noLib":true}}"#),
        ("configs/app.json", r#"{"files":["../src/main.ts"],"compilerOptions":{"noLib":true}}"#),
        ("configs/spec.json", r#"{"files":["../src/a.spec.ts"],"compilerOptions":{"noLib":true}}"#),
        ("configs/tool.ts", "export {};\n"),
        ("src/main.ts", "import { Shared } from './shared';\n"),
        ("src/a.spec.ts", "import { Shared } from './shared';\n"),
        ("src/shared.ts", "export class /*|*/Shared {}\n"),
    ]);
    assert_eq!(
        references(&project),
        ["src/a.spec.ts:1:Shared", "src/main.ts:1:Shared", "src/shared.ts:1:Shared"]
    );
    project.close();
}

/// A search loads the project of the editor, which must not answer for the opened file from then on.
#[test]
fn the_project_of_an_opened_file_stays() {
    let config = |files: &str, target: &str| {
        format!(
            r#"{{"extends":"./tsconfig.json",{files},"compilerOptions":{{"paths":{{"@value":["./src/{target}.ts"]}}}}}}"#
        )
    };
    // By name, the config of the editor is the first.
    let listed = solution(r#"{"path":"./tsconfig.lib.json"},{"path":"./tsconfig.editor.json"}"#);
    let project = Project::new(&[
        ("tsconfig.json", &listed),
        ("tsconfig.lib.json", &config(r#""files":["src/shared.ts"]"#, "real")),
        ("tsconfig.editor.json", &config(r#""include":["src/**/*.ts"]"#, "mock")),
        ("src/real.ts", "export const value = 'real';\n"),
        ("src/mock.ts", "export const value = 'mock';\n"),
        ("src/shared.ts", "import { value } from '@value';\nexport const shared = /*|*/value;\n"),
        ("src/other.ts", "import { value } from './real';\n"),
    ]);
    let hover = || format!("{:?}", project.request(Method::TEXT_DOCUMENT_HOVER, ""));
    assert!(hover().contains("real"), "{}", hover());
    project.edit_script("src/real.ts", "export const value = 'real' as const;\n");
    // For the editor, the name is the one of the mock. The second search finds that project loaded.
    for _ in 0..2 {
        let found = references(&project);
        for name in ["real", "mock", "other"] {
            assert!(found.contains(&format!("src/{name}.ts:1:value")), "{name}: {found:?}");
        }
    }
    // A request for another file comes with the change, so that nothing looks for the project of this one.
    project.change_on_disk("unrelated.ts", Some("export {};\n"));
    project.visit("src/real.ts");
    assert!(hover().contains("real"), "{}", hover());
    project.close();
}

/// The project of another open file must not decide whether the tests can have the moved file.
#[test]
fn a_moved_file_after_an_edit_in_another_project() {
    let listed = solution(
        r#"{"path":"./tsconfig.app.json"},{"path":"./tsconfig.node.json"},{"path":"./tsconfig.vitest.json"}"#,
    );
    let config = |files: &str, composite: bool| {
        format!(
            r#"{{"files":[{files}],"compilerOptions":{{"noLib":true,"composite":{composite}}}}}"#
        )
    };
    let project = Project::new(&[
        ("tsconfig.json", &listed),
        ("tsconfig.app.json", &config(r#""src/shared.ts""#, false)),
        ("tsconfig.node.json", &config(r#""vite.config.ts""#, false)),
        ("tsconfig.vitest.json", &config(r#""src/shared.ts","src/shared.test.ts""#, true)),
        ("vite.config.ts", "export {};\n"),
        ("src/shared.ts", "export class /*|*/Shared {}\n"),
        ("src/shared.test.ts", "import { Shared } from './shared';\n"),
    ]);
    project.visit("vite.config.ts");
    project.edit_script("vite.config.ts", "export const edited = 1;\n");
    let files =
        r#","files":[{"oldUri":"file:///p/src/shared.ts","newUri":"file:///p/src/common.ts"}]"#;
    let edit: lsproto::WillRenameFilesResponse =
        project.typed(Method::WORKSPACE_WILL_RENAME_FILES, files);
    let changed = crate::harness::changed_files(&edit.workspace_edit.unwrap());
    assert!(changed.iter().any(|name| name == "src/shared.test.ts"), "{changed:?}");
    project.close();
}

#[test]
fn a_moved_file_is_edited_once_and_in_every_config() {
    let config = |files: &str, name: &str| {
        format!(
            r#"{{"extends":"./tsconfig.json",{files},"compilerOptions":{{"paths":{{"@old/*":["./src/old/*.ts"],"@{name}/*":["./src/new/*.ts"]}}}}}}"#
        )
    };
    let [nx, _] = solutions();
    // By name, the config of the editor is the first.
    let nx = nx.replace("tsconfig.app.json", "tsconfig.lib.json");
    let spec = r#""references":[{"path":"./tsconfig.more.json"}],"files":["src/old/foo.ts","src/a.spec.ts"]"#;
    let project = Project::new(&[
        ("tsconfig.json", &nx),
        ("tsconfig.lib.json", &config(r#""files":["src/main.ts"]"#, "app")),
        ("tsconfig.spec.json", &config(spec, "spec")),
        (
            "tsconfig.more.json",
            r#"{"compilerOptions":{"composite":true},"files":["src/old/foo.ts"]}"#,
        ),
        ("tsconfig.editor.json", &config(r#""include":["src/**/*.ts"]"#, "editor")),
        ("src/main.ts", "import { foo } from '@old/foo';\n/*|*/foo;\n"),
        ("src/old/foo.ts", "export const foo = 1;\n"),
        ("src/a.spec.ts", "import { foo } from '@old/foo';\n"),
    ]);
    let files =
        r#","files":[{"oldUri":"file:///p/src/old/foo.ts","newUri":"file:///p/src/new/foo.ts"}]"#;
    let edit: lsproto::WillRenameFilesResponse =
        project.typed(Method::WORKSPACE_WILL_RENAME_FILES, files);
    // Panics if edits overlap.
    let changed = project.apply(edit.workspace_edit.unwrap());
    let text = |name: &str| &changed.iter().find(|(path, _)| path == name).expect(name).1;
    assert!(text("src/main.ts").starts_with("import { foo } from '@app/foo';"), "{changed:?}");
    assert!(text("src/a.spec.ts").starts_with("import { foo } from '@spec/foo';"), "{changed:?}");
    for config in ["tsconfig.spec.json", "tsconfig.more.json"] {
        assert!(text(config).contains("src/new/foo.ts"), "{changed:?}");
    }
    project.close();
}

#[test]
fn settings_that_keep_projects_apart_are_respected() {
    let [nx, _] = solutions();
    let without = |text: &str, option: &str| {
        text.replacen(r#""noLib":true"#, &format!(r#""noLib":true,"{option}":true"#), 1)
    };
    let alone = APP.replacen('{', r#"{"compilerOptions":{"disableSolutionSearching":true},"#, 1);
    for (solution, app) in
        [(without(&nx, "disableReferencedProjectLoad"), APP), (nx.clone(), alone.as_str())]
    {
        let project = project(&solution, app, SPEC);
        let found = references(&project);
        assert!(!found.iter().any(|place| place.contains("spec")), "{found:?}");
        project.close();
    }
}

/// The first search, which loads the other configs, asks them the same as the next one.
#[test]
fn a_module_is_not_mistaken_for_its_first_name() {
    for solution in solutions() {
        let project = Project::new(&[
            ("tsconfig.json", &solution),
            ("tsconfig.app.json", APP),
            ("tsconfig.spec.json", SPEC),
            ("tsconfig.editor.json", EDITOR),
            ("src/main.ts", "import './/*|*/shared';\nimport './first';\n"),
            ("src/shared.ts", "import { first } from './first';\nexport const shared = first;\n"),
            ("src/first.ts", "export const first = 1;\n"),
            ("src/first.spec.ts", "import { first } from './first';\nimport './shared';\n"),
        ]);
        for _ in 0..2 {
            let found = references(&project);
            assert!(found.iter().all(|place| !place.ends_with(":first")), "{found:?}");
        }
        project.close();
    }
}

/// The name is a type and a value, and the configs list the files of both the other way round.
#[test]
fn a_name_that_several_files_declare() {
    let config =
        |files: &str| format!(r#"{{"files":[{files}],"compilerOptions":{{"noLib":true}}}}"#);
    let app = config(r#""src/types.d.ts","src/values.d.ts","src/main.ts""#);
    let editor = config(r#""src/values.d.ts","src/types.d.ts","src/main.ts","src/extra.ts""#);
    let listed = solution(r#"{"path":"./tsconfig.app.json"},{"path":"./tsconfig.editor.json"}"#);
    let project = Project::new(&[
        ("tsconfig.json", &listed),
        ("tsconfig.app.json", &app),
        ("tsconfig.editor.json", &editor),
        ("src/types.d.ts", "interface Token {}\n"),
        ("src/values.d.ts", "declare var Token: number;\n"),
        ("src/main.ts", "export const x = /*|*/Token;\n"),
        ("src/extra.ts", "export const y = Token;\nexport type T = Token;\n"),
    ]);
    for _ in 0..2 {
        let found = references(&project);
        assert!(found.contains(&"src/extra.ts:1:Token".to_string()), "{found:?}");
        assert!(!found.contains(&"src/extra.ts:2:Token".to_string()), "{found:?}");
    }
    project.close();
}

/// The library is asked as the owner of the module, which the application has from a reference.
#[test]
fn a_module_of_a_referenced_project() {
    let listed = solution(r#"{"path":"./tsconfig.app.json"},{"path":"./tsconfig.spec.json"}"#);
    let project = Project::new(&[
        ("tsconfig.json", &listed),
        (
            "tsconfig.app.json",
            r#"{"files":["src/main.ts"],"references":[{"path":"./lib"}],"compilerOptions":{"noLib":true}}"#,
        ),
        (
            "tsconfig.spec.json",
            r#"{"files":["src/main.spec.ts"],"compilerOptions":{"noLib":true}}"#,
        ),
        (
            "lib/tsconfig.json",
            r#"{"files":["shared.ts","user.ts"],"compilerOptions":{"composite":true,"noLib":true}}"#,
        ),
        ("lib/shared.ts", "export function first() {}\n"),
        ("lib/user.ts", "import { first } from './shared';\nfirst();\n"),
        ("src/main.ts", "import '../lib//*|*/shared';\n"),
        ("src/main.spec.ts", "import { first } from '../lib/shared';\nfirst();\n"),
    ]);
    for _ in 0..2 {
        let found = references(&project);
        assert!(found.iter().all(|place| !place.ends_with(":first")), "{found:?}");
    }
    project.close();
}

/// Several names of one `export` have the same range around them.
#[test]
fn implementations_in_one_statement_are_all_kept() {
    let project = Project::new(&[
        ("tsconfig.json", &solutions()[0]),
        ("tsconfig.app.json", APP),
        ("tsconfig.spec.json", SPEC),
        ("tsconfig.editor.json", EDITOR),
        ("src/main.ts", "import { /*|*/Builder } from './forms';\nnew Builder();\n"),
        (
            "src/forms.d.ts",
            "declare class Builder {}\ndeclare class Untyped extends Builder {}\nexport { Builder, Untyped };\n",
        ),
        ("src/main.spec.ts", "import './main';\n"),
    ]);
    let implementations = || {
        let response: lsproto::ImplementationResponse =
            project.typed(Method::TEXT_DOCUMENT_IMPLEMENTATION, "");
        let links = response.definition_links.unwrap_or_default();
        let of_link = |link: lsproto::LocationLink| lsproto::Location {
            uri: link.target_uri,
            range: link.target_selection_range,
        };
        project.show(Some(links.into_iter().map(of_link).collect()))
    };
    let alone = implementations();
    assert!(alone.contains(&"src/forms.d.ts:3:Untyped".to_string()), "{alone:?}");
    // Now the project of the test has the file, too.
    project.edit_script("src/main.spec.ts", "import './main';\n");
    assert_eq!(implementations(), alone);
    project.close();
}
