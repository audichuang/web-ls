//! Components of React and scripts in JavaScript. TypeScript answers for them; these are the parts that `web-ls` adds.

use tsrs_lsproto::{self as lsproto, Method};

use crate::harness::Project;

const CONFIG: (&str, &str) = (
    "tsconfig.json",
    r#"{"compilerOptions":{"strict":true,"allowJs":true,"checkJs":true,"module":"esnext","moduleResolution":"bundler","target":"es2022","jsx":"preserve"}}"#,
);

fn imports(project: &Project, name: &str) -> Vec<String> {
    let response: lsproto::CompletionResponse = project.typed(Method::TEXT_DOCUMENT_COMPLETION, "");
    let items = response.list.map(|list| list.items).or(response.items).unwrap_or_default();
    let named = items.into_iter().filter(|item| item.label == name);
    named.filter_map(|item| item.label_details?.description).collect()
}

#[test]
fn components_exported_twice() {
    // By name and as the default, which is common. It is offered once.
    let card = "export const Card = () => null;\nexport default Card;\n";
    let row = "export function Row() { return null }\nexport default Row;\n";
    for file in ["page.jsx", "page.tsx", "page.js", "page.ts"] {
        for (name, module) in [("Card", "./card"), ("Row", "./row")] {
            let source = format!("export {{}};\n{name}/*|*/\n");
            let project =
                Project::new(&[CONFIG, ("card.tsx", card), ("row.tsx", row), (file, &source)]);
            assert_eq!(imports(&project, name), [module], "{file} {name}");
            project.close();
        }
    }
}

#[test]
fn exports_with_another_name_in_their_file() {
    let project = Project::new(&[
        CONFIG,
        ("package.json", r#"{"dependencies":{"kit":"1"}}"#),
        (
            "node_modules/kit/package.json",
            r#"{"name":"kit","version":"1.0.0","types":"index.d.ts"}"#,
        ),
        (
            "node_modules/kit/index.d.ts",
            "import { Mode as Mode$1 } from './chunk';\ntype Mode = number;\nexport { Mode$1 as Mode };\nexport declare const own: Mode;\n",
        ),
        ("node_modules/kit/chunk.d.ts", "export declare enum Mode { Fast, Slow }\n"),
        ("page.ts", "export {};\nMode/*|*/\n"),
    ]);
    assert_eq!(imports(&project, "Mode"), ["kit"]);
    project.close();
}

#[test]
fn parameters_in_comments() {
    for (file, source) in [
        ("a.js", "/** @param {string} /*<*/name/*>*/ */\nexport const Row = (name) => name;\n"),
        (
            "a.ts",
            "/** @param /*<*/name/*>*/ Text. */\nconst row = function (name: string) { return name };\n",
        ),
        (
            "a.ts",
            "const o = {\n  /** @param /*<*/name/*>*/ Text. */\n  row: function (name: string) { return name },\n};\n",
        ),
        (
            "a.ts",
            "class A {\n  /** @param /*<*/name/*>*/ Text. */\n  row = (name: string) => name;\n}\n",
        ),
        ("a.js", "const o = {};\n/** @param {string} /*<*/name/*>*/ */\no.row = (name) => name;\n"),
        ("a.ts", "/** @param /*<*/name/*>*/ Text. */\nexport default (name: string) => name;\n"),
        (
            "a.ts",
            "/** @param /*<*/name/*>*/ Text. */\nexport function row(name: string) { return name }\n",
        ),
    ] {
        let plain = source.replace("/*<*/", "").replace("/*>*/", "");
        // From the comment and from the parameter.
        let in_code = plain.rfind("(name").unwrap() + 1;
        let marked = format!("{}/*|*/{}", &plain[..in_code], &plain[in_code..]);
        for source in [source, &marked] {
            let project = Project::new(&[CONFIG, (file, source)]);
            let rename: lsproto::RenameResponse =
                project.typed(Method::TEXT_DOCUMENT_RENAME, r#","newName":"text""#);
            let changed = project.apply(rename.workspace_edit.unwrap());
            assert_eq!(changed, [(file.to_string(), plain.replace("name", "text"))]);
            project.close();
        }
    }
}
