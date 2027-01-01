//! `package.json` and `tsconfig.json`.

use tsrs_lsproto::{self as lsproto, Method};

use crate::harness::Project;

fn labels(file: &str, text: &str) -> Vec<String> {
    let installed = r#"{ "name": "dep", "version": "1.2.3" }"#;
    let project =
        Project::new(&[(file, text), ("node_modules/dep/package.json", installed), ("a.ts", "")]);
    let response: lsproto::CompletionResponse = project.typed(Method::TEXT_DOCUMENT_COMPLETION, "");
    project.close();
    let items = response.list.map(|list| list.items).or(response.items).unwrap_or_default();
    items.into_iter().map(|item| item.label).collect()
}

/// The text after accepting the item.
fn accepted(file: &str, text: &str, label: &str) -> String {
    let installed = r#"{ "name": "dep", "version": "1.2.3" }"#;
    let project = Project::new(&[(file, text), ("node_modules/dep/package.json", installed)]);
    let response: lsproto::CompletionResponse = project.typed(Method::TEXT_DOCUMENT_COMPLETION, "");
    let items = response.list.map(|list| list.items).or(response.items).unwrap_or_default();
    let item = items.into_iter().find(|item| item.label == label).expect(label);
    let edit = item.text_edit.unwrap().text_edit.unwrap();
    let mut changes = tsrs_core::collections::OrderedMap::default();
    changes.insert(project.uri(), vec![edit]);
    let edit = lsproto::WorkspaceEdit { changes: Some(changes), ..Default::default() };
    let mut changed = project.apply(edit);
    project.close();
    changed.pop().unwrap().1
}

#[test]
fn completion() {
    let fields = labels("package.json", "{ \"name\": \"a\", /*|*/ }");
    assert!(fields.iter().any(|label| label == "devDependencies"));
    assert!(!fields.iter().any(|label| label == "name"), "it is there already");
    assert_eq!(labels("package.json", "{ \"type\": \"/*|*/\" }"), ["module", "commonjs"]);
    assert_eq!(labels("package.json", "{ \"dependencies\": { \"/*|*/\" } }"), ["dep"]);
    assert_eq!(
        labels("package.json", "{ \"dependencies\": { \"dep\": /*|*/ } }")[..2],
        ["^1.2.3", "~1.2.3"]
    );

    let options =
        labels("tsconfig.json", "{ \"compilerOptions\": { \"strict\": true, \"/*|*/\" } }");
    assert!(options.iter().any(|label| label == "noUncheckedIndexedAccess"));
    assert!(!options.iter().any(|label| label == "strict" || label == "help"));
    let modules = labels("tsconfig.json", "{ \"compilerOptions\": { \"module\": \"/*|*/\" } }");
    assert!(modules.iter().any(|label| label == "nodenext"));
    let libraries = labels(
        "tsconfig.json",
        "{ // why\n \"compilerOptions\": { \"lib\": [\"dom\", \"/*|*/\"] } }",
    );
    assert!(libraries.iter().any(|label| label == "es2022"));
    assert_eq!(
        labels("tsconfig.app.json", "{ \"compilerOptions\": { \"strict\": /*|*/ } }"),
        ["true", "false"]
    );
}

#[test]
fn nested_fields() {
    for (file, text, expected) in [
        ("package.json", "{ \"engines\": { \"/*|*/\" } }", "node"),
        ("package.json", "{ \"exports\": { \".\": { \"/*|*/\" } } }", "import"),
        ("package.json", "{ \"publishConfig\": { \"access\": \"/*|*/\" } }", "public"),
        ("tsconfig.json", "{ \"references\": [{ \"/*|*/\" }] }", "path"),
        ("tsconfig.json", "{ \"watchOptions\": { \"watchFile\": \"/*|*/\" } }", "useFsEvents"),
    ] {
        let found = labels(file, text);
        assert!(found.iter().any(|label| label == expected), "{text}: {found:?}");
    }
}

#[test]
#[expect(clippy::literal_string_with_formatting_args, reason = "The texts are snippets.")]
fn accepted_items() {
    for (text, label, expected) in [
        ("{ \"ty/*|*/\" }", "type", "{ \"type\": \"${0:module}\" }"),
        ("{ \"ty/*|*/\": \"module\" }", "type", "{ \"type\": \"module\" }"),
        ("{ \"private\": tr/*|*/ }", "true", "{ \"private\": true }"),
        ("{ \"type\": \"m/*|*/\" }", "module", "{ \"type\": \"module\" }"),
        ("{ \"type\": /*|*/ }", "module", "{ \"type\": \"module\" }"),
        ("{ \"type\": \"m/*|*/\n}", "module", "{ \"type\": \"module\"\n}"),
    ] {
        assert_eq!(accepted("package.json", text, label), expected, "{text}");
    }
}

#[test]
fn hover_and_definition() {
    for (file, text, help, target) in [
        (
            "package.json",
            "{ \"dependencies\": { \"de/*|*/p\": \"1\" } }",
            "Installed: `1.2.3`",
            "/p/node_modules/dep/package.json",
        ),
        ("package.json", "{ \"mai/*|*/n\": \"a.js\" }", "`require`", "/p/package.json"),
        ("package.json", "{ \"main\": \"./li/*|*/b.js\" }", "", "/p/lib.js"),
        (
            "tsconfig.json",
            "{ \"compilerOptions\": { \"stri/*|*/ct\": true } }",
            "strict",
            "/p/tsconfig.json",
        ),
        // A value is explained as its key.
        (
            "tsconfig.json",
            "{ \"compilerOptions\": { \"strict\": tr/*|*/ue } }",
            "Default: `false` before TypeScript 6, then `true`",
            "",
        ),
        ("tsconfig.json", "{ \"extends\": \"./tsconfig.ba/*|*/se\" }", "", "/p/tsconfig.base.json"),
        (
            "tsconfig.json",
            "{ \"references\": [{ \"path\": \"./su/*|*/b\" }] }",
            "",
            "/p/sub/tsconfig.json",
        ),
    ] {
        let project = Project::new(&[
            (file, text),
            ("node_modules/dep/package.json", r#"{ "version": "1.2.3" }"#),
            ("lib.js", ""),
            ("tsconfig.base.json", "{}"),
            ("sub/tsconfig.json", "{}"),
        ]);
        let hover: lsproto::HoverOrNull = project.typed(Method::TEXT_DOCUMENT_HOVER, "");
        let shown = hover
            .hover
            .and_then(|hover| hover.contents.markup_content.map(|content| content.value));
        assert!(shown.unwrap_or_default().contains(help), "{text}");
        let response: lsproto::DefinitionResponse =
            project.typed(Method::TEXT_DOCUMENT_DEFINITION, "");
        let found = response.locations.into_iter().flatten().next();
        let found = found.map_or_else(String::new, |location| location.uri.file_name());
        assert_eq!(found, target, "{text}");
        project.close();
    }
}
