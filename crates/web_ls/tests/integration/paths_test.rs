//! Paths of files in stylesheets, markup and components.

use tsrs_lsproto::{self as lsproto, Method};

use crate::harness::Project;

#[test]
fn definitions_of_paths() {
    let files = |opened: &'static str, text: &'static str| {
        let mut files = vec![("logo.svg", "<svg/>"), ("base.css", "a {}"), ("sub/_part.scss", "")];
        files.push((opened, text));
        files
    };
    for (file, text, expected) in [
        ("a.css", "a { background: url('./lo/*|*/go.svg') }", "logo.svg"),
        ("a.css", "@import './ba/*|*/se.css';", "base.css"),
        ("a.scss", "@use 'sub/pa/*|*/rt';", "sub/_part.scss"),
        ("a.html", "<link rel=\"stylesheet\" href=\"ba/*|*/se.css\">", "base.css"),
        ("a.html", "<img src=\"/lo/*|*/go.svg\">", "logo.svg"),
        ("a.vue", "<template><img src=\"./lo/*|*/go.svg\"></template>", "logo.svg"),
    ] {
        let mut all = files(file, text);
        all.push(("package.json", "{}"));
        let project = Project::new(&all);
        let response: lsproto::DefinitionResponse =
            project.typed(Method::TEXT_DOCUMENT_DEFINITION, "");
        let found: Vec<String> = response
            .locations
            .into_iter()
            .flatten()
            .map(|location| location.uri.file_name())
            .collect();
        assert_eq!(found, [format!("/p/{expected}")], "{file}: {text}");
        project.close();
    }
}

/// The changed files after the rename.
fn renamed(files: &[(&str, &str)], old: &str, new: &str) -> Vec<(String, String)> {
    let project = Project::new(files);
    let extra = format!(r#","files":[{{"oldUri":"file:///p/{old}","newUri":"file:///p/{new}"}}]"#);
    let response: lsproto::WillRenameFilesResponse =
        project.typed(Method::WORKSPACE_WILL_RENAME_FILES, &extra);
    let changed = response.workspace_edit.map_or_else(Vec::new, |edit| project.apply(edit));
    project.close();
    changed
}

fn show(changed: &[(String, String)]) -> Vec<String> {
    changed.iter().map(|(file, text)| format!("{file}: {}", text.trim())).collect()
}

#[test]
fn renamed_files_keep_their_paths() {
    let files = [
        ("package.json", "{}"),
        ("img/logo.svg", ""),
        ("css/base.css", ""),
        ("css/_part.scss", ""),
        ("a.css", "@import \"./css/base.css\"; a { background: url(img/logo.svg?x) }"),
        ("a.scss", "@use 'css/part'; @use \"./css/part\" as p;"),
        ("a.html", "<link href=\"css/base.css\"><img src=\"/img/logo.svg\">"),
        ("sub/a.vue", "<template><img src=\"../img/logo.svg\"></template>"),
        ("b.ts", "/*|*/import \"./css/base.css\";"),
    ];
    assert_eq!(
        show(&renamed(&files, "img/logo.svg", "img/icons/mark.svg")),
        [
            "a.css: @import \"./css/base.css\"; a { background: url(img/icons/mark.svg?x) }",
            "a.html: <link href=\"css/base.css\"><img src=\"/img/icons/mark.svg\">",
            "sub/a.vue: <template><img src=\"../img/icons/mark.svg\"></template>",
        ]
    );
    assert_eq!(
        show(&renamed(&files, "css/base.css", "css/reset.css")),
        [
            "a.css: @import \"./css/reset.css\"; a { background: url(img/logo.svg?x) }",
            "a.html: <link href=\"css/reset.css\"><img src=\"/img/logo.svg\">",
            "b.ts: import \"./css/reset.css\";",
        ]
    );
    // Without the underscore and the extension, as before.
    assert_eq!(
        show(&renamed(&files, "css/_part.scss", "css/_piece.scss")),
        ["a.scss: @use 'css/piece'; @use \"./css/piece\" as p;"]
    );
    // The file with the paths moves.
    assert_eq!(
        show(&renamed(&files, "a.css", "sub/a.css")),
        ["a.css: @import \"../css/base.css\"; a { background: url(../img/logo.svg?x) }"]
    );
    // A directory; a file that moves with what it names needs no change.
    assert_eq!(
        show(&renamed(&files, "img", "assets")),
        [
            "a.css: @import \"./css/base.css\"; a { background: url(assets/logo.svg?x) }",
            "a.html: <link href=\"css/base.css\"><img src=\"/assets/logo.svg\">",
            "sub/a.vue: <template><img src=\"../assets/logo.svg\"></template>",
        ]
    );
}

#[test]
fn stylesheet_names_in_the_workspace() {
    let project = Project::new(&[
        ("a.ts", "/*|*/export class CardList {}"),
        (
            "a.scss",
            ".card { &-title {} }\n#card {}\n@mixin card-shadow {}\n:root { --card-gap: 0 }",
        ),
        ("b.vue", "<style>.vue-card {}</style>"),
    ]);
    let names = |query: &str| -> Vec<String> {
        let response: lsproto::WorkspaceSymbolResponse =
            project.typed(lsproto::WORKSPACE_SYMBOL_INFO.method, &format!(r#","query":"{query}""#));
        response.symbol_informations.unwrap().into_iter().map(|symbol| symbol.name).collect()
    };
    assert_eq!(
        names("card"),
        ["CardList", ".card", "#card", ".vue-card", "--card-gap", ".card-title", "card-shadow"]
    );
    assert_eq!(names(".card-"), [".card-title"]);
    project.close();
}

#[test]
fn definitions_of_selectors_in_scripts() {
    for (file, text, expected) in [
        ("a.ts", "document.querySelector('div .ca/*|*/rd');", vec!["b.css:1:card"]),
        ("a.ts", "el.classList.add('a', \"ca/*|*/rd\");", vec!["b.css:1:card"]),
        ("a.ts", "document.getElementById('ma/*|*/in');", vec!["b.html:1:main"]),
        ("a.html", "<script>document.querySelector('.ca/*|*/rd')</script>", vec!["b.css:1:card"]),
        ("a.ts", "f('.ca/*|*/rd');", vec![]),
    ] {
        let project =
            Project::new(&[(file, text), ("b.css", ".card {}"), ("b.html", "<p id=\"main\"></p>")]);
        let response: lsproto::DefinitionResponse =
            project.typed(Method::TEXT_DOCUMENT_DEFINITION, "");
        assert_eq!(project.show(response.locations), expected, "{text}");
        project.close();
    }
}

#[test]
fn paths_outside_of_the_project() {
    let up = "../".repeat(9);
    for (file, text) in [
        ("a.css", "a { background: url(//cdn.example.com/*|*/) }".to_string()),
        ("a.css", "a { background: url(//p/lo/*|*/go.svg) }".to_string()),
        ("a.css", format!("a {{ background: url({up}lo/*|*/go.svg) }}")),
        ("a.less", "a { background: url(\\/*|*/) }".to_string()),
        ("a.html", "<a href=\"//example.com/*|*/\"></a>".to_string()),
        ("tsconfig.json", format!("{{ \"extends\": \"{up}ba/*|*/se.json\" }}")),
        ("tsconfig.json", format!("{{ \"references\": [{{ \"path\": \"{up}/*|*/\" }}] }}")),
        ("tsconfig.json", "{ \"extends\": \"//ba/*|*/se\" }".to_string()),
    ] {
        let project = Project::new(&[("package.json", "{}"), ("logo.svg", ""), (file, &text)]);
        let response: lsproto::DefinitionResponse =
            project.typed(Method::TEXT_DOCUMENT_DEFINITION, "");
        assert_eq!(project.show(response.locations), [""; 0], "{file}: {text}");
        project.close();
    }
}
