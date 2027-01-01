//! How the text of a template is read, as Angular's lexer does. `ngc` 22 says the same about each of these.

use crate::harness::Project;
use crate::vue_test::errors;

const CONFIG: &str = r#"{"compilerOptions":{"lib":["es2020","dom"],"strict":true,"module":"esnext","moduleResolution":"bundler"},"angularCompilerOptions":{"strictTemplates":true}}"#;
const CLASS: &str = "import { Component } from '@angular/core'
@Component({ templateUrl: './a.component.html' })
export class AComponent {
  a = 'x'; n = 1; b = true
  items = [{ id: 1, name: 'x' }]
  user: { name: string } | null = null
  f(...args: any[]) { return 1 }
  only(text: '&') {}
}
";

/// Checks templates in which every `nope` that is reported is one that Angular reads as an expression.
fn check(cases: &[(&str, &[&str])]) {
    for (template, expected) in cases {
        let source = format!("/*|*/{template}\n");
        let mut found = errors(Project::new(&[
            ("node_modules/@angular/core/index.d.ts", include_str!("angular_core.d.ts")),
            ("node_modules/@angular/common/index.d.ts", include_str!("angular_common.d.ts")),
            ("tsconfig.json", CONFIG),
            ("a.component.ts", CLASS),
            ("a.component.html", &source),
        ]));
        found.sort();
        assert_eq!(found, *expected, "{template}");
    }
}

#[test]
fn elements_that_are_not_bound() {
    check(&[
        ("<pre ngNonBindable>{{ nope }}</pre>{{ nope }}", &["2339 nope"]),
        ("<p ngNonBindable><b [title]=\"nope\" *ngIf=\"nope\">@if (nope) { x }</b></p>", &[]),
        ("<p ngNonBindable><!-- </p> --><i #r></i></p>{{ r }}", &["2339 r"]),
        // Its own attributes are.
        ("<p ngNonBindable [title]=\"nope\">{{ nope }}</p>", &["2339 nope"]),
        ("<p [title]=\"nope\" i18n=\"{{ nope }}\"></p>", &["2339 nope"]),
        ("<script [src]=\"nope\">{{ nope }}</script><style [title]=\"nope\"></style>", &[]),
        (
            "<ng-content [select]=\"nope\"><i #r></i>{{ r.nope }}</ng-content>{{ r }}",
            &["2339 nope", "2339 r"],
        ),
    ]);
}

#[test]
fn elements_with_text_only() {
    check(&[
        ("<textarea>{{ nope }}<b [title]=\"nope\"></b>@if (nope) { x }</textarea>", &["2339 nope"]),
        ("<title>{{ nope }}<b [title]=\"nope\"></b></title>", &["2339 nope"]),
        ("<svg><style>{{ nope }}</style></svg>", &["2339 nope"]),
        ("<svg><foreignObject><style>{{ nope }}</style></foreignObject></svg>", &[]),
        ("<!doctype {{ nope }}><?xml {{ nope }} ?>{{ nope }}", &["2339 nope"]),
        ("<![CDATA[ <b [title]=\"nope\"> {{ nope }} ]]>", &["2339 nope"]),
        // An `&` in it makes text of the braces.
        ("<textarea>{{ a && nope }} &amp; {{ nope }}</textarea>", &["2339 nope"]),
        (
            "<title>x</TITLE ><textarea></textareaX><b [title]=\"nope\"></b></textarea>{{ nope }}",
            &["2339 nope"],
        ),
        ("<STYLE>{{ nope }}</STYLE><ng-content title=\"{{ nope }}\"></ng-content>", &[]),
        (
            "<NG-CONTENT title=\"{{ nope }}\" bind-title=\"nope\" on-click=\"nope()\"></NG-CONTENT>",
            &[],
        ),
        ("<svg><style>{{ a && nope }}</style></svg>", &["2339 nope"]),
        ("<title>x</ title><p ngNonBindable></ p><b [title]=\"nope\"></b>", &["2339 nope"]),
    ]);
}

#[test]
fn elements_without_closing_tags() {
    let is_null: &[&str] = &["2531 user"];
    check(&[
        ("<ul><li *ngIf=\"user\">{{ user.name }}<li>{{ user.name }}</ul>", is_null),
        ("<table><tr><td *ngIf=\"user\">{{ user.name }}<td>{{ user.name }}</table>", is_null),
        ("<p *ngIf=\"user\">{{ user.name }}<div>{{ user.name }}</div>", is_null),
        ("<li *ngIf=\"user\"><ul><li>{{ user.name }}</li></ul></li>", &[]),
        ("<p *ngIf=\"user\">@if (b) { <p>{{ user.name }}</p> }</p>", &[]),
        // A tag only ends one element, and a message none.
        ("<p *ngIf=\"user\"><br><p><div>{{ user.name }}</div>", &[]),
        ("<p *ngIf=\"user\"><br>{n, plural, other {x}}<div>{{ user.name }}</div>", &[]),
        ("<p *ngIf=\"user\"><br/><p>{{ user.name }}</p>", is_null),
        ("<p *ngIf=\"user\"><br><!-- --><p>{{ user.name }}</p>", is_null),
        ("<ul><li *ngIf=\"user\"><br><li>{{ user.name }}</ul>", &[]),
        ("<ul><li *ngIf=\"user\"><br> <li>{{ user.name }}</ul>", is_null),
        (
            "<INPUT ngNonBindable>{{ nope }}<p ngNonBindable><DIV>{{ nope }}</DIV>",
            &["2339 nope", "2339 nope"],
        ),
    ]);
}

#[test]
fn entities_in_expressions() {
    check(&[
        ("<b [title]=\"a &amp;&amp; nope\"></b>", &["2339 nope"]),
        (
            "<b [title]=\"n &lt;= 1 && n &gt; 2 ? a : a\" (click)=\"f(() =&gt; nope)\"></b>",
            &["2339 nope"],
        ),
        ("<b [title]=\"&quot;x&quot; + &#39;y&#x27; + a\"></b>", &[]),
        ("<b title=\"{{ n &gt; 1 }}\"></b>{{ n &lt; 2 }}{{ a&nbsp;+ nope }}", &["2339 nope"]),
        ("<b [title]=\"'&amp;中é&#233;&lt;' + nope\"></b>{{ '&quot;' + a }}", &["2339 nope"]),
        (
            "<b title=\"{{ &quot;it's&quot; }}{{ nope }}\"></b>{{ &quot;it's&quot; + nope }}",
            &["2339 nope", "2339 nope"],
        ),
        // Strings of Angular can have lines, and end where the decoded text has a quote.
        (
            "<b [title]=\"'First&#10;Second\nThird' + nope\"></b>{{ 'a\nb' + nope }}",
            &["2339 nope", "2339 nope"],
        ),
        ("@let x = 'a\nb' + nope;\n@if (a === 'a\nb') { {{ x }} }", &["2339 nope"]),
        ("<b [title]=\"`a&#10;b\n` + nope\"></b>{{ a || 'It&apos;s me' }}", &["2339 nope"]),
        // The string is the same.
        (
            "{{ only('&amp;') }}{{ only('&#65;&lt;') }}{{ only('&#x26;&nbsp;') }}",
            &["2345 '&#65;&lt;'", "2345 '&#x26;&nbsp;'"],
        ),
        ("<b title=\"It's {{ only('&amp;') }}\" [title]=\"b && only('&amp;')\"></b>", &[]),
        // In an interpolation Angular looks for an entity from the first `&` on.
        ("{{ b && only('&amp;') }}", &["2345 '&amp;'"]),
        ("{{ only('&#92;u0026') }}{{ only('&copy;') }}", &["2345 '&copy;'"]),
        (
            "<b [title]=\"`ok ${1 &lt; 2}${nope &lt; 2}`\" [id]=\"u&#115;er?.nope\"></b>",
            &["2339 nope", "2339 nope"],
        ),
        // An ampersand is one.
        ("<b [title]=\"b && a\"></b><a href=\"?a=1&b={{ nope }}\">x</a>", &["2339 nope"]),
    ]);
}

#[test]
fn ends_of_expressions() {
    check(&[
        ("{{ '}}' + nope }}", &["2339 nope"]),
        ("<b title=\"{{ '}}' + nope }} {{ nope }}\"></b>", &["2339 nope", "2339 nope"]),
        ("{{ 'it\\'s }}' + nope }}", &["2339 nope"]),
        ("{{ a // it's }}{{ nope }}", &["2339 nope"]),
        ("<p>{{ [`a </p><p>{{ f(\"a </p><p>{{ f('a\\</p>{{ nope }}", &["2339 nope"]),
        // A mistake, at the end of the string.
        ("<b [title]=\"f('a\"></b>{{ nope }}", &["1002 ", "2339 nope"]),
        // A comment ends with the expression, not with the line.
        ("{{ a // b\n + nope }}<b [title]=\"a // &lt;\n + nope\"></b>{{ nope }}", &["2339 nope"]),
        (
            "{{ a // it's\n + 'y\nz' }}<b (click)=\"f() // it's \\\n; f(nope)\"></b>{{ nope }}",
            &["2339 nope"],
        ),
        ("@let x = a // b\n + nope; {{ x.nope }}", &["2339 nope"]),
        (
            "{n // b\n + nope, plural, other {x}}{n + 'x\ny' + nope, plural, other {x}}",
            &["2339 nope"],
        ),
        (
            "@for (i of items // b\n + nope; track\n i; let x = $index) { {{ i.nope }}{{ x.nope }} }",
            &["2339 nope", "2339 nope"],
        ),
        ("<b [title]=\"'http://a\n' + nope\"></b>", &["2339 nope"]),
        ("@let x = 'a;b' + nope; {{ x }}", &["2339 nope"]),
        ("<b // [title]=\"nope\"\n /* [id]=\"nope\" */ [id]=\"nope\"></b>", &["2339 nope"]),
        ("<b [class.w-1/2]=\"nope\"></b>", &["2339 nope"]),
        (
            "<b [class.[&>p]:mt-2]=\"nope\" [class.[data-state=open]:p-1]=\"nope\"></b>",
            &["2339 nope", "2339 nope"],
        ),
        ("<b hidden/* [id]=\"nope\" */></b>", &[]),
        // Text, as nothing ends it.
        ("<b title=\"{{ nope\"></b><textarea>{{ nope</textarea><p>{{ nope</p>{{ nope + ", &[]),
        ("{{ 'a }} {{ nope }}<b title=\"{{ 'a }}\"></b><textarea>{{\"}}\"{{\"}}\"</textarea>", &[]),
        ("<i *ngIf=\"n * n * n * n; $\"></i>", &[]),
        ("<INPUT (input)=\"only($event.target.nope)\">", &["2339 nope"]),
        (
            "<i *ngIf='n * 2; $'></i><i *ngIf=\"b; $\"></i><i *ngIf=\"\"></i><i *ngFor=\"let i of\"></i>",
            &[],
        ),
    ]);
}

#[test]
fn blocks() {
    check(&[
        ("@defer (prefetch when nope) { x }", &["2339 nope"]),
        ("@defer (on timer(1s); hydrate  when nope; when f(')')) { x }", &["2339 nope"]),
        ("@defer (prefetch when f) { x }", &["2774 f"]),
        ("@if (b) { x } @else   if (nope) { x }", &["2339 nope"]),
        ("@for (i\nof\nitems; track i) { {{ i.nope }} }", &["2339 nope"]),
        ("@for ((i of items); track i) { {{ i.nope }} }", &["2339 nope"]),
        (
            "{nope, plural, =0 {a <b [title]=\"nope\">{{ nope }}</b>} other {b}}",
            &["2339 nope", "2339 nope"],
        ),
        ("{n, plural, =0 {{a, select, x {{{ nope }}}}}}", &["2339 nope"]),
        ("{n, plural, =0 {<img alt=\"{{ nope }}\" [id]=\"nope\">}}", &["2339 nope"]),
        ("@if (user) { {n, plural, other {{{ n }} docs}} {{ user.name }} }", &[]),
        // Angular looks at all of a tag in a message, and at no entities.
        (
            "{n, plural, other {<b [title]=\"{{ nope }}\" ngNonBindable>{{ nope }}</b>}}",
            &["2339 nope", "2339 nope"],
        ),
        (
            "{n, plural, other {{{ only('&amp;') }}<textarea>{{ nope }}</textarea>}}",
            &["2345 '&amp;'"],
        ),
        (
            "{nope + '{ { {', select, other {ok}}{n<nope, select, other {ok}}",
            &["2339 nope", "2339 nope"],
        ),
        ("@boundary { {{ nope }} } @error { {n, plural, other {x}} }", &["2339 nope"]),
        (
            "@boundary { x } @error (let e; when e.name) { {{ e.nope }} } @error { {{ $error.nope }}{{ $reset() }} }",
            &["2339 nope", "2339 nope"],
        ),
        (
            "@boundary { x } @error (let e = $error, r = $reset) { {{ e.message }}{{ r.nope }} }",
            &["2339 nope"],
        ),
        (
            "@boundary { x } @error (when !user) { a } @error { {{ user.name }}{{ nope }} } {{ nope }}",
            &["2339 nope", "2339 nope"],
        ),
        (
            "@boundary { x } @error (when\n user) { {{ user.name }}<b (click)=\"f(user.name)\"></b> }",
            &["2531 user"],
        ),
        ("@boundary { x } @error (let\n e) { {{ e.nope }} }", &["2339 nope"]),
        ("@defer { x } @error { {{ $error }} }", &["2339 $error"]),
    ]);
}

#[test]
fn entities_in_structural_directives() {
    let class = CLASS.replace("{ Component }", "{ Component, Directive, Input }")
        + "@Directive({ selector: '[appIn]' })\nexport class InDirective { @Input() appIn = '' }\n";
    for (options, expected) in [("", &["2345 n &gt; 0"][..]), (",\"strictInputTypes\":false", &[])]
    {
        let config = CONFIG.replace("Templates\":true", &format!("Templates\":true{options}"));
        let found = errors(Project::new(&[
            ("node_modules/@angular/core/index.d.ts", include_str!("angular_core.d.ts")),
            ("tsconfig.json", &config),
            ("a.component.ts", &class),
            ("a.component.html", "/*|*/<p *appIn=\"n &gt; 0\"></p>\n"),
        ]));
        assert_eq!(found, expected, "{options}");
    }
}

/// What the scope of the component does not have, where the text that Angular reads is not the one in the file.
#[test]
fn unknown_names() {
    let parts = "import { Component, Directive, Input, Pipe } from '@angular/core'
@Directive({ selector: 'button.primary' })
export class Primary { @Input() tone = '' }
@Directive({ selector: '[appIn]' })
export class In { @Input() appIn = ''; @Input() appInText = ''; @Input() appInCount = 1 }
@Component({ selector: 'app-b', template: '' })
export class B {}
@Pipe({ name: 'one' })
export class One { transform(value: string) { return value } }
@Pipe({ name: 'two' })
export class Two { transform(value: string) { return value } }
";
    let imports = "import { Component } from '@angular/core'
import { DatePipe, NgIf } from '@angular/common'
import { B, In, One, Primary, Two } from './parts'
";
    let check = |options: &str, files: &[(&str, &str)], expected: &[&str], template: &str| {
        let config = CONFIG.replace("\"strictTemplates\":true", options);
        let mut all = vec![
            ("node_modules/@angular/core/index.d.ts", include_str!("angular_core.d.ts")),
            ("node_modules/@angular/common/index.d.ts", include_str!("angular_common.d.ts")),
            ("tsconfig.json", &*config),
            ("parts.ts", parts),
        ];
        all.extend_from_slice(files);
        let mut found = errors(Project::new(&all));
        found.sort();
        assert_eq!(found, expected, "{options}: {template}");
    };
    let strict = "\"strictTemplates\":true";
    let loose = "\"strictTemplates\":false";
    for (options, template, expected) in [
        // Angular looks at elements where nothing is bound, too.
        (
            strict,
            "<p ngNonBindable><app-c [b]=\"1\">{{ a | c }}@if (a) { <app-d /> }</app-c><app-b /></p>{{ a | c }}",
            &["8001 app-c", "8001 app-d", "8004 c"][..],
        ),
        (
            loose,
            "<p *ngIf=\"a\" ngNonBindable><app-c /></p><p ngNonBindable><app-d /></p>",
            &["8001 app-d"],
        ),
        // Messages have no elements for it, but pipes.
        (strict, "{n, plural, other {<app-c />{{ a | c }}}}", &["8004 c"]),
        (strict, "<button class=\"a&#32;primary\" [tone]=\"a\"></button>", &[]),
        (strict, "<button class=\"a&#10;primary\" [tone]=\"n\"></button>", &["2345 n"]),
        (strict, "<button class=\"a&amp;primary\" [tone]=\"a\"></button>", &["8002 tone"]),
        (strict, "<button class=\"[&>p]:a primary\" [tone]=\"a\"></button>", &[]),
        (
            strict,
            "<b title=\"{{ &quot;a&quot; | c }}\" [id]=\"&quot;a&quot; | o&#110;e | d&#97;te\"></b>{{ 1 &lt; (n | d) }}",
            &["8004 c", "8004 d"],
        ),
        // Only what is not in a view is checked, and the places tell which that is.
        (
            loose,
            "<b *ngIf=\"a\"><i [b]=\"1\" [id]=\"&quot;a&quot; | c\"></i></b><b title=\"{{ &quot;a&quot; | d }}\" [e]=\"1\"></b>",
            &["8002 e", "8004 d"],
        ),
        (
            loose,
            "<ng-content>{{ nope | c }}<app-c /></ng-content>",
            &["2339 nope", "8001 app-c", "8004 c"],
        ),
        (loose, "<ng-content *ngIf=\"a\">{{ nope | c }}<app-c /></ng-content>", &[]),
        (loose, "@boundary { {{ nope }} } @error { {{ nope }} }{{ nope }}", &["2339 nope"]),
        // Text, as nothing ends it.
        (loose, "<b title=\"{{ a | c\"></b><b>{{ a. </b>{{ nope }}", &["2339 nope"]),
        // A key without a value has an empty string.
        (strict, "<b *appIn=\"a; text\"></b><b *appIn=\"a; count\"></b>", &["2345 "]),
    ] {
        let page = format!(
            "{imports}@Component({{ templateUrl: './page.html', imports: [B, DatePipe, In, NgIf, One, Primary] }})
export class Page {{ a = ''; n = 1 }}
"
        );
        let template = format!("/*|*/{template}\n");
        check(options, &[("page.ts", &page), ("page.html", &template)], expected, &template);
    }
    // Two templates in a file: each pipe belongs to one of them.
    let long = "a".repeat(200);
    let two = format!(
        "/*|*/{imports}@Component({{ template: `{{{{ &quot;{long}&quot; | one }}}}{{{{ &quot;a&quot; | two }}}}`, imports: [One] }})
export class First {{ a = '' }}
@Component({{ template: `{{{{ &quot;a&quot; | two }}}}{{{{ a | one }}}}`, imports: [Two] }})
export class Second {{ a = '' }}
"
    );
    check(strict, &[("two.ts", &two)], &["8004 one", "8004 two"], "two");
}
