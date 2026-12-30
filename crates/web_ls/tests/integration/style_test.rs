use tsrs_lsproto::{self as lsproto, Method};

use crate::harness::Project;

fn definition(files: &[(&str, &str)]) -> Vec<String> {
    let project = Project::new(files);
    let response: lsproto::DefinitionResponse = project.typed(Method::TEXT_DOCUMENT_DEFINITION, "");
    let shown = project.show(response.locations);
    project.close();
    shown
}

fn references(files: &[(&str, &str)]) -> Vec<String> {
    let project = Project::new(files);
    let response: lsproto::ReferencesResponse = project
        .typed(Method::TEXT_DOCUMENT_REFERENCES, r#","context":{"includeDeclaration":true}"#);
    let shown = project.show(response.locations);
    project.close();
    shown
}

fn rename(files: &[(&str, &str)], new_name: &str) -> Result<Vec<(String, String)>, String> {
    let project = Project::new(files);
    let result =
        project.request(Method::TEXT_DOCUMENT_RENAME, &format!(r#","newName":"{new_name}""#));
    let result = result.map(|value| {
        let response = <lsproto::RenameResponse as lsproto::Json>::from_json(&value).unwrap();
        project.apply(response.workspace_edit.unwrap())
    });
    project.close();
    result
}

fn completion(files: &[(&str, &str)]) -> Vec<String> {
    let project = Project::new(files);
    let response: lsproto::CompletionResponse = project.typed(Method::TEXT_DOCUMENT_COMPLETION, "");
    project.close();
    response.list.unwrap().items.into_iter().map(|item| item.label).collect()
}

fn owned(files: &[(&str, &str)]) -> Vec<(String, String)> {
    files.iter().map(|(path, text)| ((*path).to_string(), (*text).to_string())).collect()
}

#[test]
fn class_names_connect_scripts_and_styles() {
    let css = ("a.css", ".card { color: red }\n.card:hover .title {}\n");
    assert_eq!(
        definition(&[css, ("a.tsx", "const a = <p className=\"x ca/*|*/rd\" />;\n")]),
        ["a.css:1:card", "a.css:2:card"]
    );
    assert_eq!(
        references(&[
            ("a.css", ".ca/*|*/rd {}\n"),
            (
                "a.tsx",
                "const a = <p className={clsx(on ? 'card' : 'b', { card: on }, on === 'card')} />;\n"
            ),
            ("b.html", "<p class='card big'></p><!-- <p class='card'> -->\n"),
        ]),
        ["a.css:1:card", "a.tsx:1:card", "a.tsx:1:card", "b.html:1:card"]
    );
}

#[test]
fn css_modules_are_separate() {
    let files = [
        ("a.module.css", ".ti/*|*/tle {}\n"),
        ("b.module.css", ".title {}\n"),
        ("c.css", ".title {}\n"),
        (
            "a.tsx",
            "import s from './a.module.css';\nimport t from './b.module.css';\nconst a = <p className={s.title} id={t.title} />;\n",
        ),
    ];
    assert_eq!(references(&files), ["a.module.css:1:title", "a.tsx:3:title"]);
    let renamed = rename(&files, "main-title").unwrap();
    assert_eq!(
        renamed,
        owned(&[
            ("a.module.css", ".main-title {}\n"),
            (
                "a.tsx",
                "import s from './a.module.css';\nimport t from './b.module.css';\nconst a = <p className={s[\"main-title\"]} id={t.title} />;\n"
            ),
        ])
    );
}

#[test]
fn css_module_completion() {
    assert_eq!(
        completion(&[
            ("a.module.css", ".title {}\n.big-card {}\n"),
            ("a.tsx", "import s from './a.module.css';\nconst a = s./*|*/;\n"),
        ]),
        ["big-card", "title"]
    );
}

#[test]
fn scss_names_follow_imports() {
    let theme = ("_theme.scss", "$gap: 4px;\n@mixin box($size) { width: $size }\n");
    let unrelated = ("other.scss", "$gap: 1px;\n");
    let main =
        "@use './theme';\n.a { margin: theme.$g/*|*/ap; padding: calc(#{theme.$gap} * 2); }\n";
    assert_eq!(definition(&[theme, unrelated, ("a.scss", main)]), ["_theme.scss:1:$gap"]);
    assert_eq!(
        rename(&[theme, unrelated, ("a.scss", main)], "space").unwrap(),
        owned(&[
            ("_theme.scss", "$space: 4px;\n@mixin box($size) { width: $size }\n"),
            (
                "a.scss",
                "@use './theme';\n.a { margin: theme.$space; padding: calc(#{theme.$space} * 2); }\n"
            ),
        ])
    );
    assert_eq!(
        definition(&[theme, ("a.scss", "@use './theme';\n.a { @include theme.b/*|*/ox(1px) }\n")]),
        ["_theme.scss:2:box"]
    );
}

#[test]
fn nested_suffixes_define_classes() {
    let scss = ("a.scss", ".btn {\n  &-primary {}\n  &:hover { &__icon {} }\n}\n");
    assert_eq!(
        definition(&[scss, ("a.html", "<a class=\"btn-pri/*|*/mary\"></a>\n")]),
        ["a.scss:2:&-primary"]
    );
    let error =
        rename(&[scss, ("a.html", "<a class=\"btn-pri/*|*/mary\"></a>\n")], "x").unwrap_err();
    assert!(error.contains("put together"), "{error}");
}

#[test]
fn custom_properties() {
    let files = [
        ("a.css", ":root { --ma/*|*/in: red; }\n"),
        ("b.css", ".x { color: var(--main, blue) }\n"),
        (
            "c.vue",
            "<template><p class=\"x\" /></template>\n<style scoped>\n.y { color: var(--main) }\n</style>\n",
        ),
    ];
    assert_eq!(references(&files), ["a.css:1:--main", "b.css:1:--main", "c.vue:3:--main"]);
}

#[test]
fn style_completion() {
    let has = |source: &str, label: &str| {
        completion(&[("a.scss", source)]).iter().any(|item| item == label)
    };
    assert!(has(".a { disp/*|*/ }", "display"));
    assert!(has(".a { display: /*|*/ }", "flex"));
    assert!(has(":root { --x: 1 } .a { width: var(/*|*/) }", "--x"));
    assert!(has("$gap: 1px; .a { width: $/*|*/ }", "$gap"));
    assert!(has("@mixin box {} .a { @include /*|*/ }", "box"));
    assert!(has(".a:/*|*/", "hover"));
    assert!(has("@/*|*/", "@media"));
    assert!(!has(".a { display: /*|*/ }", "display"));
}

#[test]
fn important() {
    let trigger = r#","context":{"triggerKind":2,"triggerCharacter":"!"}"#;
    let complete = |file: &str, source: &str, extra: &str| {
        let project = Project::new(&[(file, source)]);
        let response: lsproto::CompletionResponse =
            project.typed(Method::TEXT_DOCUMENT_COMPLETION, extra);
        let text = source.replace("/*|*/", "");
        let results: Vec<String> = response
            .list
            .unwrap()
            .items
            .into_iter()
            .map(|item| {
                let edit = item.text_edit.unwrap().text_edit.unwrap();
                let line = text.lines().nth(edit.range.start.line as usize).unwrap();
                let (start, end) = (edit.range.start.character, edit.range.end.character);
                format!("{}{}{}", &line[..start as usize], edit.new_text, &line[end as usize..])
            })
            .collect();
        project.close();
        results
    };
    for (before, after) in
        [("", ""), ("<style>\n", "\n</style>\n"), ("<style lang=\"scss\">\n", "\n</style>\n")]
    {
        let files: &[&str] = if before.is_empty() {
            &["a.css", "a.scss", "a.less"]
        } else {
            &["a.vue", "a.svelte", "a.astro"]
        };
        for file in files {
            for typed in ["!/*|*/", "!i/*|*/", "!impo/*|*/", "!im/*|*/po", "! imp/*|*/"] {
                for extra in ["", trigger] {
                    let source = format!("{before}.a {{ color: red {typed}; }}{after}");
                    assert_eq!(
                        complete(file, &source, extra),
                        [".a { color: red !important; }"],
                        "{file}: {source}"
                    );
                }
            }
        }
    }
    // The next declaration has one of its own, and this one no semicolon yet.
    assert_eq!(
        complete("a.css", ".a {\n  color: red !/*|*/\n  width: 1px !important;\n}\n", ""),
        ["  color: red !important"]
    );
    assert_eq!(
        complete("a.scss", ".a { width: calc(#{$b} * 2) !/*|*/ }", ""),
        [".a { width: calc(#{$b} * 2) !important }"]
    );
    for (file, source) in [
        ("a.css", ".a { color: red !important/*|*/; }"),
        ("a.css", ".a { color: red !/*|*/important; }"),
        ("a.css", ".a { color: red !/*|*/ !important; }"),
        ("a.css", ".a { color: red !important !/*|*/; }"),
        ("a.css", ".a { color: !/*|*/; }"),
        ("a.css", ".a { color: var(--b !/*|*/); }"),
        ("a.css", ".a { color: red /* !/*|*/ */; }"),
        ("a.scss", ".a { color: red; // b: c !/*|*/\n}"),
        ("a.css", ".a { content: 'b !/*|*/'; }"),
        ("a.css", ".a !/*|*/ { color: red; }"),
        ("a.scss", ".a { &:hover !/*|*/ { color: red; } }"),
        ("a.css", "@media (width: 1px) !/*|*/ { }"),
        ("a.ts", "const a = !/*|*/"),
        ("a.vue", "<template>{{ !/*|*/ }}</template>\n"),
    ] {
        assert_eq!(complete(file, source, trigger), Vec::<String>::new(), "{source}");
    }
}

#[test]
fn diagnostics_follow_edits() {
    let mut project = Project::new(&[("a.css", ".a { color: red /*<*/}/*>*/\n")]);
    let messages = |project: &Project| -> Vec<String> {
        let report: lsproto::RelatedFullDocumentDiagnosticReport =
            project.typed(Method::TEXT_DOCUMENT_DIAGNOSTIC, "");
        report.items.into_iter().map(|item| item.message.string.unwrap()).collect()
    };
    assert_eq!(messages(&project), Vec::<String>::new());
    project.type_text("");
    assert_eq!(messages(&project), ["'}' expected."]);
    project.type_text("; widt }");
    assert_eq!(messages(&project), ["':' expected."]);
    project.close();
}

#[test]
fn problems() {
    for (file, source, expected) in [
        (
            "a.css",
            "body {\n  color: red\n  background-color: blue !important;\n}",
            "red: ';' expected.",
        ),
        ("a.scss", ".a {\n  $b: 1px\n  $c: 2px;\n}", "1px: ';' expected."),
        ("a.scss", ".a {\n  color: red\n  &:hover { top: 0; }\n}", "red: ';' expected."),
        ("a.less", ".a {\n  color: @b\n  margin: 0;\n}", "@b: ';' expected."),
        ("a.vue", "<style>\n.a { color: red\n  margin: 0; }\n</style>", "red: ';' expected."),
        ("a.html", "<style>\n.a { color: red\n  margin: 0; }\n</style>", "red: ';' expected."),
        ("a.css", ".a { color red; margin: 0; }", "color: ':' expected."),
        ("a.css", ".a { color red\n margin: 0; }", "color: ':' expected."),
        ("a.css", ".a { color: ; }", "color:: Value expected."),
        ("a.css", ".a { width: calc(1px; }", "(: ')' expected."),
        ("a.css", ".a { colr: red; }", "colr: Unknown property 'colr'."),
        ("a.css", ".a { color: rde; }", "rde: Unknown color 'rde'."),
        ("a.css", ".a { display: blok; }", "blok: Unknown value 'blok'."),
        ("a.css", ".a { width: 10pxx; }", "pxx: Unknown unit 'pxx'."),
        ("a.css", ".a { color: #12345; }", "#12345: A color has 3, 4, 6 or 8 hexadecimal digits."),
        ("a.css", ".a { color: red !importnt; }", "importnt: 'important' expected."),
        ("a.css", ".a { width: 1px); }", "): Unexpected ')'."),
        ("a.css", ".a:hovr { top: 0; }", "hovr: Unknown pseudo-class 'hovr'."),
        ("a.css", ".a::befor { top: 0; }", "befor: Unknown pseudo-element 'befor'."),
        ("a.css", "@medai print { a { top: 0; } }", "@medai: Unknown at-rule '@medai'."),
        ("a.css", ".a, { top: 0; }", ",: Selector expected."),
        ("a.css", ". { top: 0; }", ".: Name expected."),
        ("a.css", ".a[b { top: 0; }", "[: ']' expected."),
        ("a.css", "@media { a { top: 0; } }", "@media: Condition expected."),
        ("a.css", "@import 'a.css'\n.b { top: 0; }", "'a.css': ';' expected."),
        ("a.css", "// b\n.a { top: 0; }", "//: CSS has no '//' comments. Use '/* */'."),
        ("a.css", ".a { }", ".a: The rule is empty."),
        ("a.scss", ".a { @include b\n  color: red; }", "b: ';' expected."),
        ("a.scss", "@each $a { b { top: 0; } }", "@each: 'in' expected."),
        ("a.html", "<div style=\"color: red margin: 0\"></div>", "red: ';' expected."),
        ("a.html", "<div><span></div>", "span: '<span>' is not closed."),
        ("a.html", "<div></b></div>", "b: '</b>' closes nothing."),
        // Nothing is missing in these.
        (
            "a.css",
            "@keyframes a { from {} 50% { top: 0; } } @tailwind base; ::v-deep .b { inset: 0 }",
            "",
        ),
        (
            "a.css",
            "@font-face { unicode-range: U+0025-00FF, u+4?? } .a { grid-area: 1 / 2; margin: -1.5e3px 0\\9 }",
            "",
        ),
        ("a.html", "<P>a<br><UL><li>b</ul><p style=\"--a: 1; color: red\">c</p><input></P>", ""),
        ("a.html", "<style>a { color: {{ b }} }</style><i style=\"color: {{ c }}\"></i>", ""),
        ("a.css", ".a { transition: color 1s,\n margin 1s; grid-gap: 0; COLOR: red }", ""),
        ("a.css", ".a { --b: ; --c: d\n e: f; -x-y: 0; *zoom: 1 }", ""),
        (
            "a.css",
            ".a { filter: alpha(opacity=1) progid:DXImageTransform.Microsoft.gradient(a='b'); }",
            "",
        ),
        (
            "a.css",
            "@font-face { src: url(a.woff) } :export { primaryColor: red; primary: red }",
            "",
        ),
        ("a.css", ".a { color: red;\n  b:hover,\n  i:focus { top: 0 } }", ""),
        ("a.scss", "$m: (a: 1,\n b: 2); .a { font: { family: b; }\n #{$c}: 1; b-#{$c}: 1; }", ""),
        ("a.scss", ".a { width: if($b == c, 1px,\n 2px); @include d($e: 1,\n $f: 2); }", ""),
        ("a.less", ".a { .b(@c: 1; @d: 2); @r: { color: red }; width: ~\"calc(1px)\"; }", ""),
    ] {
        let project = Project::new(&[(file, &format!("/*|*/{source}"))]);
        let report: lsproto::RelatedFullDocumentDiagnosticReport =
            project.typed(Method::TEXT_DOCUMENT_DIAGNOSTIC, "");
        let shown: Vec<String> = report
            .items
            .into_iter()
            .filter(|item| item.source.as_deref() != Some("ts"))
            .map(|item| format!("{}: {}", project.marked(item.range), item.message.string.unwrap()))
            .collect();
        assert_eq!(shown.join("\n"), expected, "{source}");
        project.close();
    }
}

#[test]
fn fixes_of_problems() {
    for (file, source, title, expected) in [
        ("a.css", ".a { color: r/*|*/ed\n  top: 0; }", "Add ';'", ".a { color: red;\n  top: 0; }"),
        ("a.css", ".a { co/*|*/lr: red; }", "Change to 'color'", ".a { color: red; }"),
        ("a.css", "@med/*|*/ai print {}", "Change to '@media'", "@media print {}"),
        ("a.css", ".a { width: 1p/*|*/xx; }", "Change to 'px'", ".a { width: 1px; }"),
        (
            "a.vue",
            "<style>\na:hov/*|*/r { top: 0; }</style>",
            "Change to 'hover'",
            "<style>\na:hover { top: 0; }</style>",
        ),
    ] {
        let project = Project::new(&[(file, source)]);
        let actions = project.code_actions("quickfix", "[]");
        let action = actions.into_iter().find(|action| action.title == title).expect(source);
        let changed = project.apply(action.edit.unwrap());
        assert_eq!(changed, [(file.to_string(), expected.to_string())]);
        project.close();
    }
}

#[test]
fn outline() {
    let project = Project::new(&[(
        "a.scss",
        "/*|*/.a {\n  color: red;\n  .b,\n  .c {}\n}\n@media print { .d {} }\n",
    )]);
    let response: lsproto::DocumentSymbolResponse =
        project.typed(Method::TEXT_DOCUMENT_DOCUMENT_SYMBOL, "");
    project.close();
    let symbols = response.document_symbols.unwrap();
    let names: Vec<_> = symbols
        .iter()
        .map(|symbol| {
            let children = symbol.children.iter().flatten().map(|child| child.name.as_str());
            (symbol.name.as_str(), children.collect::<Vec<_>>())
        })
        .collect();
    assert_eq!(names, [(".a", vec![".b, .c"]), ("@media print", vec![".d"])]);
}
