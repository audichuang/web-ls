use tsrs_lsproto::{self as lsproto, Method, TextEdit};

use crate::harness::Project;

fn format(name: &str, input: &str, spaces: bool) -> Vec<TextEdit> {
    let marked = format!("/*|*/{input}");
    let project = Project::new(&[(name, &marked)]);
    let result: lsproto::TextEditsOrNull = project.typed(
        lsproto::TEXT_DOCUMENT_FORMATTING_INFO.method,
        &format!(r#","options":{{"tabSize":2,"insertSpaces":{spaces}}}"#),
    );
    project.close();
    result.text_edits.unwrap_or_default()
}

#[test]
fn format_documents() {
    for (name, input, expected) in [
        ("a.html", "<div>\n<section>\n<p>hello</p>\n</section>\n</div>", "  <section>"),
        ("a.css", ".a{color:red;margin:1px;}", "  color: red;"),
        ("a.scss", "$x:red;.a{color:$x}", "  color: $x;"),
        ("a.less", "@x:red;.a{color:@x}", "  color: @x;"),
    ] {
        let edits = format(name, input, true);
        assert_eq!(edits.len(), 1, "{name}");
        let text = &edits[0].new_text;
        assert!(text.contains(expected), "{name}: {text}");
        assert!(format(name, text, true).is_empty(), "{name}");
    }
}

#[test]
fn tabs_crlf_and_utf16() {
    let edits = format("a.css", ".a{\r\ncontent:'🌱';}", false);
    let edit = &edits[0];
    assert!(edit.new_text.contains("\r\n\tcontent: "), "{edit:?}");
    assert_eq!(edit.range.end.line, 1);
    assert_eq!(edit.range.end.character, 14);
}

#[test]
fn leave_invalid_css_alone() {
    assert_eq!(format("a.css", ".a { color: '", true), Vec::<TextEdit>::new());
}

const TEMPLATE: &str = r#"<section class=" list  wide ">
@let  count = users?.length ?? 0;
@if (count > 0 && title; as total) {
<h1>{{ title | uppercase }}: {{ total?.name }}</h1>
} @else if (count === 0) {
<p>None</p>
} @else {
<p>{{ `${count}  users` }}</p>
}
@for (user of users; track user.id; let i = $index) {
<app-row *ngIf="user" [user]="user" (picked)="pick( user );" [(open)]="open"></app-row>
} @empty {
<p>{count, plural, =0 {no users} other {{{ count }} users}}</p>
}
@switch (count) {
@case (1) {
<b>one</b>
}
@default {
<b>more</b>
}
}
@defer (on viewport) {
<app-chart />
} @placeholder {
<pre>
  a
    b</pre>
}
<li *ngFor="let user of users; trackBy: byId; let last = last"><b>{{ user.name }}</b> <i>{{ last }}</i></li>
</section>
"#;

const FORMATTED: &str = r#"<section class="list wide">
  @let count = users?.length ?? 0;
  @if (count > 0 && title; as total) {
    <h1>
      {{ title | uppercase }}: {{ total?.name }}
    </h1>
  } @else if (count === 0) {
    <p>None</p>
  } @else {
    <p>{{ `${count}  users` }}</p>
  }
  @for (user of users; track user.id; let i = $index) {
    <app-row
      *ngIf="user"
      [user]="user"
      (picked)="pick( user )"
      [(open)]="open"
    ></app-row>
  } @empty {
    <p>{count, plural, =0 {no users} other {{{ count }} users}}</p>
  }
  @switch (count) {
    @case (1) {
      <b>one</b>
    }
    @default {
      <b>more</b>
    }
  }
  @defer (on viewport) {
    <app-chart />
  } @placeholder {
    <pre>
  a
    b</pre>
  }
  <li *ngFor="let user of users; trackBy: byId; let last = last">
    <b>{{ user.name }}</b> <i>{{ last }}</i>
  </li>
</section>
"#;

/// The HTML of a component is formatted as markup, and never as the TypeScript it is translated to.
#[test]
fn templates_of_components() {
    let manifest = ("package.json", r#"{"dependencies":{"@angular/core":"*"}}"#);
    let options = r#","options":{"tabSize":2,"insertSpaces":true}"#;
    // The component has the name of its template, or another.
    for script in ["page.component.ts", "other.ts"] {
        let component = "import { Component } from '@angular/core'
@Component({ templateUrl: './page.component.html' })
export class PageComponent { [name: string]: any }
";
        let format = |text: &str| {
            let marked = format!("/*|*/{text}");
            let project =
                Project::new(&[manifest, (script, component), ("page.component.html", &marked)]);
            let result: lsproto::TextEditsOrNull =
                project.typed(lsproto::TEXT_DOCUMENT_FORMATTING_INFO.method, options);
            project.close();
            let edit = result.text_edits.unwrap_or_default().pop();
            edit.map_or(text.to_string(), |edit| edit.new_text)
        };
        assert_eq!(format(TEMPLATE), FORMATTED, "{script}");
        assert_eq!(format(FORMATTED), FORMATTED, "{script}");
        // These say nothing about how the element is displayed.
        for attribute in ["[style.color]=\"displayColor\"", "style=\"display: block !important\""] {
            let heading = |space: &str, end: &str| {
                format!("<h1 {attribute}>{space}{{{{ title }}}}: {{{{ total }}}}{end}</h1>\n")
            };
            assert_eq!(format(&heading("", "")), heading("\n  ", "\n"), "{script}");
        }
        for text in UNCHANGED {
            assert_eq!(format(text), *text, "{script}");
        }
    }
}

/// Formatting these would change what they show or say, or the formatter does not know them.
const UNCHANGED: &[&str] = &[
    // The translation is found by the text of the message, whitespace included.
    "<p i18n>\n    Hello <b>you</b>\n      there\n</p>\n",
    // Text gets a space that the page shows.
    "<div class=\"name\">{{ user.title }}{{ user.name }}</div>\n",
    "<span class=\"{{ name.includes('  ') ? 'wrong' : '' }}\"></span>\n",
    "<span>{n, plural, =1 {One file} other {{{ n }}\n    files}}</span>\n",
    "<span style=\"white-space: pre-line\">One\ntwo</span>\n",
    "<span class=\"[white-space:pre-line]\">One\ntwo</span>\n",
    "<p ngPreserveWhitespaces>One  two</p>\n",
    "<p>{n, plural, =1 {{role, select, user {{{ name }}} other {Guest}}} other {Many\n    users}}</p>\n",
    "<div class=\"d-inline\">Hello </div><span>you</span>\n",
    "<div [ngStyle]=\"{ display: 'inline' }\">Hello </div><span>you</span>\n",
    // Not finished.
    "<div>\n<p>{{ a }}</p></div>\n@if (a {\n",
];

/// Only the scripts are formatted, as files of their own: not what the component is translated to.
#[test]
fn scripts_of_components() {
    let script = "const  list=[1,2]\nconst item={'a':1};\n";
    let formatted = "const list = [1, 2]\nconst item = { 'a': 1 };\n";
    let vue = |script: &str| {
        format!(
            "<script setup lang=\"ts\" generic=\"T extends  string\">\n{script}</script>\n<template>\n\
             <p v-for=\"one in list\" :key=\"one\" @click=\"go( one )\">{{{{ one+1 }}}} {{{{ item.a }}}}</p>\n</template>\n"
        )
    };
    let svelte = |script: &str| {
        format!(
            "<script lang=\"ts\">\nexport let one: number;\n{script}</script>\n{{#each list as one (one)}}\n\
             <p onclick={{()=>go( one )}}>{{ one+1 }}</p>\n{{/each}}\n{{#if item.a>0}}<p>{{item.a }}</p>{{/if}}\n"
        )
    };
    let astro = |script: &str| {
        format!(
            "---\n{script}---\n<ul>{{list.map(one=><li title={{ item.a }}>{{ one+1 }}</li>)}}</ul>\n<script>\n{script}</script>\n"
        )
    };
    for (name, text, expected) in [
        ("a.vue", vue(script), vue(formatted)),
        ("a.svelte", svelte(script), svelte(formatted)),
        ("a.astro", astro(script), astro(formatted)),
    ] {
        for method in [Method::TEXT_DOCUMENT_FORMATTING, Method::TEXT_DOCUMENT_RANGE_FORMATTING] {
            assert_eq!(edited(name, &format!("/*<*/{text}/*>*/"), method, ""), expected);
        }
    }
    for (name, text, expected) in [
        // JSX without a `lang`, which Vue 2 takes.
        (
            "a.vue",
            "<script>\nexport default { render() { return <b>Wi-Fi</b> } , a:1 }\n</script>\n",
            "<script>\nexport default { render() { return <b>Wi-Fi</b> }, a: 1 }\n</script>\n",
        ),
        (
            "a.svelte",
            "<script lang=\"typescript\">\nconst  a=1;\n</script>\n",
            "<script lang=\"typescript\">\nconst a = 1;\n</script>\n",
        ),
        // TypeScript, not the TSX that the whole file becomes.
        (
            "a.astro",
            "---\nconst first = <T>(all: T[]) => all[0];\nconst  re = /^\\d{1,3}$/;\n---\n",
            "---\nconst first = <T>(all: T[]) => all[0];\nconst re = /^\\d{1,3}$/;\n---\n",
        ),
        (
            "a.astro",
            "---\nconst  all = (<string>Astro.props.html).split(\"<br/>\");\n---\n",
            "---\nconst all = (<string>Astro.props.html).split(\"<br/>\");\n---\n",
        ),
        (
            "a.astro",
            "<script is:inline data-type=\"notice\">const  a=1;</script>\n",
            "<script is:inline data-type=\"notice\">const a = 1;</script>\n",
        ),
        // Not scripts, or not finished.
        (
            "a.astro",
            "<script is:inline type = \"text/plain\">SKU-123</script>\n",
            "<script is:inline type = \"text/plain\">SKU-123</script>\n",
        ),
        (
            "a.svelte",
            "<script>\nconst  a=1;\n<p>Wi-Fi</p>\n</script",
            "<script>\nconst  a=1;\n<p>Wi-Fi</p>\n</script",
        ),
        (
            "a.astro",
            "<script is:inline type=\"text/x-template\"><p>Price: {{price}}</p></script>\n",
            "<script is:inline type=\"text/x-template\"><p>Price: {{price}}</p></script>\n",
        ),
        (
            "a.vue",
            "<script lang=\"coffee\">\nexport default\n  data: ->\n    count:  1\n</script>\n",
            "<script lang=\"coffee\">\nexport default\n  data: ->\n    count:  1\n</script>\n",
        ),
        (
            "a.svelte",
            "<script>\nconst  a=1;\n<p>Wi-Fi</p>\n",
            "<script>\nconst  a=1;\n<p>Wi-Fi</p>\n",
        ),
        (
            "a.astro",
            "<code>{'<script>const  a=1;</script>'}</code>\n",
            "<code>{'<script>const  a=1;</script>'}</code>\n",
        ),
    ] {
        let marked = format!("{text}/*|*/");
        assert_eq!(edited(name, &marked, Method::TEXT_DOCUMENT_FORMATTING, ""), expected);
    }
    // While typing, too.
    let text = "<script>\nexport let  a=1;/*|*/\n</script>\n";
    let typed = edited("a.svelte", text, Method::TEXT_DOCUMENT_ON_TYPE_FORMATTING, r#","ch":";""#);
    assert_eq!(typed, "<script>\nexport let a = 1;\n</script>\n");
}

/// The file after the request.
fn edited(name: &str, marked: &str, method: Method, params: &str) -> String {
    let project = Project::new(&[(name, marked)]);
    let options = r#""options":{"tabSize":4,"insertSpaces":true}"#;
    let result: lsproto::TextEditsOrNull = project.typed(method, &format!("{params},{options}"));
    let changes = std::iter::once((project.uri(), result.text_edits.unwrap())).collect();
    let edit = lsproto::WorkspaceEdit { changes: Some(changes), ..Default::default() };
    let text = project.apply(edit).remove(0).1;
    project.close();
    text
}
