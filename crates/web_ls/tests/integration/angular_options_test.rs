//! What the options of Angular's compiler change in the checks of a template. All of it is what `ngc` reports.

use tsrs_lsproto::{self as lsproto, Method};

use crate::angular_test::DECLARATIONS;
use crate::harness::Project;
use crate::vue_test::{CONFIG, current_errors, errors};

const KID: &str = "import { Component, EventEmitter, Input, Output, Pipe } from '@angular/core'
export interface User { id: number; name: string }
@Pipe({ name: 'own' })
export class Own { transform(value: User | null, size: number): User { return value! } }
@Component({ selector: 'app-kid', template: '' })
export class Kid {
  @Input() num = 1
  @Input() protected own = ''
  @Input() readonly fixed: string = ''
  @Input() private hidden = ''
  @Input() some: {} = 1
  @Input() weak: { size?: number } = {}
  @Input() whole: { size: number; other: string } | null = null
  @Output() picked = new EventEmitter<User>()
}
";
const PAGE: &str = "import { Component } from '@angular/core'
import type { User } from './kid'
@Component({ templateUrl: './page.html' })
export class Page<T extends { id: number }> {
  item!: T
  name = 'a'
  maybe: number | null = null
  user: User | null = null
  users: User[] | null = null
  all: User[] = []
  data: unknown
  private secret = ''
  box: { run?(value: number): string } | null = null
}
";
const NOTHING: [&str; 0] = [];

fn config(options: &str) -> String {
    CONFIG.replacen('{', &format!("{{\"angularCompilerOptions\": {{ {options} }}, "), 1)
}

fn package(version: &str) -> String {
    format!("{{ \"name\": \"@angular/core\", \"version\": \"{version}\" }}")
}

fn project(version: &str, config: &str, template: &str) -> Project {
    project_at(version, config, &format!("/*|*/{template}"))
}

/// The cursor is in the template.
fn project_at(version: &str, config: &str, template: &str) -> Project {
    Project::new(&[
        ("node_modules/@angular/core/index.d.ts", DECLARATIONS),
        ("node_modules/@angular/core/package.json", &package(version)),
        ("tsconfig.json", config),
        ("kid.ts", KID),
        ("page.ts", PAGE),
        ("page.html", &format!("{template}\n")),
    ])
}

#[test]
fn every_option_on_its_own() {
    // The last says whether the option does something without `strictTemplates`.
    for (option, template, expected, is_enough) in [
        ("strictInputTypes", "<app-kid [num]=\"name\" />", "2345 name", true),
        ("strictNullInputTypes", "<app-kid [num]=\"maybe\" />", "2345 maybe", false),
        ("strictAttributeTypes", "<app-kid num=\"1\" />", "1360 1", false),
        ("strictOutputEventTypes", "<app-kid (picked)=\"$event.nope\" />", "2339 nope", true),
        ("strictOutputEventTypes", "<app-kid (picked) = \"$event.nope\" />", "2339 nope", true),
        ("strictDomEventTypes", "<p (click)=\"$event.nope\"></p>", "2339 nope", true),
        ("strictDomEventTypes", "<p (click) = \"$event.nope\"></p>", "2339 nope", true),
        ("strictDomLocalRefTypes", "<p #a></p>{{ a.nope }}", "2339 nope", false),
        ("strictSafeNavigationTypes", "{{ (user?.id)!.nope }}", "2339 nope", true),
        ("strictContextGenerics", "{{ item.nope }}", "2339 nope", true),
        ("strictLiteralTypes", "{{ [1].nope }}", "2339 nope", true),
    ] {
        for version in ["21.2.0", "22.3.0"] {
            let found = |is_strict: bool, own: &str| {
                let options = format!("\"strictTemplates\": {is_strict}{own}");
                errors(project(version, &config(&options), template))
            };
            let on = format!(", \"{option}\": true");
            assert_eq!(found(true, ""), [expected], "{version} {option}");
            assert_eq!(found(true, &on.replace("true", "false")), NOTHING, "{version} {option}");
            assert_eq!(found(false, ""), NOTHING, "{version} {option}");
            let alone = if is_enough { vec![expected] } else { vec![] };
            assert_eq!(found(false, &on), alone, "{version} {option}");
        }
    }
    // `strictTemplates` does not turn this one on.
    let template = "<app-kid [own]=\"name\" fixed=\"a\" [hidden] = \"name\" />";
    let strict = "\"strictTemplates\": true";
    let access = "\"strictInputAccessModifiers\": true";
    let loose = format!("{strict}, {access}, \"strictInputTypes\": false");
    for (options, expected) in [
        (strict, vec![]),
        (access, vec!["2445 own", "2341 hidden"]),
        (&loose, vec!["2445 own", "2540 fixed", "2341 hidden"]),
    ] {
        for version in ["21.2.0", "22.3.0"] {
            let config = config(&format!("\"strictTemplates\": false, {options}").replacen(
                &format!("\"strictTemplates\": false, {strict}"),
                strict,
                1,
            ));
            assert_eq!(
                errors(project(version, &config, template)),
                expected,
                "{version} {options}"
            );
        }
    }
    // One that cannot be set has no other problem.
    let options = format!("{strict}, {access}");
    let template = "<app-kid fixed [num]=\"name\" /><app-kid [fixed]=\"1\" /><app-kid num=\"1\" />";
    let readonly = KID.replace("fixed: string = ''", "fixed: 1 = 1");
    let found = errors(Project::new(&[
        ("node_modules/@angular/core/index.d.ts", DECLARATIONS),
        ("tsconfig.json", &config(&options)),
        ("kid.ts", &readonly),
        ("page.ts", PAGE),
        ("page.html", &format!("/*|*/{template}\n")),
    ]));
    assert_eq!(found, ["2540 fixed", "2345 name", "2540 fixed", "1360 1"]);
    // Since 22.2, only what is `private` in the component itself can be used.
    let template = "<app-kid hidden /><p (click)=\" secret = 'a'\"></p>{{ secret }}";
    assert_eq!(errors(project("22.3.0", &config(&options), template)), ["2341 hidden"]);
    // Without `strictNullInputTypes`, `unknown` is `{}`.
    let options = format!("{strict}, \"strictNullInputTypes\": false");
    let template = "<app-kid [some]=\"data\" [weak]=\"data\" [num]=\"data\" [own]=\"\" />";
    assert_eq!(errors(project("21.2.0", &config(&options), template)), ["2345 data"]);
}

#[test]
fn what_tells_type_parameters() {
    let rows = "import { Component, Directive, EventEmitter, Input, Output } from '@angular/core'
@Component({ selector: 'app-rows', template: '' })
export class Rows<T> {
  @Input() items: T[] = []
  @Output() changed = new EventEmitter<T>()
}
@Component({ selector: 'app-cell', template: '' })
export class Cell<T> {
  @Input() value!: T
  @Output() changed = new EventEmitter<T>()
}
@Directive({ selector: '[appEach]' })
export class Each<T> {
  @Input() appEachOf!: T[]
  @Input() appEachMin = 0
  static ngTemplateContextGuard<T>(each: Each<T>, context: unknown): context is { $implicit: T } { return true }
}
";
    let page = "import { Component } from '@angular/core'
@Component({ templateUrl: './page.html' })
export class Page {
  users = [{ id: 1 }]
  maybe: string | null = null
  text = ''
  num: number | null = null
  take(text: string) {}
}
";
    let core = format!(
        "{DECLARATIONS}export interface WritableSignal<T> extends Signal<T> {{ set(value: T): void }}\n"
    );
    // With `strictTemplates`, and without the option.
    for (option, template, on, off) in [
        (
            "strictInputTypes",
            "<app-rows [items]='users' (changed)='$event.nope' />",
            "2339 nope",
            "",
        ),
        ("strictInputTypes", "<b *appEach='let a of users'>{{ a.nope }}</b>", "2339 nope", ""),
        ("strictInputTypes", "<b *appEach='let a of users; min: text'></b>", "2345 text", ""),
        (
            "strictNullInputTypes",
            "<app-cell [value]='maybe' (changed)='take($event)' />",
            "2345 $event",
            "",
        ),
        (
            "strictNullInputTypes",
            "<app-cell [(value)]='maybe' (changed)='take($event)' />",
            "2345 $event",
            "",
        ),
        // An object or array stays what it is.
        (
            "strictNullInputTypes",
            "<app-rows [items]='[maybe]' (changed)='take($event)' />",
            "2345 $event",
            "2345 $event",
        ),
        ("strictNullInputTypes", "<b *appEach='let a of users; min: num'></b>", "2345 num", ""),
        (
            "strictLiteralTypes",
            "<app-rows [items]='[1]' (changed)='take($event)' />",
            "2345 $event",
            "",
        ),
        (
            "strictLiteralTypes",
            "<app-cell [value]='{ a: 1 }' (changed)='take($event)' />",
            "2345 $event",
            "",
        ),
        ("strictAttributeTypes", "<app-cell value='a' (changed)='$event.nope' />", "2339 nope", ""),
    ] {
        let found = |options: &str| {
            errors(Project::new(&[
                ("node_modules/@angular/core/index.d.ts", &core),
                ("node_modules/@angular/core/package.json", &package("22.3.0")),
                ("tsconfig.json", &config(options)),
                ("rows.ts", rows),
                ("page.ts", page),
                ("page.html", &format!("/*|*/{template}\n")),
            ]))
        };
        assert_eq!(found("\"strictTemplates\": true").join(","), on, "{template}");
        let options = format!("\"strictTemplates\": true, \"{option}\": false");
        assert_eq!(found(&options).join(","), off, "{template} {option}");
    }
}

#[test]
fn versions() {
    let strict = config("\"strictTemplates\": true");
    for (version, config, template, expected) in [
        // `strictTemplates` is the default since 22.
        ("21.2.0", CONFIG, "<app-kid [num]=\"name\" />", vec![]),
        ("22.0.0", CONFIG, "<app-kid [num]=\"name\" />", vec!["2345 name"]),
        // Before 22.1.2, Angular looked for `length` also without a `user`,
        ("21.2.0", &*strict, "{{ user?.name.length }}", vec!["2532 user?.name"]),
        ("22.1.1", &*strict, "{{ user?.name.length }}", vec!["2532 user?.name"]),
        ("22.1.2", &*strict, "{{ user?.name.length }}", vec![]),
        ("22.1.2-rc.0", &*strict, "{{ user?.name.length }}", vec![]),
        ("0.0.0-PLACEHOLDER", CONFIG, "{{ user?.name.length }}{{ [1].nope }}", vec!["2339 nope"]),
        // and before 22, a condition did not say that there is one.
        ("21.2.0", &*strict, "@if (user?.name) { {{ user.id }} }", vec!["2531 user"]),
        ("22.0.0", &*strict, "@if (user?.name) { {{ user.id }} }", vec![]),
        ("22.0.0", &*strict, "{{ box?.run(1).length }}", vec!["2532 box?.run(1)"]),
        ("22.1.2", &*strict, "{{ box?.run(1).length }}", vec![]),
        ("21.2.0", &*strict, "{{ user\n  ?.name\n  ?.nope }}", vec!["2339 nope"]),
        ("21.2.0", &*strict, "{{ box?.run(1) }}{{ box?.run('a') }}", vec!["2345 'a'"]),
        ("22.0.0", &*strict, "{{ box?.run(1) }}{{ box?.run('a') }}", vec!["2345 'a'"]),
    ] {
        assert_eq!(errors(project(version, config, template)), expected, "{version} {template}");
    }
}

#[test]
fn options_of_extended_configurations() {
    let loose =
        "{\"angularCompilerOptions\": { \"strictTemplates\": true, \"strictInputTypes\": false }}";
    let strict = "{\"angularCompilerOptions\": { \"strictInputTypes\": true }}";
    // The later file wins over the earlier, and the project over both.
    for (bases, own, expected) in [
        ("[\"./loose.json\", \"./strict\"]", "", vec!["2345 name"]),
        ("[\"./strict.json\", \"./loose\"]", "", vec![]),
        ("\"./loose.json\"", "\"strictInputTypes\": true", vec!["2345 name"]),
        ("\"base/tsconfig.json\"", "", vec![]),
        ("\"base/tsconfig.json\"", "\"strictInputTypes\": true", vec!["2345 name"]),
        // One on another host is not read.
        ("\"//base\"", "\"strictTemplates\": true", vec!["2345 name"]),
        ("[\"//base/tsconfig.json\", \"./strict\"]", "", vec!["2345 name"]),
    ] {
        let config = config(own).replacen('{', &format!("{{\"extends\": {bases}, "), 1);
        let project = Project::new(&[
            ("node_modules/@angular/core/index.d.ts", DECLARATIONS),
            ("node_modules/base/tsconfig.json", loose),
            ("loose.json", loose),
            ("strict.json", strict),
            ("tsconfig.json", &config),
            ("kid.ts", KID),
            ("page.ts", PAGE),
            ("page.html", "/*|*/<app-kid [num]=\"name\" />\n"),
        ]);
        assert_eq!(errors(project), expected, "{config}");
    }
}

#[test]
fn a_deprecated_input_has_one_hint() {
    let kid = KID.replace("  @Input() num", "  /** @deprecated */\n  @Input() num");
    for access in [false, true] {
        let options =
            format!("\"strictTemplates\": true, \"strictInputAccessModifiers\": {access}");
        let project = Project::new(&[
            ("node_modules/@angular/core/index.d.ts", DECLARATIONS),
            ("tsconfig.json", &config(&options)),
            ("kid.ts", &kid),
            ("page.ts", PAGE),
            ("page.html", "/*|*/<app-kid [num]=\"1\" />\n"),
        ]);
        let report: lsproto::RelatedFullDocumentDiagnosticReport =
            project.typed(Method::TEXT_DOCUMENT_DIAGNOSTIC, "");
        let found: Vec<&str> = report.items.iter().map(|item| project.marked(item.range)).collect();
        assert_eq!(found, ["num"], "{access}");
        project.close();
    }
}

#[test]
fn options_over_lines_with_comments() {
    let options = "
    // \"strictTemplates\": false,
    \"strictTemplates\":
      /* since 9 */
      true, \"strictInputTypes\"
      : true,
  ";
    assert_eq!(
        errors(project("21.2.0", &config(options), "<app-kid [num]=\"name\" />")),
        ["2345 name"]
    );
}

/// Files that extend packages of the same name, each its own.
#[test]
fn extended_packages_of_one_name() {
    let policy = |is_strict: bool| {
        format!("{{\"angularCompilerOptions\": {{ \"strictTemplates\": {is_strict} }}}}")
    };
    let nearest = Project::new(&[
        ("node_modules/@angular/core/index.d.ts", DECLARATIONS),
        ("node_modules/policy/tsconfig.json", &policy(true)),
        ("ui/node_modules/policy/tsconfig.json", &policy(false)),
        ("ui/base.json", "{\"extends\": \"policy/tsconfig.json\"}"),
        ("ui-kit/base.json", "{\"extends\": \"policy/tsconfig.json\"}"),
        (
            "tsconfig.json",
            &CONFIG.replacen(
                '{',
                "{\"extends\": [\"./ui/base.json\", \"./ui-kit/base.json\"], ",
                1,
            ),
        ),
        ("kid.ts", KID),
        ("page.ts", PAGE),
        ("page.html", "/*|*/<app-kid [num]=\"name\" />\n"),
    ]);
    assert_eq!(errors(nearest), ["2345 name"]);
    for is_strict in [true, false] {
        let config =
            CONFIG.replacen('{', "{\"extends\": [\"./a/base.json\", \"./b/base.json\"], ", 1);
        let project = Project::new(&[
            ("node_modules/@angular/core/index.d.ts", DECLARATIONS),
            ("a/node_modules/policy/tsconfig.json", &policy(!is_strict)),
            ("b/node_modules/policy/tsconfig.json", &policy(is_strict)),
            ("a/base.json", "{\"extends\": \"policy/tsconfig.json\"}"),
            ("b/base.json", "{\"extends\": \"policy/tsconfig.json\"}"),
            ("tsconfig.json", &config),
            ("kid.ts", KID),
            ("page.ts", PAGE),
            ("page.html", "/*|*/<app-kid [num]=\"name\" />\n"),
        ]);
        let expected = if is_strict { vec!["2345 name"] } else { vec![] };
        assert_eq!(errors(project), expected);
    }
}

#[test]
fn extended_packages_that_name_their_file() {
    let strict = "{\"angularCompilerOptions\": { \"strictTemplates\": true }}";
    for (name, package) in [
        ("policy", "{\"tsconfig\": \"./configs/strict.json\"}"),
        ("policy/strict", "{\"exports\": {\"./strict\": \"./configs/strict.json\"}}"),
    ] {
        let extends = format!("{{\"extends\": \"{name}\", ");
        let project = Project::new(&[
            ("node_modules/@angular/core/index.d.ts", DECLARATIONS),
            ("node_modules/policy/package.json", package),
            ("node_modules/policy/configs/strict.json", strict),
            ("tsconfig.json", &CONFIG.replacen('{', &extends, 1)),
            ("kid.ts", KID),
            ("page.ts", PAGE),
            ("page.html", "/*|*/<app-kid [num]=\"name\" />\n"),
        ]);
        assert_eq!(errors(project), ["2345 name"], "{name}");
    }
}

#[test]
fn unfinished_options() {
    for options in [
        "strictTempl",
        "\"strictTemplates\"",
        "\"strictTemplates\":",
        "[a]: true",
        "...a",
        "a() {}",
        "1: true",
    ] {
        let project = project("21.2.0", &config(options), "{{ name.nope }}");
        assert_eq!(current_errors(&project), ["2339 nope"], "{options}");
        project.close();
    }
}

/// A file has the options of its own project, also if another one refers to that.
/// Each component is checked with the options of its own project, whichever project refers to it.
#[test]
fn referenced_projects() {
    let template = "/*|*/<app-kid [num]=\"name\" />";
    let inline = PAGE.replace("templateUrl: './page.html'", &format!("template: `{template}`"));
    // A template of its own file is found in the project of the nearest `tsconfig.json`.
    for (is_strict, name, page) in [
        (true, "tsconfig.json", PAGE),
        (false, "tsconfig.json", PAGE),
        (true, "tsconfig.lib.json", &inline),
        (false, "tsconfig.lib.json", &inline),
    ] {
        let lib = config(&format!("\"strictTemplates\": {is_strict}")).replacen(
            "\"compilerOptions\":{",
            "\"compilerOptions\":{\"composite\":true,",
            1,
        );
        let references = format!(
            "{{\"files\": [\"app.ts\"], \"references\": [{{\"path\": \"./lib/{name}\"}}], "
        );
        let app = config(&format!("\"strictTemplates\": {}", !is_strict));
        let lib_name = format!("lib/{name}");
        let app = app.replacen('{', &references, 1);
        let mut files = vec![
            ("node_modules/@angular/core/index.d.ts", DECLARATIONS),
            ("tsconfig.json", &app),
            ("app.ts", "import { Page } from './lib/page'\nexport const page = Page\n"),
            (&lib_name, &lib),
            ("lib/kid.ts", KID),
            ("lib/page.ts", page),
        ];
        if page == PAGE {
            files.push(("lib/page.html", template));
        }
        let expected = if is_strict { vec!["2345 name"] } else { vec![] };
        assert_eq!(errors(Project::new(&files)), expected, "{name}");
    }
}

/// The version decides without a configuration file, too.
#[test]
fn no_configuration() {
    let template = "/*|*/{{ nope }}@if (user) { {{ user.nope }} }<app-kid [num]=\"name\" />";
    let page = PAGE.replace("templateUrl: './page.html'", &format!("template: `{template}`"));
    for (version, expected) in
        [("21.2.0", vec!["2339 nope"]), ("22.0.0", vec!["2339 nope", "2339 nope", "2345 name"])]
    {
        let project = Project::new(&[
            ("node_modules/@angular/core/index.d.ts", DECLARATIONS),
            ("node_modules/@angular/core/package.json", &package(version)),
            ("tsconfig.json", CONFIG),
            ("kid.ts", KID),
            ("page.ts", &page),
        ]);
        project.change_on_disk("tsconfig.json", None);
        assert_eq!(current_errors(&project), expected, "{version}");
        project.close();
    }
}

#[test]
fn a_change_of_the_configuration_or_of_angular() {
    let template = "<app-kid [num]=\"name\" />";
    let inline =
        PAGE.replace("templateUrl: './page.html'", &format!("template: `/*|*/{template}`"));
    let external = || project("21.2.0", CONFIG, template);
    let internal = || {
        Project::new(&[
            ("node_modules/@angular/core/index.d.ts", DECLARATIONS),
            ("node_modules/@angular/core/package.json", &package("21.2.0")),
            ("tsconfig.json", CONFIG),
            ("kid.ts", KID),
            ("page.ts", &inline),
        ])
    };
    for project in [external(), internal()] {
        assert_eq!(current_errors(&project), NOTHING);
        project.change_on_disk("tsconfig.json", Some(&config("\"strictTemplates\": true")));
        assert_eq!(current_errors(&project), ["2345 name"]);
        project.change_on_disk("tsconfig.json", Some(CONFIG));
        assert_eq!(current_errors(&project), NOTHING);
        project.change_on_disk("node_modules/@angular/core/package.json", Some(&package("22.0.0")));
        assert_eq!(current_errors(&project), ["2345 name"]);
        project.close();
    }
}

/// Classes that the file does not export follow the options, too, and so do those in functions.
#[test]
fn classes_that_are_not_exported() {
    let source = "class Kid {
  @Input() num = 1
  @Input() readonly fixed: string = ''
  @Output() picked = new EventEmitter<{ id: number }>()
}
@Component({ selector: 'app-host', template: `/*|*/TEMPLATE` })
class Host<T extends { id: number }> { item!: T; name = 'a'; maybe: number | null = null }
";
    let source = format!("@Component({{ selector: 'app-kid', template: '' }})\n{source}");
    let import = "import { Component, EventEmitter, Input, Output } from '@angular/core'\n";
    let decorators = |config: String| {
        config.replacen("\"strict\"", "\"experimentalDecorators\": true, \"strict\"", 1)
    };
    let in_function = format!("{import}function test() {{\n{source}}}\n");
    for (option, template, expected) in [
        ("strictInputTypes", "<app-kid [num]='name' />", "2345 name"),
        ("strictNullInputTypes", "<app-kid [num]='maybe' />", "2345 maybe"),
        ("strictAttributeTypes", "<app-kid num='a' />", "1360 a"),
        ("strictOutputEventTypes", "<app-kid (picked)='$event.nope' />", "2339 nope"),
        ("strictContextGenerics", "{{ item.nope }}", "2339 nope"),
        ("strictLiteralTypes", "{{ [1].nope }}", "2339 nope"),
        ("strictInputAccessModifiers", "<app-kid [fixed]='name' />", "2540 fixed"),
    ] {
        for source in [&format!("{import}{source}"), &in_function] {
            for is_on in [true, false] {
                let options = format!("\"strictTemplates\": true, \"{option}\": {is_on}");
                let found = errors(Project::new(&[
                    ("node_modules/@angular/core/index.d.ts", DECLARATIONS),
                    ("tsconfig.json", &decorators(config(&options))),
                    ("host.spec.ts", &source.replace("TEMPLATE", template)),
                ]));
                let expected = if is_on { vec![expected] } else { vec![] };
                assert_eq!(found, expected, "{option} {is_on} {source}");
            }
        }
    }
}

/// The parser takes `any ? (+` for a part of the type.
#[test]
fn a_sign_before_a_question_mark() {
    for version in ["20.3.0", "21.2.0", "22.3.0"] {
        let project = project_at(
            version,
            &config("\"strictTemplates\": true"),
            "{{ (+name)?.toFixed(2) }}/*|*/",
        );
        assert_eq!(current_errors(&project), NOTHING, "{version}");
        project.close();
    }
}

/// The names that completion gives, without the keywords and globals of a place that is not after a `.`.
fn completed(project: &Project) -> Vec<String> {
    let response: lsproto::CompletionResponse = project.typed(Method::TEXT_DOCUMENT_COMPLETION, "");
    let items = response.list.map(|list| list.items).or(response.items).unwrap_or_default();
    items.into_iter().map(|item| item.label.trim_end_matches('?').to_string()).collect()
}

/// `?.` is something else in the code that is checked, which the cursor after it has nothing to do with.
#[test]
fn completion_after_a_question_mark() {
    for (version, options) in [
        ("21.2.0", "\"strictTemplates\": false"),
        ("21.2.0", "\"fullTemplateTypeCheck\": true"),
        ("21.2.0", "\"strictTemplates\": true"),
        ("22.3.0", "\"strictTemplates\": false"),
        ("22.3.0", "\"strictTemplates\": true"),
    ] {
        for template in [
            "{{ user?./*|*/ }}",
            "{{ user?./*|*/}}",
            "{{ user?./*|*/name }}",
            "{{ user?.na/*|*/ }}",
            "{{ user?./*|*/ | json }}",
            "{{ user\n  ?./*|*/name }}",
            "<app-kid [num]=\"user?./*|*/\" />",
            "<p (click)=\"user?./*|*/\"></p>",
            "<p *ngIf=\"user?./*|*/\"></p>",
            "@if (user?./*|*/) {}",
        ] {
            let project = project_at(version, &config(options), template);
            assert_eq!(completed(&project), ["id", "name"], "{version} {options} {template}");
            if template.starts_with("{{ user?./*|*/}}") {
                assert_eq!(current_errors(&project), ["1003 "], "{version} {options}");
            }
            project.close();
        }
    }
}

const LOOSE: [(&str, &str); 4] = [
    ("21.2.0", "\"strictTemplates\": false"),
    ("21.2.0", "\"fullTemplateTypeCheck\": true"),
    ("21.2.0", "\"strictTemplates\": false, \"strictDomEventTypes\": true"),
    ("22.3.0", "\"strictTemplates\": false"),
];

/// Angular gives all of these the type `any`, which is right for the problems and of no use for the rest.
#[test]
fn the_cursor_where_angular_has_any() {
    for (version, options) in LOOSE {
        for template in [
            "{{ user?./*|*/name }}",
            "{{ user?.name/*|*/ }}",
            "{{ (user ?? user)?./*|*/name }}",
            "{{ [user!][0]./*|*/name }}",
            "{{ [user]?.[0]?./*|*/name }}",
            "{{ { a: user }.a?./*|*/name }}",
            "{{ (user | own: 1)./*|*/name }}",
            "{{ (user | own: user?.id!)?./*|*/name | json }}",
            "{{ user!./*|*/name }}",
            "<app-kid (picked)=\"$event./*|*/name\" />",
            "<app-kid (picked)=\"$event?./*|*/name\" />",
            "<app-kid [num]=\"[user][0]?./*|*/name\" />",
            "<ng-container *ngIf=\"user as u\">{{ u./*|*/name }}</ng-container>",
            "@if ([user!]; as all) { {{ all[0]./*|*/name }} }",
            "@let one = [user!][0]; {{ one./*|*/name }}",
            "@for (one of users || []; track one) { {{ one./*|*/name }} }",
            "@for (one of users ?? []; track one./*|*/name) { }",
            "<p *ngFor=\"let one of users || []\">{{ one./*|*/name }}</p>",
        ] {
            let label = format!("{version} {options} {template}");
            let project = project_at(version, &config(options), template);
            assert_eq!(completed(&project), ["id", "name"], "{label}");
            let definition: lsproto::DefinitionResponse =
                project.typed(Method::TEXT_DOCUMENT_DEFINITION, "");
            let found = definition.locations.or(definition.location.map(|location| vec![location]));
            assert_eq!(project.show(found), ["kid.ts:2:name"], "{label}");
            let references: lsproto::ReferencesResponse = project.typed(
                Method::TEXT_DOCUMENT_REFERENCES,
                r#","context":{"includeDeclaration":true}"#,
            );
            let found = project.show(references.locations);
            assert_eq!(found, ["kid.ts:2:name", "page.html:1:name"], "{label}");
            // The `?.` stays what it is.
            let edit: lsproto::WorkspaceEdit =
                project.typed(Method::TEXT_DOCUMENT_RENAME, r#","newName":"title""#);
            let renamed = template.replace("/*|*/", "").replace("name", "title") + "\n";
            let expected = [
                ("kid.ts".to_string(), KID.replace("name: string }", "title: string }")),
                ("page.html".to_string(), renamed),
            ];
            assert_eq!(project.apply(edit), expected, "{label}");
            project.close();
        }
        let project =
            project_at(version, &config(options), "<app-kid [whole]=\"{ /*|*/size: 1 }\" />");
        assert_eq!(completed(&project)[..2], ["size", "other"], "{version} {options}");
        project.close();
        for template in
            ["<input #field>{{ field.val/*|*/ }}", "<input (keyup)=\"$event.target.val/*|*/\">"]
        {
            // With the option the type is that of Angular, which knows the element since 20.2.
            if options.contains("strictDomEventTypes") && template.contains("$event") {
                continue;
            }
            let project = project_at(version, &config(options), template);
            let found = completed(&project);
            assert!(found.contains(&"value".to_string()), "{version} {options} {template}");
            project.close();
        }
        for (template, expected) in [
            ("{{ box?.run?.(/*|*/) }}", "(value: number): string"),
            ("{{ box?.run?.(1/*|*/)?.length }}", "(value: number): string"),
            ("{{ user | own: /*|*/1 }}", "(value: User | null, size: number): User"),
            // In the `?.`, which is something else in the code, the cursor is still in the call around it.
            ("{{ box!.run!(user?/*|*/.id!) }}", "(value: number): string"),
        ] {
            let project = project_at(version, &config(options), template);
            let help: lsproto::SignatureHelpResponse =
                project.typed(Method::TEXT_DOCUMENT_SIGNATURE_HELP, "");
            let signatures = help.signature_help.map_or_default(|help| help.signatures);
            let labels: Vec<&str> = signatures.iter().map(|one| one.label.as_str()).collect();
            assert_eq!(labels, [expected], "{version} {options} {template}");
            project.close();
        }
    }
}

/// Templates in the decorator are translated along with their file. An edit there leaves the `?.` as it is, too.
/// The name of a parameter is before an argument, also one that is something else in the code.
#[test]
fn hints_where_angular_has_any() {
    for (version, options) in LOOSE {
        for (template, expected) in [
            ("{{ box?.run?.(1) }}", "{{ box?.run?.(‹value:›1) }}"),
            ("{{ [box][0]!.run!(1) }}", "{{ [box][0]!.run!(‹value:›1) }}"),
            ("{{ user | own: 1 }}", "{{ user | own: ‹size:›1 }}"),
            ("<app-kid (picked)=\"box!.run!($event)\" />", "=\"box!.run!(‹value:›$event)\" />"),
            ("<app-kid [num]=\"1\" />", "<app-kid [num]=\"1\" />"),
        ] {
            let project = project_at(version, &config(options), &format!("/*|*/{template}"));
            let mut found = project.with_hints();
            // The server gives one for each part of the call.
            while found.contains("›‹") {
                let (start, end) = (found.find('‹').unwrap(), found.find("›‹").unwrap());
                found.replace_range(start..end + '›'.len_utf8(), "");
            }
            assert!(found.contains(expected), "{version} {options} {found}");
            project.close();
        }
    }
}

#[test]
fn edits_in_templates_of_decorators() {
    for (version, options) in LOOSE {
        let page = "import { Component } from '@angular/core'
import type { User } from './kid'
@Component({ template: `{{ user?.name }}{{ [user][0]?./*|*/name }}{{ user?.nmae }}` })
export class Page<T> {
  item!: T
  user: User | null = null
}
";
        let project = Project::new(&[
            ("node_modules/@angular/core/index.d.ts", DECLARATIONS),
            ("node_modules/@angular/core/package.json", &package(version)),
            ("tsconfig.json", &config(options)),
            ("kid.ts", KID),
            ("page.ts", page),
        ]);
        assert_eq!(completed(&project), ["id", "name"], "{version} {options}");
        assert_eq!(current_errors(&project), ["2339 nmae"], "{version} {options}");
        let edit: lsproto::WorkspaceEdit =
            project.typed(Method::TEXT_DOCUMENT_RENAME, r#","newName":"title""#);
        let expected = [
            ("kid.ts".to_string(), KID.replace("name: string }", "title: string }")),
            ("page.ts".to_string(), page.replace("/*|*/", "").replace("?.name", "?.title")),
        ];
        assert_eq!(project.apply(edit), expected, "{version} {options}");
        // The actions are those of the script around it.
        let template = &page[page.find('`').unwrap()..=page.rfind('`').unwrap()];
        for kind in ["quickfix", "refactor"] {
            for action in project.code_actions(kind, "[]") {
                for (_, text) in project.apply(action.edit.expect("it has no edit")) {
                    assert!(text.contains(&template.replace("/*|*/", "")), "{}", action.title);
                }
            }
        }
        project.close();
    }
}

/// What is looked for is what is edited, also if the arguments with the type `any` choose another overload. A mistake in
/// the syntax is shown once.
#[test]
fn types_for_the_cursor_change_nothing_else() {
    let script = "import { Component } from '@angular/core'
interface One { label: string }
interface Two { label: string }
@Component({ templateUrl: './page.html' })
export class Page {
  pick!: { (value: string): One; (value: number): Two }
}
";
    for (version, options) in LOOSE {
        let files = |page: &str, template: &str| {
            Project::new(&[
                ("node_modules/@angular/core/index.d.ts", DECLARATIONS),
                ("node_modules/@angular/core/package.json", &package(version)),
                ("tsconfig.json", &config(options)),
                ("kid.ts", KID),
                ("page.ts", page),
                ("page.html", template),
            ])
        };
        for interface in ["One", "Two"] {
            let start = format!("interface {interface} {{ ");
            let script = script.replace(&start, &format!("{start}/*|*/"));
            let project = files(&script, "{{ pick([1][0]).label }}");
            let references: lsproto::ReferencesResponse = project.typed(
                Method::TEXT_DOCUMENT_REFERENCES,
                r#","context":{"includeDeclaration":false}"#,
            );
            let is_found = !project.show(references.locations).is_empty();
            let edit: lsproto::WorkspaceEdit =
                project.typed(Method::TEXT_DOCUMENT_RENAME, r#","newName":"title""#);
            let is_edited = project.apply(edit).iter().any(|(name, _)| name == "page.html");
            assert_eq!(is_found, is_edited, "{version} {options} {interface}");
            project.close();
        }
        for (template, expected) in [
            ("<app-kid [num]=\"1 + * 2\" />", vec!["1109 *"]),
            // What is known in the block is what Angular's code says.
            ("@if (user && box?.run) { {{ user.id }} }", vec![]),
            ("{{ (name ?? [1]).nope }}", vec!["2339 nope"]),
            ("@let run = box?.run; {{ +run }}", vec![]),
            ("{{ box?.run?.(...[1, 2]) }}{{ user?.greet(name) }}", vec!["2339 greet"]),
            ("{{ user?.name[name] }}", vec![]),
            // Where the cursor needs no variable, what the checker knows is what counts.
            ("{{ (all || [])[0].nope }}", vec!["2339 nope"]),
            // `[]` has a type with it, too, and what is in the block is checked.
            (
                "@for (one of users || []; track one) { {{ one.nope }} }",
                if options.contains("full") { vec!["2339 nope"] } else { vec![] },
            ),
            // Pipes are checked with `fullTemplateTypeCheck`.
            (
                "{{ { id: name } | own: 1 }}",
                if options.contains("full") { vec!["2322 id"] } else { vec![] },
            ),
        ] {
            let project = files(PAGE, &format!("/*|*/{template}"));
            assert_eq!(current_errors(&project), expected, "{version} {options} {template}");
            project.close();
        }
        let project = files(PAGE, "@let /*|*/one = [1]; {{ { one }.one[0] }}");
        let edit: lsproto::WorkspaceEdit =
            project.typed(Method::TEXT_DOCUMENT_RENAME, r#","newName":"two""#);
        let expected = "@let two = [1]; {{ { one: two }.one[0] }}".to_string();
        assert_eq!(project.apply(edit), [("page.html".to_string(), expected)], "{version}");
        project.close();
    }
}

#[test]
fn the_cursor_in_classes_that_are_not_exported() {
    let import = "import { Component, EventEmitter, Input, Output } from '@angular/core'\n";
    let source = "interface User { id: number; name: string }
@Component({ selector: 'app-kid', template: '' })
class Kid { @Input() num = 1; @Output() picked = new EventEmitter<User>() }
@Component({ selector: 'app-host', template: `TEMPLATE` })
class Host { user: User | null = null }
";
    let in_function = format!("{import}function test() {{\n{source}}}\n");
    for (version, options) in LOOSE {
        for template in [
            "{{ user?./*|*/name }}",
            "{{ [user!][0]./*|*/name }}",
            "<app-kid (picked)='$event./*|*/name' />",
            "@if ([user!]; as all) { {{ all[0]./*|*/name }} }",
            "<ng-container *ngIf='user as u'>{{ u./*|*/name }}</ng-container>",
        ] {
            for source in [&format!("{import}{source}"), &in_function] {
                let project = Project::new(&[
                    ("node_modules/@angular/core/index.d.ts", DECLARATIONS),
                    ("node_modules/@angular/core/package.json", &package(version)),
                    ("tsconfig.json", &config(options)),
                    ("host.spec.ts", &source.replace("TEMPLATE", template)),
                ]);
                assert_eq!(completed(&project), ["id", "name"], "{version} {options} {template}");
                project.close();
            }
        }
    }
}
