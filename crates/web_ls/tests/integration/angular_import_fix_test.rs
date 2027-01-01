//! The fixes for names in templates that the component does not import. Each is applied, and the result has no such problem.

use tsrs_lsproto::{self as lsproto, Json, Method};

use crate::harness::Project;
use crate::vue_test::CONFIG;

const CORE: &str = "
export declare function Component(options: any): (target: any) => any
export declare function Directive(options?: any): (target: any) => any
export declare function NgModule(options: any): (target: any) => any
export declare function Pipe(options: any): (target: any) => any
export declare function Input(options?: any): (target: any, key: string) => void
export declare function forwardRef(type: () => any): any
export declare class TemplateRef<T> { a: T }
export declare const linkedSignal: any
";

/// Like packages are built: the files share classes under names of one letter, which mean something else in each.
const KIT: &str = "import * as i1 from './chunk.js'
import * as i2 from './other.js'
import * as i0 from '@angular/core'
declare class KitTipModule { static ɵmod: i0.ɵɵNgModuleDeclaration<KitTipModule, never, [typeof i1.K], [typeof i1.K]>; }
declare class ɵShared { static ɵmod: i0.ɵɵNgModuleDeclaration<ɵShared, never, never, [typeof i2.K]>; }
declare class KitFormModule { static ɵmod: i0.ɵɵNgModuleDeclaration<KitFormModule, never, never, [typeof ɵShared]>; }
export { KitTipModule, KitFormModule, ɵShared }
export { K as KitTip } from './chunk.js'
export { K as KitForm, D as KitDot } from './other.js'
";
const KIT_CHUNK: &str = "import * as i0 from '@angular/core'
declare class KitTip { kitTip: string; static ɵdir: i0.ɵɵDirectiveDeclaration<KitTip, \"[kitTip]\", never, { \"kitTip\": { \"alias\": \"kitTip\"; \"required\": false; }; }, {}, never, never, true, never>; }
export { KitTip as K }
";
const KIT_OTHER: &str = "import * as i0 from '@angular/core'
declare class KitForm { kitForm: string; static ɵdir: i0.ɵɵDirectiveDeclaration<KitForm, \"[kitForm]\", never, { \"kitForm\": { \"alias\": \"kitForm\"; \"required\": false; }; }, {}, never, never, false, never>; }
declare class KitDot { static ɵcmp: i0.ɵɵComponentDeclaration<KitDot, \"kit-dot\", never, {}, {}, never, never, true, never>; }
export { KitForm as K, KitDot as D }
";

const PARTS: &str =
    "import { Component, Directive, Input, NgModule, Pipe, TemplateRef } from '@angular/core'
@Component({ selector: 'app-card', template: '' })
export class Card { @Input() title = '' }
@Directive({ selector: '[appMark]' })
export class Mark { @Input() appMark = '' }
@Directive({ selector: '[appLater]' })
export class Later { @Input() appLater = 1; constructor(template: TemplateRef<any>) {} }
@Pipe({ name: 'shout' })
export class ShoutPipe { transform(value: string): string { return value } }
@Component({ selector: 'app-old', template: '', standalone: false })
export class Old {}
@Component({ selector: 'app-lost', template: '', standalone: false })
export class Lost {}
@NgModule({ declarations: [Old, Lost], exports: [Old] })
export class OldModule {}
";

const BASE: [(&str, &str); 9] = [
    ("package.json", r#"{"dependencies":{"@angular/core":"21","kit":"1"}}"#),
    (
        "node_modules/@angular/core/package.json",
        r#"{"name":"@angular/core","version":"21.0.0","types":"index.d.ts"}"#,
    ),
    ("node_modules/@angular/core/index.d.ts", CORE),
    (
        "node_modules/kit/package.json",
        r#"{"name":"kit","version":"1.0.0","types":"index.d.ts","peerDependencies":{"@angular/core":"21"}}"#,
    ),
    ("node_modules/kit/index.d.ts", KIT),
    ("node_modules/kit/chunk.d.ts", KIT_CHUNK),
    ("node_modules/kit/other.d.ts", KIT_OTHER),
    ("parts/parts.ts", PARTS),
    (
        "parts/dot.ts",
        "import { Component } from '@angular/core'\n@Component({ selector: 'app-dot', template: '' })\nexport default class Dot {}\n",
    ),
];

type Files = Vec<(String, String)>;

/// The project with these files, which replace those of `BASE`.
fn files(own: &[(&str, &str)]) -> Files {
    let config =
        CONFIG.replacen('{', "{\"angularCompilerOptions\": { \"strictTemplates\": true }, ", 1);
    let mut all = own.to_vec();
    for file in BASE.iter().chain(&[("tsconfig.json", &*config)]) {
        if !own.iter().any(|(name, _)| *name == file.0) {
            all.push(*file);
        }
    }
    all.iter().map(|(name, text)| ((*name).to_string(), (*text).to_string())).collect()
}

fn open(files: &Files) -> Project {
    let files: Vec<_> = files.iter().map(|(name, text)| (&**name, &**text)).collect();
    Project::new(&files)
}

/// The problems with names that are not in the scope.
fn unknown(project: &Project) -> Vec<lsproto::Diagnostic> {
    let report: lsproto::RelatedFullDocumentDiagnosticReport =
        project.typed(Method::TEXT_DOCUMENT_DIAGNOSTIC, "");
    let code = |own: &lsproto::Diagnostic| own.code.as_ref()?.integer;
    let is_unknown = |own: &lsproto::Diagnostic| matches!(code(own), Some(8001 | 8002 | 8004));
    report.items.into_iter().filter(is_unknown).collect()
}

fn fixes(project: &Project) -> Vec<lsproto::CodeAction> {
    let diagnostics = tsrs_core::json::marshal(&unknown(project).to_json()).unwrap();
    let mut actions = project.code_actions("quickfix", &diagnostics);
    actions.retain(|action| action.title.starts_with("Import "));
    actions
}

fn titles(own: &[(&str, &str)]) -> Vec<String> {
    let project = open(&files(own));
    let titles = fixes(&project).into_iter().map(|action| action.title).collect();
    project.close();
    titles
}

/// Applies the fix with the title. The edited file, after a check that nothing is unknown in the result.
fn fixed(own: &[(&str, &str)], title: &str) -> String {
    let mut files = files(own);
    let project = open(&files);
    let actions = fixes(&project);
    let titles: Vec<_> = actions.iter().map(|action| action.title.clone()).collect();
    let action = actions.into_iter().find(|action| action.title == title);
    let action = action.unwrap_or_else(|| panic!("no '{title}' in {titles:?}"));
    let (path, text) = project.apply(action.edit.unwrap()).pop().unwrap();
    project.close();
    let edited = files.iter_mut().find(|(name, _)| *name == path).unwrap();
    // The marker is in the template, which can be in this file.
    edited.1.clone_from(&text);
    if !files.iter().any(|(_, text)| text.contains("/*|*/")) {
        let edited = files.iter_mut().find(|(name, _)| *name == path).unwrap();
        edited.1.push_str("/*|*/");
    }
    let project = open(&files);
    let left: Vec<_> = unknown(&project).into_iter().map(|own| own.message.string).collect();
    project.close();
    assert_eq!(left, Vec::<Option<String>>::new(), "{title}\n{text}");
    // Nor does TypeScript have anything against the script.
    for (_, text) in &mut files {
        *text = text.replace("/*|*/", "");
    }
    files.iter_mut().find(|(name, _)| *name == path).unwrap().1.push_str("/*|*/");
    let project = open(&files);
    let report: lsproto::RelatedFullDocumentDiagnosticReport =
        project.typed(Method::TEXT_DOCUMENT_DIAGNOSTIC, "");
    project.close();
    let is_error =
        |own: &lsproto::Diagnostic| own.severity == Some(lsproto::DiagnosticSeverity::ERROR);
    let left: Vec<_> =
        report.items.into_iter().filter(is_error).map(|own| own.message.string).collect();
    assert_eq!(left, Vec::<Option<String>>::new(), "{title}\n{text}");
    text
}

/// A component with a template file. The text goes between the other properties and the end of the object.
fn page(imports: &str, options: &str) -> String {
    format!(
        "import {{ Component }} from '@angular/core';
{imports}
@Component({{
  selector: 'app-page',
  templateUrl: './page.html',{options}
}})
export class Page {{ text = '' }}
"
    )
}

#[test]
fn kinds_of_names() {
    let page = page("", "");
    for (template, title) in [
        ("<app-card/*|*/ />", "Import Card from './parts/parts' on Page"),
        // Both problems have the fix.
        ("<app-card/*|*/ [title]=\"text\" />", "Import Card from './parts/parts' on Page"),
        ("<p [appMark/*|*/]=\"text\"></p>", "Import Mark from './parts/parts' on Page"),
        ("<p>{{ text | shout/*|*/ }}</p>", "Import ShoutPipe from './parts/parts' on Page"),
        ("<p [kitTip/*|*/]=\"text\"></p>", "Import KitTip from 'kit' on Page"),
        ("<p [kitTip/*|*/]=\"text\"></p>", "Import KitTipModule from 'kit' on Page"),
        ("<kit-dot/*|*/ />", "Import KitDot from 'kit' on Page"),
        // Only modules have these, for the second one through a module that is not for others.
        ("<app-old/*|*/ />", "Import OldModule from './parts/parts' on Page"),
        ("<p [kitForm/*|*/]=\"text\"></p>", "Import KitFormModule from 'kit' on Page"),
        ("<app-dot/*|*/ />", "Import Dot from './parts/dot' on Page"),
    ] {
        let own = [("page.ts", &*page), ("page.html", template)];
        let text = fixed(&own, title);
        let class = title.split(' ').nth(1).unwrap();
        assert!(text.contains(&format!("  imports: [{class}],\n")), "{text}");
        let name = if class == "Dot" { "import Dot from" } else { "import { " };
        assert!(text.contains(name), "{text}");
    }
}

#[test]
fn structural_directives() {
    let own = |page: &str| {
        let own = [("page.ts", page), ("page.html", "<p *appLater/*|*/=\"1\"></p>")];
        titles(&own)
    };
    assert_eq!(own(&page("", "")), ["Import Later from './parts/parts' on Page"]);
    let used = page("import { Later } from './parts/parts'", "\n  imports: [Later],");
    assert_eq!(own(&used), Vec::<String>::new());
}

#[test]
fn no_fix() {
    let page = page("", "");
    for template in [
        "<app-nothing/*|*/ />",
        "<p [title/*|*/]=\"text\"></p>",
        "<p [tone/*|*/]=\"text\"></p>",
        // Not for this element, and in no module that has it for others.
        "<p [title2/*|*/]=\"text\"></p>",
        "<app-lost/*|*/ />",
    ] {
        let own = [("page.ts", &*page), ("page.html", template)];
        assert_eq!(titles(&own), Vec::<String>::new(), "{template}");
    }
}

/// The places where the item goes, and the forms of a list that is written elsewhere.
#[test]
fn lists() {
    let import = "import { Mark, ShoutPipe } from './parts/parts';";
    let title = "Import Card from './parts/parts' on Page";
    for (options, expected) in [
        ("", "@Component({\n  imports: [Card],\n  selector: 'app-page',"),
        ("\n  imports: [],", "imports: [Card],"),
        ("\n  imports: [Mark],", "imports: [Mark, Card],"),
        ("\n  imports: [Mark,],", "imports: [Mark, Card,],"),
        ("\n  imports: [...[Mark]],", "imports: [...[Mark], Card],"),
        ("\n  imports: [\n    Mark,\n  ]", "imports: [\n    Mark,\n    Card,\n  ]"),
        (
            "\n  imports: [\n    Mark, // it's [\n    ShoutPipe // why\n  ]",
            "    ShoutPipe,\n    Card // why\n  ]",
        ),
        ("\n  imports: [Mark] as const,", "imports: [Mark, Card] as const,"),
        ("\n  /* imports: [ */ imports: [Mark],", "imports: [Mark, Card],"),
    ] {
        let page = page(import, options);
        let text = fixed(&[("page.ts", &page), ("page.html", "<app-card/*|*/ />")], title);
        assert!(text.contains(expected), "{expected}\n{text}");
        assert!(text.contains("import { Mark, ShoutPipe, Card } from './parts/parts';"), "{text}");
    }
    let import = "import { Mark } from './parts/parts';\nconst LIST = [Mark];\nconst imports = LIST;\nconst MORE = { imports };";
    for options in ["\n  imports: LIST,", "\n  imports,", "\n  ...MORE,"] {
        let page = page(import, options);
        let own = [("page.ts", &*page), ("page.html", "<app-card/*|*/ />")];
        assert_eq!(titles(&own), Vec::<String>::new(), "{options}");
    }
}

/// What the script has already, by its own name or another.
#[test]
fn names_that_are_imported() {
    for (import, title, item, statement) in [
        // It lacks only the item.
        (
            "import { Card } from './parts/parts';",
            "Card",
            "Card",
            "import { Card } from './parts/parts';\n@",
        ),
        (
            "import { Card as Tile } from './parts/parts';",
            "Tile",
            "Tile",
            "import { Card as Tile } from './parts/parts';\n@",
        ),
        (
            "import * as parts from './parts/parts';",
            "parts.Card",
            "parts.Card",
            "import * as parts from './parts/parts';\n@",
        ),
        // Others with the name.
        (
            "import { Card } from './cards';",
            "Card_1",
            "Card_1",
            "import { Card } from './cards';\nimport { Card as Card_1 } from './parts/parts';\n@",
        ),
        (
            "class Card {}\nconst Card_1 = 1;",
            "Card_2",
            "Card_2",
            "import { Card as Card_2 } from './parts/parts';\n",
        ),
        (
            "import type { Card } from './parts/parts';",
            "Card_1",
            "Card_1",
            "import { Card as Card_1 } from './parts/parts';\n@",
        ),
    ] {
        let page = page(import, "");
        let own = [
            ("page.ts", &*page),
            ("cards.ts", "export class Card {}\n"),
            ("page.html", "<app-card/*|*/ />"),
        ];
        let text = fixed(&own, &format!("Import {title} from './parts/parts' on Page"));
        assert!(text.contains(&format!("imports: [{item}],")), "{text}");
        assert!(text.contains(statement), "{text}");
    }
}

/// The path that the project has for a module, one that the script uses already, and a comment after the last import.
#[test]
fn paths() {
    let config = CONFIG.replacen(
        "{\"compilerOptions\":{",
        "{\"angularCompilerOptions\":{\"strictTemplates\":true},\"compilerOptions\":{\"paths\":{\"@parts\":[\"./libs/parts/index.ts\"]},",
        1,
    );
    let barrel = "export * from './lib/parts';\n";
    let used = "import { PLAIN } from '@parts';\nexport const other = PLAIN;\n";
    let parts = format!("{PARTS}export const PLAIN = 1;\n");
    let own = |page: &str| {
        let own = [
            ("tsconfig.json", &*config),
            ("libs/parts/index.ts", barrel),
            ("libs/parts/lib/parts.ts", &*parts),
            ("parts/parts.ts", ""),
            ("app/other.ts", used),
            ("app/page.ts", page),
            ("app/page.html", "<app-card/*|*/ />"),
        ];
        fixed(&own, "Import Card from '@parts' on Page")
    };
    let text = own(&page("", ""));
    assert!(text.contains("import { Card } from '@parts';\n"), "{text}");
    let text = own(&page("import { PLAIN } from '@parts'; // it's used", ""));
    assert!(text.contains("import { PLAIN, Card } from '@parts'; // it's used\n"), "{text}");
}

#[test]
fn comment_after_the_imports() {
    let page = "import { Component } from '@angular/core'; // it's
@Component({ selector: 'app-page', templateUrl: './page.html', styles: ''
})
export class Page {}
";
    let own = [("page.ts", page), ("page.html", "<app-card/*|*/ />")];
    let text = fixed(&own, "Import Card from './parts/parts' on Page");
    let start = "import { Component } from '@angular/core'; // it's\nimport { Card } from './parts/parts';\n@Component({ imports: [Card], selector";
    assert!(text.starts_with(start), "{text}");
}

#[test]
fn inline_templates() {
    let page = "import { Component } from '@angular/core';
@Component({ selector: 'app-first', template: '' })
export class First {}
@Component({ selector: 'app-page', template: `<app-first /><app-card/*|*/ />` })
export class Page {}
";
    let text = fixed(
        &[("page.ts", &page.replace("<app-first />", ""))],
        "Import Card from './parts/parts' on Page",
    );
    assert!(
        text.contains("import { Card } from './parts/parts';\n@Component({ selector: 'app-first'"),
        "{text}"
    );
    assert!(text.contains("@Component({ imports: [Card], selector: 'app-page'"), "{text}");
    // Those of the same file need no import, but one that comes later is not there yet.
    let first =
        page.replace("<app-card/*|*/ />", "").replace("<app-first />", "<app-first/*|*/ />");
    let text = fixed(&[("page.ts", &first)], "Import First on Page");
    assert!(text.contains("{ imports: [First], selector: 'app-page'"), "{text}");
    let later = "import { Component } from '@angular/core';
@Component({ selector: 'app-page', template: `<app-last/*|*/ />` })
export class Page {}
@Component({ selector: 'app-last', template: '' })
export class Last {}
";
    let text = fixed(&[("page.ts", later)], "Import Last on Page");
    assert!(text.contains("import { Component, forwardRef } from '@angular/core';"), "{text}");
    assert!(text.contains("{ imports: [forwardRef(() => Last)], selector: 'app-page'"), "{text}");
}

/// A component that is not standalone gets it from the module that declares it, which can be in another directory.
#[test]
fn modules() {
    let page = page("", " standalone: false,");
    let module = "import { NgModule } from '@angular/core';
import { Page } from './app/page';
@NgModule({ declarations: [Page], imports: [] })
export class AppModule {}
";
    for (template, title, import) in [
        ("<app-card/*|*/ />", "Import Card from './parts/parts' on AppModule", "{ Card }"),
        ("<app-old/*|*/ />", "Import OldModule from './parts/parts' on AppModule", "{ OldModule }"),
        ("<app-dot/*|*/ />", "Import Dot from './parts/dot' on AppModule", "Dot"),
        (
            "<p [kitForm/*|*/]=\"text\"></p>",
            "Import KitFormModule from 'kit' on AppModule",
            "{ KitFormModule }",
        ),
    ] {
        let own = [("app/page.ts", &*page), ("app.module.ts", module), ("app/page.html", template)];
        let text = fixed(&own, title);
        let from = title.split(' ').nth(3).unwrap();
        assert!(text.contains(&format!("import {import} from {from};\n")), "{text}");
        let name = import.trim_matches(['{', '}', ' ']);
        assert!(text.contains(&format!("imports: [{name}] }})")), "{text}");
    }
    // Nothing declares it.
    let own = [("page.ts", &*page), ("page.html", "<app-card/*|*/ />")];
    assert_eq!(titles(&own), Vec::<String>::new());
}

/// Each of several candidates has a fix.
#[test]
fn candidates() {
    let other = PARTS.replace("Card", "OtherCard");
    let page = page("", "");
    let own = [("page.ts", &*page), ("page.html", "<app-card/*|*/ />"), ("other.ts", &*other)];
    let mut found = titles(&own);
    found.sort();
    let expected =
        ["Import Card from './parts/parts' on Page", "Import OtherCard from './other' on Page"];
    assert_eq!(found, expected);
    // Two with the same name.
    let own = [("page.ts", &*page), ("page.html", "<app-card/*|*/ />"), ("other.ts", PARTS)];
    let mut found = titles(&own);
    found.sort();
    let expected =
        ["Import Card from './other' on Page", "Import Card from './parts/parts' on Page"];
    assert_eq!(found, expected);
}

/// Names that say little: the class is found by its file, like the problem is.
#[test]
fn classes_with_the_same_name() {
    let page = page("", "");
    let card = |selector: &str| {
        format!(
            "import * as i0 from '@angular/core'\nexport declare class Card {{ static ɵcmp: i0.ɵɵComponentDeclaration<Card, \"{selector}\", never, {{}}, {{}}, never, never, true, never>; }}\n"
        )
    };
    let manifest = r#"{"name":"twin","version":"1.0.0","types":"index.d.ts","peerDependencies":{"@angular/core":"21"},"exports":{".":{"types":"./index.d.ts"},"./a":{"types":"./a.d.ts"},"./b":{"types":"./b.d.ts"}}}"#;
    let (a, b) = (card("a-card"), card("b-card"));
    for (tag, from) in [("a-card", "twin/a"), ("b-card", "twin/b")] {
        let template = format!("<{tag}/*|*/ />");
        let own = [
            ("package.json", r#"{"dependencies":{"@angular/core":"21","twin":"1"}}"#),
            ("node_modules/twin/package.json", manifest),
            ("node_modules/twin/index.d.ts", "export {}\n"),
            ("node_modules/twin/a.d.ts", &*a),
            ("node_modules/twin/b.d.ts", &*b),
            ("page.ts", &*page),
            ("page.html", &*template),
        ];
        fixed(&own, &format!("Import Card from '{from}' on Page"));
    }
    // Two pages, each in its module. One is declared through a file that exports all of another.
    let old = self::page("", " standalone: false,");
    let own = [
        ("a/page.ts", &*old),
        ("a/page.html", ""),
        ("a/index.ts", "export * from './page'\n"),
        (
            "a.module.ts",
            "import { NgModule } from '@angular/core'\nimport { Page } from './a'\n@NgModule({ declarations: [Page], imports: [] })\nexport class AModule {}\n",
        ),
        ("b/page.ts", &*old),
        ("b/page.html", "<app-card/*|*/ />"),
        (
            "b.module.ts",
            "import { NgModule } from '@angular/core'\nimport { Page } from './b/page'\nconst FIRST = [Page]\nconst ALL = [...FIRST]\n@NgModule({ declarations: ALL, imports: [] })\nexport class BModule {}\n",
        ),
    ];
    fixed(&own, "Import Card from './parts/parts' on BModule");
}

/// A module that is not exported cannot be imported, but one that exports it can.
#[test]
fn modules_that_export_others() {
    let parts = "import { Component, NgModule } from '@angular/core'
@Component({ selector: 'ui-old', template: '', standalone: false })
export class UiOld {}
@NgModule({ declarations: [UiOld], exports: [UiOld] })
class InternalModule {}
@NgModule({ exports: [InternalModule] })
export class UiModule {}
@NgModule({ exports: [UiModule] })
export class MoreModule {}
";
    let own = [("page.ts", &*page("", "")), ("page.html", "<ui-old/*|*/ />"), ("ui.ts", parts)];
    assert_eq!(titles(&own), ["Import UiModule from './ui' on Page"]);
    fixed(&own, "Import UiModule from './ui' on Page");
}

/// What can be in the way of an import declaration.
#[test]
fn import_declarations() {
    let title = "Import Card from './parts/parts' on Page";
    for (import, expected) in [
        (
            "import { Mark, /* keep */ } from './parts/parts';",
            "import { Mark, Card, /* keep */ } from './parts/parts';",
        ),
        (
            "import { Mark } from './parts/parts'; /* note */",
            "import { Mark, Card } from './parts/parts'; /* note */",
        ),
        (
            "import { a /* // note */ } from './a'",
            "import { a /* // note */ } from './a'\nimport { Card } from './parts/parts'\n@",
        ),
        (
            "import { a } from './a'; /* note */",
            "/* note */\nimport { Card } from './parts/parts';\n@",
        ),
        (
            "import { a } from './a'; const b = 1;",
            "from './a';\nimport { Card } from './parts/parts'; const b",
        ),
        ("import {\n  Mark,\n} from './parts/parts';", "import {\n  Mark,\n  Card,\n} from"),
        // It exports only the type.
        (
            "import { TOKEN } from './types';",
            "import { TOKEN } from './types';\nimport { Card } from './parts/parts';\n@",
        ),
    ] {
        let page = page(import, "\n  styles: '',\n  host: {}");
        let own = [
            ("page.ts", &*page),
            ("a.ts", "export const a = 1\n"),
            ("types.ts", "export type { Card } from './parts/parts'\nexport const TOKEN = 1\n"),
            ("page.html", "<app-card/*|*/ />"),
        ];
        let text = fixed(&own, title);
        assert!(text.contains(expected), "{expected}\n{text}");
    }
    for binding in ["const { Card } = registry", "const [{ a: Card }] = registry", "type Card = 1"]
    {
        let page = page(&format!("declare const registry: any\n{binding}"), "");
        let own = [("page.ts", &*page), ("page.html", "<app-card/*|*/ />")];
        fixed(&own, "Import Card_1 from './parts/parts' on Page");
    }
    // With Windows line endings.
    let page = page("import {\n  Mark,\n} from './parts/parts';", "").replace('\n', "\r\n");
    let text = fixed(&[("page.ts", &page), ("page.html", "<app-card/*|*/ />")], title);
    assert!(!text.replace("\r\n", "").contains('\n'), "{text:?}");
}

/// The directory of the class has the name of the file that is imported.
#[test]
fn a_directory_with_the_name_of_the_file() {
    let page = page("", "").replace("./page.html", "../views/page.html");
    let card = "import { Component } from '@angular/core'\n@Component({ selector: 'my-card', template: '' })\nexport class MyCard {}\n";
    let own = [
        ("src/cards/page.ts", &*page),
        ("src/cards.ts", card),
        ("src/views/page.html", "<my-card/*|*/ />"),
    ];
    fixed(&own, "Import MyCard from '../cards' on Page");
}

/// `forwardRef` by any name, and what is still unknown next to it stays reported.
#[test]
fn forward_references() {
    for (import, expected) in [
        ("Component, forwardRef as fr", "imports: [fr(() => Last)]"),
        ("Component, type forwardRef", "imports: [forwardRef_1(() => Last)]"),
    ] {
        let page = format!(
            "import {{ {import} }} from '@angular/core';
@Component({{ selector: 'app-page', template: '<app-last/*|*/ /><app-gone />' }})
export class Page {{}}
@Component({{ selector: 'app-last', template: '' }})
export class Last {{}}
"
        );
        let mut files = files(&[("page.ts", &page)]);
        let project = open(&files);
        let action =
            fixes(&project).into_iter().find(|own| own.title == "Import Last on Page").unwrap();
        let text = project.apply(action.edit.unwrap()).pop().unwrap().1;
        project.close();
        assert!(text.contains(expected), "{text}");
        files[0].1 = format!("/*|*/{text}");
        let project = open(&files);
        assert_eq!(unknown(&project).len(), 1, "{text}");
        project.close();
    }
}

#[test]
fn inputs_of_other_classes() {
    let own = "import { Directive, Input } from '@angular/core'
@Directive()
export class Base { @Input() tone = '' }
@Directive({ selector: '[tone]' })
export class Tone extends Base {}
@Directive({ selector: '[hosted]', hostDirectives: [{ directive: Tone, inputs: ['tone: color'] }] })
export class Hosted {}
";
    for (template, class) in [("[tone/*|*/]", "Tone"), ("hosted [color/*|*/]", "Hosted")] {
        let template = format!("<p {template}=\"text\"></p>");
        let files = [("page.ts", &*page("", "")), ("page.html", &*template), ("own.ts", own)];
        fixed(&files, &format!("Import {class} from './own' on Page"));
    }
}

/// One fix is for all problems that it solves.
#[test]
fn one_fix_for_two_problems() {
    let own = [
        ("page.ts", &*page("", "")),
        ("page.html", "<app-card/*|*/ [title2]=\"text\" [cardTone]=\"text\" />"),
        (
            "toned.ts",
            "import { Component, Input } from '@angular/core'\n@Component({ selector: 'app-toned,app-card', template: '' })\nexport class Toned { @Input() cardTone = '' }\n",
        ),
    ];
    let project = open(&files(&own));
    let fixes = fixes(&project);
    let of = |title: &str| {
        let own = fixes.iter().filter(|own| own.title.starts_with(title)).collect::<Vec<_>>();
        assert_eq!(own.len(), 1, "{title}");
        own[0].diagnostics.as_ref().unwrap().len()
    };
    assert_eq!((of("Import Card "), of("Import Toned ")), (1, 2));
    project.close();
}

/// Without the option Angular does not check what `*directive` is on, and the fix is there still.
#[test]
fn structural_directives_without_strict_templates() {
    let config =
        CONFIG.replacen('{', "{\"angularCompilerOptions\": { \"strictTemplates\": false }, ", 1);
    let own = [
        ("tsconfig.json", &*config),
        ("page.ts", &*page("", "")),
        ("page.html", "<p *appLater/*|*/=\"1\"></p>"),
    ];
    assert_eq!(titles(&own), ["Import Later from './parts/parts' on Page"]);
}

/// The client inserts the text before it runs a command, so an item edits its own file itself.
#[test]
fn completion_in_the_same_file() {
    let page = "import { Component } from '@angular/core';
@Component({ selector: 'app-page', template: '<app-la/*|*/ />', imports: [] })
export class Page {}
@Component({ selector: 'app-last', template: '' })
export class Last {}
";
    let project = open(&files(&[("page.ts", page)]));
    let response: lsproto::CompletionResponse = project.typed(Method::TEXT_DOCUMENT_COMPLETION, "");
    let items = response.list.unwrap().items;
    let item = items.into_iter().find(|item| item.label == "app-last").expect("no such item");
    assert!(item.command.is_none());
    let mut edits = item.additional_text_edits.unwrap();
    edits.push(item.text_edit.unwrap().text_edit.unwrap());
    let uri = lsproto::DocumentUri::from("file:///p/page.ts".to_string());
    let edit = lsproto::WorkspaceEdit {
        changes: Some(std::iter::once((uri, edits)).collect()),
        ..Default::default()
    };
    let text = project.apply(edit).pop().unwrap().1;
    project.close();
    assert!(
        text.contains("template: '<app-last />', imports: [forwardRef(() => Last)] })"),
        "{text}"
    );
    assert!(text.contains("import { Component, forwardRef } from '@angular/core';"), "{text}");
}

/// Files that only have types of a class, by each way to say so.
#[test]
fn types_of_classes() {
    for api in [
        "import type { Card } from './parts/parts'\nexport { Card }\n",
        "import { type Card } from './parts/parts'\nexport { Card }\n",
        "export type * from './parts/parts'\n",
        "export { type Card } from './parts/parts'\n",
    ] {
        let api = format!("{api}export const TOKEN = 1\n");
        let page = page("import { TOKEN } from './api';", "")
            .replace("  templateUrl: './page.html',", "  template: '<app-card/*|*/ />',");
        let text = fixed(
            &[("page.ts", &page), ("api.ts", &api)],
            "Import Card from './parts/parts' on Page",
        );
        assert!(
            text.contains("import { TOKEN } from './api';\nimport { Card } from './parts/parts';")
        );
    }
    // The types of a package can lead to its classes through these, so that all of its scope is known.
    let kit = "import type { KitTip } from './types.js'\nimport * as i0 from '@angular/core'\nexport declare class KitTipModule { static ɵmod: i0.ɵɵNgModuleDeclaration<KitTipModule, never, never, [typeof KitTip]>; }\n";
    let page = page("import { KitTipModule } from 'kit';", "\n  imports: [KitTipModule],");
    let own = [
        ("node_modules/kit/index.d.ts", kit),
        ("node_modules/kit/types.d.ts", "export type { K as KitTip } from './chunk.js'\n"),
        ("page.ts", &*page),
        ("page.html", "<p [kitTip]=\"text\"></p><app-gone/*|*/ />"),
    ];
    let project = open(&files(&own));
    assert_eq!(unknown(&project).len(), 1);
    project.close();
}

/// Modules in `paths`, whose classes have the same names.
#[test]
fn same_names_behind_paths() {
    let config = CONFIG.replacen(
        "{\"compilerOptions\":{",
        "{\"angularCompilerOptions\":{\"strictTemplates\":true},\"compilerOptions\":{\"paths\":{\"@app/*\":[\"./src/*\"]},",
        1,
    );
    let card = |name: &str| {
        format!(
            "import {{ Component }} from '@angular/core'\n@Component({{ selector: '{name}-card', template: '', standalone: false }})\nexport class Card {{}}\n"
        )
    };
    let module = |name: &str, class: &str| {
        format!(
            "import {{ NgModule }} from '@angular/core'\nimport {{ Card }} from '@app/{name}/card'\n@NgModule({{ declarations: [Card], exports: [Card] }})\nexport class {class} {{}}\n"
        )
    };
    let own = [
        ("tsconfig.json", &*config),
        ("src/a/card.ts", &*card("a")),
        ("src/b/card.ts", &*card("b")),
        ("src/a.module.ts", &*module("a", "AModule")),
        ("src/b.module.ts", &*module("b", "BModule")),
        ("src/page.ts", &*page("", "")),
        ("src/page.html", "<b-card/*|*/ />"),
    ];
    assert_eq!(titles(&own), ["Import BModule from './b.module' on Page"]);
    fixed(&own, "Import BModule from './b.module' on Page");
}

/// `export *` has neither the default export nor what is not exported.
#[test]
fn what_a_file_exports() {
    let card = |name: &str, export: &str| {
        format!(
            "import {{ Component }} from '@angular/core'\n@Component({{ selector: '{name}-card', template: '', standalone: false }})\n{export} class Card {{}}\n"
        )
    };
    let own = [
        ("a.ts", &*card("a", "export default")),
        ("b.ts", &*card("b", "export")),
        ("index.ts", "export * from './a'\nexport * from './b'\n"),
        (
            "b.module.ts",
            "import { NgModule } from '@angular/core'\nimport { Card } from './index'\n@NgModule({ declarations: [Card], exports: [Card] })\nexport class BModule {}\n",
        ),
        ("page.ts", &*page("", "")),
        ("page.html", "<b-card/*|*/ />"),
    ];
    fixed(&own, "Import BModule from './b.module' on Page");
}

/// A package whose main file leads to the class through others, and a class with another name for others.
#[test]
fn exports_of_packages() {
    let card = "import * as i0 from '@angular/core'\ndeclare class KitCard { static ɵcmp: i0.ɵɵComponentDeclaration<KitCard, \"kit-card\", never, {}, {}, never, never, true, never>; }\n";
    let named = format!("{card}export {{ KitCard }}\n");
    let page_ = page("", "");
    let own = [
        ("node_modules/kit/index.d.ts", "export * from './public-api'\n"),
        ("node_modules/kit/public-api.d.ts", "export { KitCard } from './lib/card'\n"),
        ("node_modules/kit/lib/card.d.ts", &*named),
        ("page.ts", &*page_),
        ("page.html", "<kit-card/*|*/ />"),
    ];
    fixed(&own, "Import KitCard from 'kit' on Page");
    let named = format!("{card}export {{ KitCard as Tile }}\n");
    let page_ = page("import { Tile } from 'kit';", "");
    let own = [
        ("node_modules/kit/index.d.ts", &*named),
        ("page.ts", &*page_),
        ("page.html", "<kit-card/*|*/ />"),
    ];
    let text = fixed(&own, "Import Tile from 'kit' on Page");
    assert!(text.contains("  imports: [Tile],"), "{text}");
}

/// The program only has what `main.ts` imports, and Node's rules need the extension.
#[test]
fn files_that_nothing_imports() {
    let config = |module: &str| {
        format!(
            r#"{{"angularCompilerOptions":{{"strictTemplates":true}},"compilerOptions":{{"lib":["es2020","dom"],"strict":true,{module}}},"files":["main.ts"]}}"#
        )
    };
    for (module, specifier) in [
        (r#""module":"esnext","moduleResolution":"bundler""#, "./parts/parts"),
        (r#""module":"nodenext""#, "./parts/parts.js"),
    ] {
        let own = [
            ("tsconfig.json", &*config(module)),
            ("package.json", r#"{"type":"module","dependencies":{"@angular/core":"21"}}"#),
            ("main.ts", "import './page.js'\n"),
            ("page.ts", &*page("", "")),
            ("page.html", "<app-card/*|*/ />"),
        ];
        fixed(&own, &format!("Import Card from '{specifier}' on Page"));
    }
}

/// A file of only a list, which has nothing of Angular in it.
#[test]
fn declarations_in_another_file() {
    let own = [
        ("page.ts", &*page("", " standalone: false,")),
        ("page.html", "<app-card/*|*/ />"),
        ("pages.ts", "import { Page } from './page'\nexport const PAGES = [Page]\n"),
        (
            "app.module.ts",
            "import { NgModule } from '@angular/core'\nimport { PAGES } from './pages'\n@NgModule({ declarations: [...PAGES], imports: [] })\nexport class AppModule {}\n",
        ),
    ];
    fixed(&own, "Import Card from './parts/parts' on AppModule");
}

/// Two components of a file lack the same one.
#[test]
fn fixes_for_two_components() {
    let page = "/*|*/import { Component } from '@angular/core'
@Component({ selector: 'app-own', template: '' })
export class Own {}
@Component({ selector: 'app-first', template: '<app-own />' })
export class First {}
@Component({ selector: 'app-second', template: '<app-own />' })
export class Second {}
";
    assert_eq!(titles(&[("page.ts", page)]), ["Import Own on First", "Import Own on Second"]);
}

/// What a script imports from has another class with the name, or the class only in something else.
#[test]
fn other_things_with_the_name() {
    let list = "import { Component } from '@angular/core'\nimport { Card } from './parts/parts'\n@Component({ selector: 'app-late', template: '', standalone: false })\nexport class Late {}\nexport const EDITORS = [Card, Late]\n";
    for (import, own, module, expected) in [
        (
            "import { Card as Model } from './api';",
            &[
                ("api.ts", "export { Card } from './model'\n"),
                ("model.ts", "export class Card {}\n"),
            ] as &[_],
            "./parts/parts",
            "imports: [Card],",
        ),
        // `./api` is the file and not the directory.
        (
            "import { TOKEN } from './api';",
            &[
                ("api.ts", "export const TOKEN = 1\n"),
                ("api/index.ts", "export * from '../parts/parts'\n"),
            ],
            "./api/index",
            "import { TOKEN } from './api';\n",
        ),
        (
            "import { EDITORS } from './list';",
            &[("list.ts", list)],
            "./parts/parts",
            "imports: [Card],",
        ),
        // Its own export hides the one of `export *`.
        (
            "import { TOKEN } from './api';",
            &[(
                "api.ts",
                "export * from './parts/parts'\nexport class Card {}\nexport const TOKEN = 1\n",
            )],
            "./parts/parts",
            "import { TOKEN } from './api';\n",
        ),
    ] {
        let page = page(import, "");
        let mut files = vec![("page.ts", &*page), ("page.html", "<app-card/*|*/ />")];
        files.extend(own);
        let text = fixed(&files, &format!("Import Card from '{module}' on Page"));
        assert!(text.contains(expected), "{expected}\n{text}");
    }
}

/// The program has neither of the modules, so that nothing says whose `Tile` they have.
#[test]
fn same_names_that_nothing_imports() {
    let config = r#"{"angularCompilerOptions":{"strictTemplates":true},"compilerOptions":{"lib":["es2020","dom"],"strict":true,"module":"esnext","moduleResolution":"bundler","paths":{"@app/*":["./src/*"]}},"files":["src/page.ts"]}"#;
    let card = |name: &str| {
        format!(
            "import {{ Component }} from '@angular/core'\n@Component({{ selector: '{name}-card', template: '', standalone: false }})\nexport class Tile {{}}\n"
        )
    };
    let module = |name: &str, class: &str| {
        format!(
            "import {{ NgModule }} from '@angular/core'\nimport {{ Tile }} from '@app/{name}/card'\n@NgModule({{ declarations: [Tile], exports: [Tile] }})\nexport class {class} {{}}\n"
        )
    };
    let own = [
        ("tsconfig.json", config),
        ("src/a/card.ts", &*card("a")),
        ("src/b/card.ts", &*card("b")),
        ("src/a.module.ts", &*module("a", "AModule")),
        ("src/b.module.ts", &*module("b", "BModule")),
        ("src/page.ts", &*page("", "")),
        ("src/page.html", "<b-card/*|*/ />"),
    ];
    assert_eq!(titles(&own), Vec::<String>::new());
    // With one of the name it is clear.
    let own: Vec<_> = own.into_iter().filter(|(name, _)| !name.starts_with("src/a")).collect();
    assert_eq!(titles(&own), ["Import BModule from './b.module' on Page"]);
}

/// The package has the class only under another name.
#[test]
fn other_names_of_packages() {
    let kit = "import * as i0 from '@angular/core'\ndeclare class KitCard { static ɵcmp: i0.ɵɵComponentDeclaration<KitCard, \"kit-card\", never, {}, {}, never, never, true, never>; }\nexport { KitCard as Tile }\n";
    let own = [
        ("node_modules/kit/index.d.ts", kit),
        ("page.ts", &*page("", "")),
        ("page.html", "<kit-card/*|*/ />"),
    ];
    fixed(&own, "Import Tile from 'kit' on Page");
}

/// A comment that begins behind the last import and goes on.
#[test]
fn comments_behind_imports() {
    for comment in ["/*\n  more\n*/", "/**\n * more\n */", "/* one */", "/* one */ /* two\n*/"] {
        let page = page(&format!("import {{ Mark }} from './parts/parts'; {comment}"), "")
            .replace("text = ''", "text = Mark.name")
            .replace("'./parts/parts'", "'./parts/mark'");
        let own = [
            ("page.ts", &*page),
            ("parts/mark.ts", "export class Mark {}\n"),
            ("page.html", "<app-card/*|*/ />"),
        ];
        fixed(&own, "Import Card from './parts/parts' on Page");
    }
}

/// Of several files that export it, the one with the shortest path, like for TypeScript's own imports, but none of a
/// directory that the page is in.
#[test]
fn shortest_paths() {
    let card = "import { Component } from '@angular/core'\n@Component({ selector: 'app-tile', template: '' })\nexport class Tile {}\n";
    let page_ = page("", "").replace("./page.html", "../page.html");
    let own = [
        ("tiles/shapes/tile.ts", card),
        ("tiles/index.ts", "export * from './shapes/tile'\n"),
        ("index.ts", "export * from './tiles'\nexport * from './pages/page'\n"),
        ("pages/page.ts", &*page_),
        ("page.html", "<app-tile/*|*/ />"),
    ];
    fixed(&own, "Import Tile from '../tiles' on Page");
}

/// The types of a package add to those of another one that is not installed.
#[test]
fn packages_that_add_to_others() {
    let kit = "import * as i0 from '@angular/core'\ndeclare module 'not-there' {\n  export default function add(): void\n}\nexport declare class KitCard { static ɵcmp: i0.ɵɵComponentDeclaration<KitCard, \"kit-card\", never, {}, {}, never, never, true, never>; }\n";
    let page = page("", "");
    let own = [
        ("node_modules/kit/index.d.ts", kit),
        ("page.ts", &*page),
        ("page.html", "<kit-card/*|*/ />"),
    ];
    fixed(&own, "Import KitCard from 'kit' on Page");
}

/// Another application of the workspace has a component for the same element.
#[test]
fn other_applications() {
    let config = CONFIG.replacen(
        '{',
        "{\"angularCompilerOptions\":{\"strictTemplates\":true},\"include\":[\"**/*.ts\"],\"exclude\":[\"other\"],",
        1,
    );
    let card = "import { Component } from '@angular/core'\n@Component({ selector: 'app-tile', template: '' })\nexport class Tile {}\n";
    let own = [
        ("tsconfig.json", &*config),
        ("other/tile.ts", card),
        ("tile.ts", card),
        ("page.ts", &*page("", "")),
        ("page.html", "<app-tile/*|*/ />"),
    ];
    assert_eq!(titles(&own), ["Import Tile from './tile' on Page"]);
}

/// The main file of a package names its other entry points by the name of the package.
#[test]
fn entry_points_of_packages() {
    let card = "import * as i0 from '@angular/core'\nexport declare class KitCard { static ɵcmp: i0.ɵɵComponentDeclaration<KitCard, \"kit-card\", never, {}, {}, never, never, true, never>; }\n";
    let config = CONFIG.replacen('{', "{\"angularCompilerOptions\":{\"strictTemplates\":true},", 1);
    for (import, options, title, expected) in [
        ("", "", "Import KitCard from 'kit' on Page", "import { KitCard } from 'kit'"),
        (
            "import { KIT } from 'kit';",
            "",
            "Import KitCard from 'kit' on Page",
            "import { KIT, KitCard } from 'kit';",
        ),
        (
            "import { KitCard } from 'kit';",
            "",
            "Import KitCard from 'kit' on Page",
            "imports: [KitCard],",
        ),
    ] {
        let page = page(import, options);
        let own = [
            ("tsconfig.json", &*config),
            (
                "node_modules/kit/package.json",
                r#"{"name":"kit","version":"1.0.0","peerDependencies":{"@angular/core":"21"},"exports":{".":{"types":"./types/kit.d.ts"},"./card":{"types":"./types/kit-card.d.ts"}}}"#,
            ),
            (
                "node_modules/kit/types/kit.d.ts",
                "export * from 'kit/card'\nexport declare const KIT: number\n",
            ),
            ("node_modules/kit/types/kit-card.d.ts", card),
            ("page.ts", &*page),
            ("page.html", "<kit-card/*|*/ />"),
        ];
        let text = fixed(&own, title);
        assert!(text.contains(expected), "{text}");
    }
}

/// A selector with the name of an input that the directive does not have, though it extends another one.
#[test]
fn inputs_that_only_selectors_name() {
    let kit = "import * as i0 from '@angular/core'\ndeclare class Base { static ɵdir: i0.ɵɵDirectiveDeclaration<Base, never, never, { \"tone2\": { \"alias\": \"tone2\"; \"required\": false; }; }, {}, never, never, true, never>; }\nexport declare class KitTone extends Base { static ɵdir: i0.ɵɵDirectiveDeclaration<KitTone, \"p[tone1],p[tone2]\", never, {}, {}, never, never, true, never>; }\n";
    let page = page("", "");
    for (template, expected) in [
        ("<p [tone1/*|*/]=\"text\"></p>", &[] as &[&str]),
        ("<p [tone2/*|*/]=\"text\"></p>", &["Import KitTone from 'kit' on Page"]),
    ] {
        let own =
            [("node_modules/kit/index.d.ts", kit), ("page.ts", &*page), ("page.html", template)];
        assert_eq!(titles(&own), expected);
    }
}

/// The problems of a template that two components name are about the one that the program has first, and so is the fix.
#[test]
fn templates_of_two_components() {
    let component = |class: &str, import: &str, options: &str| {
        let selector = class.to_lowercase();
        format!(
            "import {{ Component }} from '@angular/core';
{import}
@Component({{ selector: 'app-{selector}', templateUrl: './shared.html',{options} }})
export class {class} {{ text = '' }}
"
        )
    };
    let module = |class: &str, import: &str, list: &str| {
        let file = class.to_lowercase();
        format!(
            "import {{ NgModule }} from '@angular/core';
import {{ {class} }} from './{file}';
{import}
@NgModule({{ declarations: [{class}], imports: [{list}] }})
export class {class}Module {{}}
"
        )
    };
    let card = "import { Card } from './parts/parts';";
    let later = "import { Later } from './parts/parts';";
    // The program has a file behind those that it imports.
    for (other_first, lacks, has) in
        [("", "First", "Second"), ("import './second';", "Second", "First")]
    {
        let import = |class: &str| if class == "First" { other_first } else { "" };
        let of = |class: &str, used: &str, name: &str| {
            let import = format!("{}{used}", import(class));
            component(class, &import, &format!(" imports: [{name}],"))
        };
        let path = |class: &str, end: &str| format!("{}{end}", class.to_lowercase());
        let (lacking, having) = (path(lacks, ".ts"), path(has, ".ts"));
        for (template, used, name) in
            [("<app-card/*|*/ />", card, "Card"), ("<p *appLater/*|*/=\"1\"></p>", later, "Later")]
        {
            let title = |on: &str| format!("Import {name} from './parts/parts' on {on}");
            let (own, other) = (of(lacks, "", ""), of(has, used, name));
            let own = [(&*lacking, &*own), (&*having, &*other), ("shared.html", template)];
            assert_eq!(titles(&own), [title(lacks)]);
            if name == "Card" {
                assert!(fixed(&own, &title(lacks)).contains(&format!("class {lacks} ")));
            }

            let old = |class: &str| component(class, import(class), " standalone: false,");
            let (first, second) = (old("First"), old("Second"));
            let modules = (module(lacks, "", ""), module(has, used, name));
            let (lacking, having) = (path(lacks, ".module.ts"), path(has, ".module.ts"));
            let own = [
                ("first.ts", &*first),
                ("second.ts", &*second),
                (&*lacking, &*modules.0),
                (&*having, &*modules.1),
                ("shared.html", template),
            ];
            assert_eq!(titles(&own), [title(&format!("{lacks}Module"))]);
            if name == "Card" {
                let text = fixed(&own, &title(&format!("{lacks}Module")));
                assert!(text.contains(&format!("class {lacks}Module ")), "{text}");
            }
        }

        // Completion does not take the names of the other one as imported.
        let (own, other) = (of(lacks, "", ""), of(has, card, "Card"));
        let own = [(&*lacking, &*own), (&*having, &*other), ("shared.html", "<app-car/*|*/ />")];
        let project = open(&files(&own));
        let response: lsproto::CompletionResponse =
            project.typed(Method::TEXT_DOCUMENT_COMPLETION, "");
        let items = response.list.unwrap().items;
        let item = items.into_iter().find(|item| item.label == "app-card").expect("no such item");
        let edited = project.execute(&item.command.expect("it has no import"));
        project.close();
        assert_eq!(edited.len(), 1);
        assert_eq!(edited[0].0, lacking);
        assert!(edited[0].1.contains("imports: [Card]"), "{}", edited[0].1);
    }
}

/// What completion offers to import for a name, as its detail and the import that it adds.
fn offers(own: &[(&str, &str)], label: &str) -> Vec<(String, String)> {
    let project = open(&files(own));
    let response: lsproto::CompletionResponse = project.typed(Method::TEXT_DOCUMENT_COMPLETION, "");
    let mut items = response.list.unwrap().items;
    items.retain(|item| item.label == label);
    let offers = items.into_iter().map(|item| {
        let text = project.execute(&item.command.expect("it has no import")).pop().unwrap().1;
        let import = text.lines().rfind(|line| line.starts_with("import ")).unwrap();
        (item.detail.unwrap(), import.to_string())
    });
    let offers = offers.collect();
    project.close();
    offers
}

/// An application in the directory of another and a library, each with its own configuration.
#[test]
fn another_application() {
    const APPLICATION: &str = r#"{"projectType":"application"}"#;
    let parts = "import { Component, Directive, Input, Pipe } from '@angular/core'
@Component({ selector: 'app-banner', template: '' })
export class Banner {}
@Directive({ selector: '[appTone]' })
export class Tone { @Input() appTone = '' }
@Pipe({ name: 'loud' })
export class LoudPipe { transform(value: string): string { return value } }
";
    let only = parts.replace("app-banner", "app-only").replace("appTone", "appOnly");
    let only = only.replace("loud", "only");
    let config = CONFIG.replacen(
        '{',
        "{\"files\": [\"main.ts\"], \"angularCompilerOptions\": { \"strictTemplates\": true }, ",
        1,
    );
    let paths = r#""compilerOptions":{"paths":{"@kit/ui":["../../../libs/ui/index.ts"]},"#;
    let config = config.replace("\"compilerOptions\":{", paths);
    let fresh = "import { Component } from '@angular/core'
@Component({ selector: 'app-fresh', template: '' })
export class Fresh {}
";
    // Nothing imports the library yet. The other application has a module that brings a part of it, too.
    let library = "import { Component, NgModule } from '@angular/core'
@Component({ selector: 'ui-chip, app-banner', template: '' })
export class Chip {}
@Component({ selector: 'ui-old', template: '', standalone: false })
export class Old {}
@Component({ selector: 'ui-lone', template: '', standalone: false })
export class Lone {}
@NgModule({ declarations: [Old], exports: [Old] })
export class OldModule {}
";
    let shared = "import { NgModule } from '@angular/core'
import { Lone, OldModule } from '../../../libs/ui/parts'
@NgModule({ declarations: [Lone], exports: [Lone, OldModule] })
export class SharedModule {}
";
    let page = page("", "");
    for (template, label, expected) in [
        ("<app-ban/*|*/", "app-banner", &["Banner './parts'", "Chip '../../../libs/ui/parts'"][..]),
        ("<p appTo/*|*/></p>", "appTone", &["Tone './parts'"]),
        ("{{ text | lo/*|*/ }}", "loud", &["LoudPipe './parts'"]),
        ("<app-on/*|*/", "app-only", &[]),
        ("<p appOn/*|*/></p>", "appOnly", &[]),
        ("{{ text | on/*|*/ }}", "only", &[]),
        ("<app-fre/*|*/", "app-fresh", &["Fresh './fresh'"]),
        ("<ui-ch/*|*/", "ui-chip", &["Chip '../../../libs/ui/parts'"]),
        ("<ui-ol/*|*/", "ui-old", &["OldModule '../../../libs/ui/parts'"]),
        ("<ui-lo/*|*/", "ui-lone", &[]),
    ] {
        let found = offers(
            &[
                ("nx.json", "{}"),
                ("apps/admin/project.json", APPLICATION),
                ("apps/admin/tsconfig.json", &config),
                (
                    "apps/admin/main.ts",
                    "import './parts'\nimport './only'\nimport './kit/shared'\n",
                ),
                ("apps/admin/parts.ts", parts),
                ("apps/admin/only.ts", &only),
                // Another tool has files with this name.
                ("apps/admin/kit/project.json", r#"{"tool":"copy"}"#),
                ("apps/admin/kit/shared.ts", shared),
                ("apps/admin/shop/project.json", APPLICATION),
                ("apps/admin/shop/tsconfig.json", &config),
                ("apps/admin/shop/main.ts", "import './page'\nimport './parts'\n"),
                ("apps/admin/shop/parts.ts", parts),
                ("apps/admin/shop/fresh.ts", fresh),
                ("apps/admin/shop/page.ts", &page),
                ("apps/admin/shop/page.html", template),
                ("libs/ui/project.json", r#"{"projectType":"library"}"#),
                ("libs/ui/index.ts", "export * from './parts'\n"),
                ("libs/ui/parts.ts", library),
            ],
            label,
        );
        let found: Vec<_> = found.iter().map(|(_, import)| &**import).collect();
        let expected: Vec<_> = expected
            .iter()
            .map(|own| own.split_once(' ').unwrap())
            .map(|(class, path)| format!("import {{ {class} }} from {path};"))
            .collect();
        assert_eq!(found, expected, "{template}");
    }
}

/// Both of two with one name in the same program are offered, and what is shown with them tells them apart.
#[test]
fn two_of_one_name() {
    let card = "import { Component } from '@angular/core'
@Component({ selector: 'app-item', template: '' })
export class Item {}
";
    let other = card.replace("app-item", "app-other");
    let own = [
        ("page.ts", &*page("", "")),
        ("page.html", "<app-it/*|*/"),
        ("old/item.ts", card),
        ("new/item.ts", card),
        // This one has another selector.
        ("other/item.ts", &*other),
    ];
    let mut found = offers(&own, "app-item");
    found.sort();
    let expected = ["new", "old"].map(|own| {
        (format!("Item ({own}/item.ts)"), format!("import {{ Item }} from './{own}/item';"))
    });
    assert_eq!(found, expected);

    let own =
        own.map(|(name, text)| (name, if name == "page.html" { "<app-ot/*|*/" } else { text }));
    let expected =
        ("Item (item.ts)".to_string(), "import { Item } from './other/item';".to_string());
    assert_eq!(offers(&own, "app-other"), [expected]);
}

/// Which directories are applications for an Nx workspace, and that it ends with the directory of its configuration.
#[test]
fn places_of_applications() {
    const APPLICATION: &str = r#"{"projectType":"application"}"#;
    let only = "import { Component } from '@angular/core'
@Component({ selector: 'app-only', template: '' })
export class Only {}
";
    let config = CONFIG.replacen('{', "{\"files\": [\"main.ts\"], ", 1);
    let listed = r#"{"projects":{"admin":{"projectType":"application","root":"repo/admin"},
        "admin-again":{"projectType":"application","root":"admin"}}}"#;
    for (others, is_offered) in [
        (&[("repo/nx.json", "{}"), ("repo/admin/project.json", APPLICATION)][..], false),
        (&[("repo/nx.json", "{}"), ("repo/angular.json", listed)], false),
        // The file of the project says more.
        (
            &[
                ("repo/nx.json", "{}"),
                ("repo/angular.json", listed),
                ("repo/admin/project.json", r#"{"projectType":"library"}"#),
            ],
            true,
        ),
        (&[("repo/nx.json", "{}"), ("project.json", APPLICATION)], true),
        (&[("repo/admin/project.json", APPLICATION)], true),
    ] {
        let page = page("", "");
        let mut own = vec![
            ("repo/shop/project.json", APPLICATION),
            ("repo/shop/tsconfig.json", &*config),
            ("repo/shop/main.ts", "import './page'\n"),
            ("repo/shop/page.ts", &*page),
            ("repo/shop/page.html", "<app-on/*|*/"),
            ("repo/admin/only.ts", only),
        ];
        own.extend(others);
        assert_eq!(offers(&own, "app-only").len(), usize::from(is_offered), "{others:?}");
    }
}
