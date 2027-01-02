//! What the templates of components have besides the names of their scripts.

use tsrs_lsproto::{self as lsproto, Method};

use crate::harness::Project;
use crate::vue_test::CONFIG;

const VUE: (&str, &str) = ("node_modules/vue/index.d.ts", include_str!("vue.d.ts"));

fn references(files: &[(&str, &str)]) -> Vec<String> {
    let project = Project::new(files);
    let response: lsproto::ReferencesResponse = project
        .typed(Method::TEXT_DOCUMENT_REFERENCES, r#","context":{"includeDeclaration":true}"#);
    let mut found = project.show(response.locations);
    project.close();
    found.sort();
    found
}

fn renamed(files: &[(&str, &str)], new_name: &str) -> Vec<(String, String)> {
    let project = Project::new(files);
    let response: lsproto::RenameResponse =
        project.typed(Method::TEXT_DOCUMENT_RENAME, &format!(r#","newName":"{new_name}""#));
    let changed = project.apply(response.workspace_edit.unwrap());
    project.close();
    changed
}

fn labels(files: &[(&str, &str)]) -> Vec<String> {
    let project = Project::new(files);
    let response: lsproto::CompletionResponse = project.typed(Method::TEXT_DOCUMENT_COMPLETION, "");
    project.close();
    let items = response.list.map(|list| list.items).or(response.items).unwrap_or_default();
    items.into_iter().map(|item| item.label).collect()
}

#[test]
fn classes_of_components() {
    for (file, source) in [
        (
            "A.vue",
            "<template><p :class=\"{ own: a }\" /></template>\n<style scoped>.o/*|*/wn {}</style>\n",
        ),
        (
            "A.vue",
            "<template><p :class=\"['own']\" /></template>\n<style scoped>.o/*|*/wn {}</style>\n",
        ),
        (
            "A.vue",
            "<template><p :class=\"{ o/*|*/wn: a }\" /></template>\n<style scoped>.own {}</style>\n",
        ),
        ("A.svelte", "<p class={['own']}></p>\n<style>.o/*|*/wn {}</style>\n"),
        ("A.svelte", "<p class:own={true}></p>\n<style>.o/*|*/wn {}</style>\n"),
        ("A.astro", "<p class:list={[{ own: 1 }]}></p>\n<style>.o/*|*/wn {}</style>\n"),
        ("a.html", "<p [class.own]=\"a\"></p>\n<style>.o/*|*/wn {}</style>\n"),
    ] {
        let expected = [format!("{file}:1:own"), format!("{file}:2:own")];
        assert_eq!(references(&[(file, source)]), expected, "{source}");
    }
    let page = |first: &str, second: &str| {
        format!(
            "<template><p :class=\"{{ {first}: a }}\" /></template>\n<style scoped>.{second} {{}}</style>\n"
        )
    };
    let changed = renamed(&[("A.vue", &page("own", "o/*|*/wn"))], "a-b");
    assert_eq!(changed, [("A.vue".to_string(), page("'a-b'", "a-b"))]);
}

#[test]
#[expect(clippy::literal_string_with_formatting_args, reason = "The texts are expressions.")]
fn unfinished_class_expressions() {
    for value in ["{:else}", "{;}", "{if (a) {}}", "{const a = 1}", "{}", "{"] {
        let source = format!("<p class={value}></p>\n<style>.o/*|*/wn {{}}</style>\n");
        for file in ["A.astro", "A.svelte"] {
            let found = references(&[(file, &source)]);
            assert!(found.len() <= 1, "{file} {value}: {found:?}");
        }
    }
    // The file ends there. Only a brace that closes the expression is not a part of it.
    for (value, expected) in
        [("{'own'", 2), ("{'own'}", 2), ("{", 1), ("{a", 1), ("{é", 1), ("{}", 1)]
    {
        let source = format!("<style>.o/*|*/wn {{}}</style>\n<p class={value}");
        for file in ["A.astro", "A.svelte"] {
            let found = references(&[(file, &source)]);
            assert_eq!(found.len(), expected, "{file} {value}: {found:?}");
        }
    }
}

#[test]
fn tags_are_renamed_together() {
    for (file, start, end) in [
        ("a.html", "", ""),
        ("A.vue", "<template>", "</template>"),
        ("A.svelte", "", ""),
        ("A.astro", "", ""),
    ] {
        let page = |tag: &str| format!("{start}<{tag}><p>a</p></{tag}>{end}\n");
        let source = page("div").replacen("div", "di/*|*/v", 1);
        assert_eq!(renamed(&[(file, &source)], "main"), [(file.to_string(), page("main"))]);
    }
}

#[test]
fn slots() {
    let child = "<template><slot name=\"extra\" /><slot name=\"two-words\" /></template>\n";
    let parent = |slot: &str| {
        format!(
            "<script setup lang=\"ts\">\nimport Child from './Child.vue'\n</script>\n<template><Child><template #{slot}>a</template></Child></template>\n"
        )
    };
    for (slot, expected) in [("ex/*|*/tra", "extra"), ("two-w/*|*/ords", "two-words")] {
        let own = parent(slot);
        let files = [VUE, ("tsconfig.json", CONFIG), ("Child.vue", child), ("A.vue", &own)];
        let expected = [format!("A.vue:4:{expected}"), format!("Child.vue:1:{expected}")];
        assert_eq!(references(&files), expected);
    }
    let own = parent("ex/*|*/tra");
    let changed =
        renamed(&[VUE, ("tsconfig.json", CONFIG), ("Child.vue", child), ("A.vue", &own)], "other");
    assert_eq!(
        changed,
        [
            ("A.vue".to_string(), parent("other")),
            ("Child.vue".to_string(), child.replace("extra", "other")),
        ]
    );
}

#[test]
fn outline() {
    for (file, source, expected) in [
        (
            "A.vue",
            "<script setup lang=\"ts\">\nconst a = 1\n</script>\n<template><p class=\"b\" /></template>\n<style>.c {}</style>/*|*/\n",
            "a template p.b .c",
        ),
        (
            "A.svelte",
            "<script lang=\"ts\">\nlet a = 1\n</script>\n<p></p>/*|*/\n<style>.c {}</style>\n",
            "a p .c",
        ),
        ("A.astro", "---\nconst a = 1\n---\n<p></p>/*|*/\n<style>.c {}</style>\n", "a p .c"),
    ] {
        let project = Project::new(&[("tsconfig.json", CONFIG), (file, source)]);
        let response: lsproto::DocumentSymbolResponse =
            project.typed(Method::TEXT_DOCUMENT_DOCUMENT_SYMBOL, "");
        project.close();
        let symbols = response.symbol_informations.unwrap();
        let names: Vec<String> = symbols.into_iter().map(|symbol| symbol.name).collect();
        assert_eq!(names.join(" "), expected, "{file}");
    }
}

#[test]
fn completion() {
    let child = "<script lang=\"ts\">\nlet { size }: { size: 'small' | 'large' } = $props()\n</script>\n{size}\n";
    let card = "---\ninterface Props { title: string }\nconst { title } = Astro.props\n---\n<p>{title}</p>\n";
    let svelte = ("svelte.d.ts", include_str!("svelte.d.ts"));
    for (file, source, expected) in [
        (
            "A.svelte",
            "<script lang=\"ts\">\nimport Child from './Child.svelte'\n</script>\n<Child size=\"/*|*/\" />\n",
            "small",
        ),
        ("A.svelte", "<p on:click|/*|*/></p>\n", "preventDefault"),
        ("A.svelte", "<svelte:window /*|*/ />\n", "bind:scrollY"),
        ("A.svelte", "<p></p>\n<style>:/*|*/ {}</style>\n", "global()"),
        ("A.astro", "---\nimport Card from './Card.astro'\n---\n<Card /*|*/ />\n", "title"),
        ("A.astro", "<script>\nconst own = { size: 1 }\nown./*|*/\n</script>\n", "size"),
        ("A.astro", "<script /*|*/></script>\n", "src"),
        (
            "A.vue",
            "<script setup lang=\"ts\">\nconst a = 1\n</script>\n<template>{{ /*|*/ }}</template>\n",
            "Math",
        ),
        ("a.html", "<p>&/*|*/</p>\n", "&Aacute;"),
        ("a.html", "<p role=\"/*|*/\"></p>\n", "article"),
        ("a.scss", "@use './b' as b;\na { width: b./*|*/ }\n", "$own"),
        ("a.scss", "%own {}\na { @extend /*|*/ }\n", "%own"),
        ("a.scss", "$own: 1;\n@if /*|*/ {}\n", "$own"),
        ("a.css", "@layer own;\n@layer /*|*/ {}\n", "own"),
        ("a.css", "a:/*|*/ {}\n", "::before"),
    ] {
        let found = labels(&[
            VUE,
            svelte,
            ("tsconfig.json", CONFIG),
            ("Child.svelte", child),
            ("Card.astro", card),
            ("b.scss", "$own: 1;\n"),
            (file, source),
        ]);
        assert!(
            found.iter().any(|label| label == expected),
            "{source}: {:?}",
            &found[..found.len().min(30)]
        );
    }
}

#[test]
fn parameters_of_less_mixins() {
    let found = references(&[("a.less", ".m(@a; @b: 2) when (@a > 1) {\n  width: @/*|*/a;\n}\n")]);
    assert_eq!(found, ["a.less:1:@a", "a.less:1:@a", "a.less:2:@a"]);
}

#[test]
fn blocks_of_svelte() {
    let source = "{#each [1] as a}\n{a}\n{:el/*|*/se}\nb\n{/each}\n";
    let project = Project::new(&[("A.svelte", source)]);
    let response: lsproto::DocumentHighlightResponse =
        project.typed(Method::TEXT_DOCUMENT_DOCUMENT_HIGHLIGHT, "");
    let names: Vec<String> = response
        .document_highlights
        .unwrap()
        .into_iter()
        .map(|highlight| project.marked(highlight.range).to_string())
        .collect();
    assert_eq!(names, ["each", "else", "each"]);
    let hover: lsproto::HoverOrNull = project.typed(Method::TEXT_DOCUMENT_HOVER, "");
    assert_eq!(project.marked(hover.hover.unwrap().range.unwrap()), "else");
    project.close();
}

/// Found by `tools/fuzz.mjs`: each of these requests failed.
#[test]
fn unfinished_text() {
    for (file, source) in [
        ("a.less", "\n1;/* &:ext end(.b); @m;ediatop:0 }\u{2028} /*|*/ \n"),
        ("A.svelte", "{#each use<style> us/*|*/er, i (user.id)}\n"),
        ("a.ts", "import { greet, users, @{type User } from /*|*/\".(op<T exten User> @{items"),
        ("package.json", "{\n => endencies   \"@angular/core\":a.bf a}\"svelte\": \"/*|*/*\",,\n"),
        ("a.html", "<p class=\"a\u{2028}b/*|*/\"></p>\n"),
    ] {
        for method in [
            Method::TEXT_DOCUMENT_HOVER,
            Method::TEXT_DOCUMENT_COMPLETION,
            Method::TEXT_DOCUMENT_REFERENCES,
        ] {
            let tailwind = ("package.json", r#"{ "devDependencies": { "tailwindcss": "4" } }"#);
            let mut files = vec![(file, source)];
            if file != tailwind.0 {
                files.push(tailwind);
            }
            let project = Project::new(&files);
            let answer = project
                .request(method, r#","context":{"includeDeclaration":true,"triggerKind":1}"#);
            assert!(answer.is_ok(), "{method:?} {source}");
            project.close();
        }
    }
}
