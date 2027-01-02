//! The scripts in HTML files.

use tsrs_lsproto::{self as lsproto, Method, Value};

use crate::harness::Project;

fn page(script: &str) -> String {
    format!(
        "<p>日本 &amp; {{</p>\n<script>const first = 1</script>\n<script type=\"module\">\n{script}\n</script>\n"
    )
}

#[test]
fn hover_completion_and_definition() {
    let library = ("lib.js", "export function helper() {}\n");
    let project = Project::new(&[
        library,
        ("a.html", &page("import { helper } from './lib.js';\nhel/*|*/per(first);")),
    ]);
    let hover: lsproto::HoverOrNull = project.typed(Method::TEXT_DOCUMENT_HOVER, "");
    let hover = hover.hover.unwrap();
    assert!(hover.contents.markup_content.unwrap().value.contains("helper(): void"));
    assert_eq!(project.marked(hover.range.unwrap()), "helper");
    let response: lsproto::DefinitionResponse = project.typed(Method::TEXT_DOCUMENT_DEFINITION, "");
    assert_eq!(project.show(response.locations), ["lib.js:1:helper"]);
    let response: lsproto::ReferencesResponse = project
        .typed(Method::TEXT_DOCUMENT_REFERENCES, r#","context":{"includeDeclaration":true}"#);
    assert_eq!(
        project.show(response.locations),
        ["a.html:4:helper", "a.html:5:helper", "lib.js:1:helper"]
    );
    project.close();

    let project = Project::new(&[("a.html", &page("first.toF/*|*/;"))]);
    let response: lsproto::DefinitionResponse = project.typed(Method::TEXT_DOCUMENT_DEFINITION, "");
    assert_eq!(response.locations.unwrap_or_default().len(), 0);
    project.close();

    let project = Project::new(&[("a.html", &page("const own = { size: 1 };\nown./*|*/"))]);
    let response: lsproto::CompletionResponse = project.typed(Method::TEXT_DOCUMENT_COMPLETION, "");
    let items = response.list.map(|list| list.items).or(response.items).unwrap();
    assert!(items.iter().any(|item| item.label == "size"));
    project.close();
}

/// The scanner reads a template string without an end up to the end of the file, and so out of the node that is around it.
#[test]
fn unfinished_template_strings() {
    // As in TypeScript, nothing is completed in the string, and names are after it.
    for (source, has_names) in
        [("&@(/`/*|*/ ", false), ("&@(/` /*|*/", true), ("f(@(/`a/*|*/ ;\nconst b = 1;\n", false)]
    {
        let project = Project::new(&[("a.ts", source)]);
        let response: lsproto::CompletionResponse =
            project.typed(Method::TEXT_DOCUMENT_COMPLETION, "");
        let items = response.list.map(|list| list.items).or(response.items).unwrap_or_default();
        assert_eq!(!items.is_empty(), has_names, "{source}");
        for method in [Method::TEXT_DOCUMENT_SIGNATURE_HELP, Method::TEXT_DOCUMENT_HOVER] {
            let answer = project.request(method, "");
            assert!(matches!(answer, Ok(Value::Null)), "{source}: {answer:?}");
        }
        project.close();
    }
    let source = "&@(/`/*|*/ ";
    let project = Project::new(&[("a.ts", source)]);
    let options = r#","options":{"tabSize":2,"insertSpaces":true}"#;
    let answer = project.request(Method::TEXT_DOCUMENT_FORMATTING, options);
    assert!(answer.is_ok(), "{source}: {answer:?}");
    project.close();
}

#[test]
fn edits_follow_the_page() {
    let mut project = Project::new(&[("a.html", &page("let a = 1;\n/*<*/a/*>*/;"))]);
    let rename: lsproto::RenameResponse =
        project.typed(Method::TEXT_DOCUMENT_RENAME, r#","newName":"b""#);
    let changed = project.apply(rename.workspace_edit.unwrap());
    assert_eq!(changed, [("a.html".to_string(), page("let b = 1;\nb;"))]);
    project.type_text("a.");
    let messages: lsproto::RelatedFullDocumentDiagnosticReport =
        project.typed(Method::TEXT_DOCUMENT_DIAGNOSTIC, "");
    let shown: Vec<&str> =
        messages.items.iter().map(|item| item.message.string.as_deref().unwrap()).collect();
    assert_eq!(shown, ["Identifier expected."]);
    project.close();
}

#[test]
fn problems_of_the_page_and_its_scripts() {
    for (source, expected) in [
        (
            "<div><b></div><script>let a = ;</script>",
            vec!["Expression expected.", "'<b>' is not closed."],
        ),
        (
            "<script type=\"module\">const a = 1;</script><script type=\"module\">const a = 1;</script>",
            vec![],
        ),
        ("<script>const a = 1</script><script>(() => {})()</script>", vec![]),
        ("<script>\n<!--\nf();\n//-->\n</script><script><!--\nf()\n--></script>", vec![]),
        ("<script type=\"application/json\">{ \"a\": 1 }</script>", vec![]),
        ("<script type=\"importmap\">{ \"a\": 1 }</script><script>f()</script>", vec![]),
    ] {
        let project = Project::new(&[("a.html", &format!("/*|*/{source}"))]);
        let report: lsproto::RelatedFullDocumentDiagnosticReport =
            project.typed(Method::TEXT_DOCUMENT_DIAGNOSTIC, "");
        let shown: Vec<String> =
            report.items.into_iter().map(|item| item.message.string.unwrap()).collect();
        assert_eq!(shown, expected, "{source}");
        project.close();
    }
}
