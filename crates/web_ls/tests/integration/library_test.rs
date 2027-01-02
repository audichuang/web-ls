//! Components of packages: which are offered, and what importing them changes.

use tsrs_lsproto::{self as lsproto, Method};

use crate::harness::Project;

const VUE: (&str, &str) = ("node_modules/vue/index.d.ts", include_str!("vue.d.ts"));
const CONFIG: (&str, &str) = (
    "tsconfig.json",
    r#"{"compilerOptions":{"strict":true,"module":"esnext","moduleResolution":"bundler","target":"es2022","jsx":"preserve"}}"#,
);
const MANIFEST: (&str, &str) =
    ("package.json", r#"{"dependencies":{"vue":"3","kit":"1","tools":"1","svelte":"5"}}"#);
const KIT: [(&str, &str); 5] = [
    (
        "node_modules/kit/package.json",
        r#"{"name":"kit","version":"1.0.0","exports":{".":{"types":"./index.d.ts"},"./*":{"types":"./*.d.ts"}},"peerDependencies":{"vue":"3","svelte":"5"}}"#,
    ),
    (
        "node_modules/kit/index.d.ts",
        "export declare const KitButton: { new (): { $props: { size?: number } } };\nexport declare const \
         KitInput: { new (): { $props: {} } };\nexport declare const KIT_EVENT: string;\nexport declare const \
         kitProps: {};\nexport interface KitOptions { a: 1 }\nexport declare enum KitSize { Small }\n",
    ),
    (
        "node_modules/kit/ambient.d.ts",
        "declare module 'virtual:kit' { export const KitVirtual: { new (): {} } }\n",
    ),
    // The same component under another path.
    ("node_modules/kit/button.d.ts", "export { KitButton } from './index';\n"),
    (
        "node_modules/kit/card.d.ts",
        "declare const KitCard: { new (): {} };\nexport default KitCard;\n",
    ),
];
/// Not for a framework.
const TOOLS: [(&str, &str); 2] = [
    (
        "node_modules/tools/package.json",
        r#"{"name":"tools","version":"1.0.0","types":"index.d.ts"}"#,
    ),
    ("node_modules/tools/index.d.ts", "export declare class KitchenTimer {}\n"),
];

fn complete(project: &Project) -> Vec<lsproto::CompletionItem> {
    let response: lsproto::CompletionResponse = project.typed(Method::TEXT_DOCUMENT_COMPLETION, "");
    response.list.map_or_default(|list| list.items)
}

fn open(source: (&str, &str), others: &[(&str, &str)]) -> Project {
    let mut files = vec![source, VUE, CONFIG];
    files.extend(others);
    if !others.iter().any(|(name, _)| *name == MANIFEST.0) {
        files.push(MANIFEST);
    }
    Project::new(&files)
}

/// The document after the import that the item makes.
fn imported(project: &Project, label: &str) -> Option<String> {
    let found = complete(project);
    let item = found.iter().find(|item| item.label == label).expect("no such component");
    let edits = item.additional_text_edits.clone()?;
    let edit = lsproto::WorkspaceEdit {
        changes: Some(std::iter::once((project.uri(), edits)).collect()),
        ..Default::default()
    };
    Some(project.apply(edit).pop()?.1)
}

#[test]
fn package_components() {
    let packages: Vec<(&str, &str)> = KIT.into_iter().chain(TOOLS).collect();
    for (name, source, label, expected) in [
        (
            "A.vue",
            "<script setup lang=\"ts\">\nimport { ref } from 'vue'\n</script>\n<template><Kit/*|*/</template>",
            "KitButton",
            "import { ref } from 'vue'\nimport { KitButton } from 'kit'\n</script>",
        ),
        (
            "A.vue",
            "<script setup lang=\"ts\">\nimport { KitInput } from 'kit'\n</script>\n<template><kit-b/*|*/</template>",
            "kit-button",
            "\nimport { KitInput, KitButton } from 'kit'\n</script>",
        ),
        (
            "A.vue",
            "<script setup lang=\"ts\">\nimport type { KitOptions } from 'kit'\n</script>\n<template><Kit/*|*/</template>",
            "KitButton",
            "from 'kit'\nimport { KitButton } from 'kit'\n",
        ),
        (
            "A.vue",
            "<script setup lang=\"ts\">\nimport {\n  KitInput,\n} from 'kit'\n</script>\n<template><Kit/*|*/</template>",
            "KitButton",
            "import {\n  KitInput,\n  KitButton,\n} from 'kit'\n",
        ),
        (
            "A.vue",
            "<template><Kit/*|*/</template>",
            "KitButton",
            "<script setup lang=\"ts\">\nimport { KitButton } from \"kit\";\n</script>\n",
        ),
        (
            "A.vue",
            "<script setup lang=\"ts\">\nimport { ref } from 'vue'\n</script>\n<template><KitC/*|*/</template>",
            "KitCard",
            "import KitCard from 'kit/card'\n</script>",
        ),
        (
            "A.svelte",
            "<script lang=\"ts\">\n\tlet a = 1;\n</script>\n<Kit/*|*/",
            "KitButton",
            "<script lang=\"ts\">\n\timport { KitButton } from \"kit\";\n\tlet a = 1;\n",
        ),
    ] {
        let project = open((name, source), &packages);
        let found = imported(&project, label).expect("no import");
        assert!(found.contains(expected), "{source}\n{found}");
        project.close();
    }
}

/// Only what can be a component of the framework, and nothing before the user typed a letter.
#[test]
fn package_exports_that_are_no_components() {
    let packages: Vec<(&str, &str)> = KIT.into_iter().chain(TOOLS).collect();
    let project = open(("A.vue", "<template><K/*|*/</template>"), &packages);
    let found = complete(&project);
    let mut names: Vec<&str> =
        found.iter().map(|item| &*item.label).filter(|name| name.starts_with('K')).collect();
    names.sort_unstable();
    assert_eq!(names, ["KeepAlive", "KitButton", "KitCard", "KitInput", "KitVirtual"]);
    project.close();

    let project = open(("A.vue", "<template><div></*|*/</div></template>"), &packages);
    let response: lsproto::CompletionResponse = project.typed(Method::TEXT_DOCUMENT_COMPLETION, "");
    let list = response.list.expect("no list");
    assert!(list.is_incomplete);
    assert!(!list.items.iter().any(|item| item.label == "KitButton"));
    project.close();
}

/// A library that is installed as a whole needs no imports.
#[test]
fn global_components() {
    let global = (
        "global.d.ts",
        "export {}\ndeclare module 'vue' {\n  interface GlobalComponents { KitButton: typeof \
         import('kit')['KitButton'] }\n}\n",
    );
    let mut packages = KIT.to_vec();
    packages.push(global);
    let project = open(("A.vue", "<template><Kit/*|*/</template>"), &packages);
    let found = complete(&project);
    let buttons: Vec<_> = found.iter().filter(|item| item.label == "KitButton").collect();
    assert_eq!(buttons.len(), 1);
    assert!(buttons[0].additional_text_edits.is_none());
    project.close();
}

#[test]
fn astro_components_of_other_frameworks() {
    let card = ("ui/Card.tsx", "export function Card(props: { a: number }) { return null }\n");
    let source = ("a.astro", "---\nconst a = 1\n---\n<Car/*|*/");
    let project = open(source, &[card]);
    let found = imported(&project, "Card").expect("no import");
    assert!(found.starts_with("---\nimport { Card } from \"./ui/Card\";\n"), "{found}");
    project.close();
}

const ANGULAR: [(&str, &str); 8] = [
    ("package.json", r#"{"dependencies":{"@angular/core":"21","ng-kit":"1"}}"#),
    (
        "node_modules/@angular/core/package.json",
        r#"{"name":"@angular/core","version":"21.0.0","types":"index.d.ts"}"#,
    ),
    (
        "node_modules/@angular/core/index.d.ts",
        "export declare const Component: any;\nexport declare const linkedSignal: any;\n",
    ),
    (
        "node_modules/ng-kit/package.json",
        r#"{"name":"ng-kit","version":"1.0.0","exports":{"./button":{"types":"./types/button.d.ts"}},"peerDependencies":{"@angular/core":"21"}}"#,
    ),
    (
        "node_modules/ng-kit/types/button.d.ts",
        "import * as i1 from './_tip-chunk.js';\nimport { KitTip } from './_tip-chunk.js';\nexport declare class KitButton {\n    static ɵcmp: \
         i0.ɵɵComponentDeclaration<KitButton, \"button[kitButton], a[kitButton]\", never, { \"look\": { \"alias\": \
         \"kitButton\"; \"required\": false; }; \"color\": { \"alias\": \"color\"; \"required\": false; }; }, { \
         \"pressed\": \"pressed\"; }, never, [\"*\"], true, never>;\n}\nexport declare class KitIcon {\n    static \
         ɵcmp: i0.ɵɵComponentDeclaration<KitIcon, \"kit-icon\", never, {}, {}, never, never, true, never>;\n}\nexport \
         declare class KitButtonModule {\n    static ɵmod: i0.ɵɵNgModuleDeclaration<KitButtonModule, never, [typeof \
         KitButton], [typeof KitButton, typeof i1.KitTip]>;\n}\nexport { KitTip };\n",
    ),
    (
        "node_modules/ng-kit/types/_tip-chunk.d.ts",
        "declare class KitTip {\n    static ɵdir: i0.ɵɵDirectiveDeclaration<KitTip, \"[kitTip]\", never, { \"text\": { \
         \"alias\": \"kitTip\"; \"required\": false; }; }, {}, never, never, true, never>;\n}\nexport { KitTip };\n",
    ),
    (
        "user-card.component.ts",
        "import { Component, input } from '@angular/core';\n@Component({ selector: 'app-user-card', template: '' \
         })\nexport class UserCard { name = input<string>() }\n",
    ),
    (
        "shout.pipe.ts",
        "import { Pipe } from '@angular/core';\n@Pipe({ name: 'shout' })\nexport class ShoutPipe { transform(value: \
         string) { return value } }\n",
    ),
];

fn angular_component(metadata: &str, imports: &str) -> String {
    format!(
        "import {{ Component }} from '@angular/core';\n{imports}\n@Component({{\n  selector: 'app-a',\n  \
         templateUrl: './a.component.html',{metadata}\n}})\nexport class A {{}}\n"
    )
}

fn open_template(template: &str, metadata: &str, imports: &str) -> Project {
    let component = angular_component(metadata, imports);
    let mut files = vec![("a.component.html", template), ("a.component.ts", &*component), CONFIG];
    files.extend(ANGULAR);
    Project::new(&files)
}

#[test]
fn angular_imports() {
    for (template, metadata, label, statement, list) in [
        (
            "<app-us/*|*/",
            "",
            "app-user-card",
            "import { UserCard } from './user-card.component';",
            "@Component({\n  imports: [UserCard],\n  selector: 'app-a',",
        ),
        (
            "<kit-/*|*/",
            "\n  imports: [Other],",
            "kit-icon",
            "import { KitIcon } from 'ng-kit/button';",
            "imports: [Other, KitIcon],",
        ),
        (
            "<p kitT/*|*/></p>",
            "\n  imports: [\n    Other,\n  ],",
            "kitTip",
            "import { KitTip } from 'ng-kit/button';",
            "imports: [\n    Other,\n    KitTip,\n  ],",
        ),
        (
            "<button [kitB/*|*/></button>",
            "",
            "[kitButton]",
            "import { KitButton } from 'ng-kit/button';",
            "imports: [KitButton],",
        ),
    ] {
        let project = open_template(template, metadata, "");
        let found = complete(&project);
        let item = found.iter().find(|item| item.label == label).expect("no such item");
        let edited = project.execute(item.command.as_ref().expect("no command"));
        assert_eq!(edited.len(), 1);
        let (path, text) = &edited[0];
        assert_eq!(path, "a.component.ts");
        assert!(text.contains(statement) && text.contains(list), "{template}\n{text}");
        project.close();
    }
    // Not for this element.
    let project = open_template("<p kitB/*|*/></p>", "", "");
    assert!(!complete(&project).iter().any(|item| item.label == "kitButton"));
    project.close();
}

#[test]
fn angular_library_inputs() {
    let import = "import { KitButtonModule } from 'ng-kit/button';";
    let metadata = "\n  imports: [KitButtonModule],";
    let project = open_template("<button kitButton /*|*/></button>", metadata, import);
    let found = complete(&project);
    for label in ["[color]", "(pressed)", "kitTip"] {
        let item = found.iter().find(|item| item.label == label);
        assert!(item.is_some_and(|item| item.command.is_none()), "{label}");
    }
    project.close();
    // The one the cursor is in is not taken.
    let project = open_template("<button kitButton [color/*|*/]=\"a\"></button>", metadata, import);
    assert!(complete(&project).iter().any(|item| item.label == "[color]"));
    project.close();
    let project = open_template("<button /*|*/></button>", metadata, import);
    let found = complete(&project);
    assert!(!found.iter().any(|item| item.label == "[color]"));
    assert!(found.iter().any(|item| item.label == "kitButton"));
    project.close();
}

/// The name of a default export is the one in the file that imports it.
#[test]
fn angular_default_exports() {
    let declared = "import { Component, Input } from '@angular/core';\n@Component({ selector: 'app-dot', template: '' })\nexport default class Dot { @Input() tone = '' }\n";
    let component = angular_component("\n  imports: [Dot],", "import Dot from './dot.component';");
    let mut files = vec![
        ("a.component.html", "<app-dot /*|*/ />"),
        ("a.component.ts", &*component),
        ("dot.component.ts", declared),
        CONFIG,
    ];
    files.extend(ANGULAR);
    let project = Project::new(&files);
    let found = complete(&project);
    let item = found.iter().find(|item| item.label == "[tone]");
    assert!(item.is_some_and(|item| item.command.is_none()));
    project.close();
}

/// Whether the pipe of the project is offered.
fn offers_pipe(project: &Project) -> bool {
    complete(project).iter().any(|item| item.label == "shout")
}

#[test]
fn angular_pipes_in_blocks() {
    for template in [
        "@if (a | /*|*/) { }",
        "@if (a |/*|*/) { }",
        "@if (a | sh/*|*/) { }",
        "@if (a | sh/*|*/out; as b) { {{ b }} }",
        "@if (a) { } @else if (a | /*|*/) { }",
        "@for (b of a | /*|*/; track b) { }",
        "@for (b of a; track b | /*|*/) { }",
        "@switch (a | /*|*/) { @case (1) { } }",
        "@switch (a) { @case (a | /*|*/) { } }",
        "@let b = a | /*|*/;",
        "@defer (when a | /*|*/) { }",
        "@defer (on idle; prefetch when a | /*|*/) { }",
        "<p>\n  @if (\n    a | /*|*/\n  ) { }\n</p>",
        "@for (b of a; track b) { @if ((b | /*|*/)) { } }",
        "@if (')' + (a | /*|*/)) { }",
        "@if (a | slice: 1 | /*|*/) { }",
        // Still being written.
        "@if (a | /*|*/",
        "@if (a | /*|*/ {\n  <p [id]=\"a\">{{ a }}</p>\n}",
        "@else if (a | /*|*/\n<p>a</p>",
        "@for (b of a | /*|*/",
        "@let b = a | /*|*/\n<p>a</p>",
        "@defer (when a | /*|*/",
        "@if (flag {\r\n<p [title]=\"名 | /*|*/\"></p>\r\n}",
        "@let b = ok\n<p [title]=\"名 | /*|*/\"></p>",
        "@let b = join(\"中;文\") | /*|*/;",
        "@if (/;/.test(a) | /*|*/) { }",
        "@if (/[)]/.test(a) | /*|*/) { }",
        "@if (ready { <p [title]=\"名 | /*|*/\"></p> }",
        "@if (a('甲;\r\n乙') | /*|*/) { }",
        "@if (a // b) { {{ a | /*|*/ }} }",
        "@if (1<a && (a | /*|*/)) { }",
    ] {
        let project = open_template(template, "", "");
        assert!(offers_pipe(&project), "{template}");
        project.close();
    }
    let project = open_template("@if (a | /*|*/) { }", "", "");
    let found = complete(&project);
    let item = found.iter().find(|item| item.label == "shout").expect("no such pipe");
    let edited = project.execute(item.command.as_ref().expect("no command"));
    let text = &edited[0].1;
    assert!(text.contains("import { ShoutPipe } from './shout.pipe';"), "{text}");
    assert!(text.contains("imports: [ShoutPipe],"), "{text}");
    project.close();
}

#[test]
fn angular_pipes_in_other_expressions() {
    for template in [
        "{{ a | /*|*/ }}",
        "{{ a | /*|*/",
        "{{ a ? (a | /*|*/) : 1 }}",
        "{{ `a${a | /*|*/}` }}",
        "<p [id]=\"a | /*|*/\"></p>",
        "<p bind-id=\"a | /*|*/\"></p>",
        "<p id=\"b {{ a | /*|*/ }}\"></p>",
        "<p (click)=\"a | /*|*/\"></p>",
        "<p *ngIf=\"a | /*|*/; else b\"></p>",
        "<p *ngFor=\"let b of a | /*|*/\"></p>",
        "{a | /*|*/, plural, =1 {b} other {c}}",
        "{a | /*|*/, plural, =1 ",
        "<p title=\"{{ '{{' + a | /*|*/ }}\"></p>",
        "<p title=\"{{ b('}}') | /*|*/ }}\"></p>",
        "{{ b('}}') | /*|*/ }}",
        "{{ title\r\n<p [title]=\"名 | /*|*/\"></p>",
        "{{ '<b>' + a | /*|*/ }}",
        "<p data-bind-id=\"a | /*|*/\"></p>",
        "<textarea>a <b {{ a | /*|*/ }}</textarea>",
        "<textarea>{{ a }}</textarea>@if (a | /*|*/) { }",
        "{a({ b: c }) | /*|*/, plural, other {d}}",
    ] {
        let project = open_template(template, "", "");
        assert!(offers_pipe(&project), "{template}");
        project.close();
    }
}

#[test]
fn no_angular_pipes_outside_of_expressions() {
    for template in [
        "a | /*|*/",
        "@if (a) { b | /*|*/ }",
        "(a) | /*|*/",
        "<p title=\"a | /*|*/\"></p>",
        "<!-- {{ a | /*|*/ }} -->",
        "{{ 'a | /*|*/' }}",
        "{{ a // | /*|*/\n }}",
        "{{ /a|/*|*/b/ }}",
        "<p [id]=\"'a | /*|*/'\"></p>",
        "@if ('a | /*|*/') { }",
        "@if (a || /*|*/) { }",
        "@if (a; as b | /*|*/) { }",
        "@let b = 'a | /*|*/';",
        "@let b | /*|*/ = a;",
        "@defer (on a | /*|*/) { }",
        "@defer { } @placeholder (minimum 1 | /*|*/) { }",
        "@i | /*|*/",
        "{{ a | shout || /*|*/ b }}",
        "@if (a | shout // note | /*|*/\r\n) { }",
        "@for (b | /*|*/ of a; track b) { }",
        "@for (b of /a|/*|*/b/.test(a) ? a : a; track b) { }",
        "@for (b of a; track /a|/*|*/b/.test(b)) { }",
        "@for (b of a; trackBy | /*|*/) { }",
        "@defer (whenReady | /*|*/) { }",
        "@if (ready\r\n<div>a | /*|*/</div>",
        "<p>2 < 3 | /*|*/, plural, noun</p>",
        "@if (a === '甲\r\n乙 | /*|*/') { }",
        "@if (/a|/*|*/",
        "<p data-id=\"a | /*|*/\"></p>",
        "<textarea>@if (a | /*|*/) { }</textarea>",
        "@if (a |/*|*/| b) { }",
    ] {
        let project = open_template(template, "", "");
        assert!(!offers_pipe(&project), "{template}");
        project.close();
    }
}

/// A template that is not finished does not change what the next one in the script is.
#[test]
fn angular_pipes_in_scripts_with_several_templates() {
    for first in ["<!--", "@if (a", "<p title=\"", "{{ a"] {
        let source = format!(
            "import {{ Component }} from '@angular/core';\n@Component({{ template: '{first}' }})\nexport class A {{}}\n\
             @Component({{ template: '{{{{ 名 | /*|*/ }}}}' }})\nexport class B {{}}\n"
        );
        let mut files = vec![("a.ts", &*source), CONFIG];
        files.extend(ANGULAR);
        let project = Project::new(&files);
        assert!(offers_pipe(&project), "{first}");
        project.close();
    }
    let source = "import { Component } from '@angular/core';\n@Component({ template: 'a |' })\nexport class A {}\n\
                  @Component({ template: '/*|*/' })\nexport class B {}\n";
    let mut files = vec![("a.ts", source), CONFIG];
    files.extend(ANGULAR);
    let project = Project::new(&files);
    assert!(!offers_pipe(&project));
    project.close();
}
