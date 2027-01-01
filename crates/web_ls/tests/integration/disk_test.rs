//! What other programs do to the files while the server runs: its answers have to be those of a new one.

use std::sync::{Arc, OnceLock};

use tsrs_lsproto::{self as lsproto, Method};
use tsrs_vfs::{FS, vfstest, wrapvfs};
use web_index::Index;
use web_syntax::NameKind;

use crate::harness::Project;

const CORE: &str = "export declare function Component(options: any): (target: any) => any\n";

fn references(project: &Project) -> Vec<String> {
    let response: lsproto::ReferencesResponse = project
        .typed(Method::TEXT_DOCUMENT_REFERENCES, r#","context":{"includeDeclaration":true}"#);
    project.show(response.locations)
}

fn definition(project: &Project) -> Vec<String> {
    let response: lsproto::DefinitionResponse = project.typed(Method::TEXT_DOCUMENT_DEFINITION, "");
    project.show(response.locations)
}

fn completion(project: &Project) -> Vec<lsproto::CompletionItem> {
    let response: lsproto::CompletionResponse = project.typed(Method::TEXT_DOCUMENT_COMPLETION, "");
    response.list.map_or_default(|list| list.items)
}

fn has(items: &[lsproto::CompletionItem], label: &str) -> bool {
    items.iter().any(|item| item.label == label)
}

#[test]
fn styles_in_a_directory_that_moves() {
    let mut project = Project::new(&[
        ("styles/parts/a.css", ".card { color: red }\n"),
        ("b.html", "<p class=\"card\"></p>\n"),
        ("page.html", "<p class=\"ca/*|*/rd\"></p>\n"),
    ]);
    let uses = ["b.html:1:card", "page.html:1:card"];
    assert_eq!(references(&project), [&uses[..], &["styles/parts/a.css:1:card"]].concat());
    project.move_directory("styles", "theme");
    assert_eq!(references(&project), [&uses[..], &["theme/parts/a.css:1:card"]].concat());
    assert!(has(&completion(&project), "card"));
    project.change_on_disk("theme", None);
    assert_eq!(references(&project), uses);
    assert!(!has(&completion(&project), "card"));
    project.close();
}

#[test]
fn styles_in_skipped_directories() {
    let project = Project::new(&[
        ("a.css", ".card { color: red }\n"),
        ("page.html", "<p class=\"ca/*|*/rd\"></p>\n"),
    ]);
    // A new server does not read these either.
    project.change_on_disk(".next/a.css", Some(".card { color: red }\n"));
    project.change_on_disk("dist/a.css", Some(".card { color: red }\n"));
    assert_eq!(definition(&project), ["a.css:1:card"]);
    project.close();
}

#[test]
fn components_in_a_directory_that_moves() {
    let card = "import { Component } from '@angular/core'
@Component({ selector: 'app-card', template: '' })
export class Card {}
";
    let mut project = Project::new(&[
        ("package.json", r#"{"dependencies":{"@angular/core":"21.0.0"}}"#),
        ("node_modules/@angular/core/index.d.ts", CORE),
        ("parts/card.ts", card),
        ("page.component.html", "<app-ca/*|*/></app-ca>\n"),
        (
            "page.component.ts",
            "import { Component } from '@angular/core'
@Component({ selector: 'app-page', templateUrl: './page.component.html' })
export class PageComponent {}
",
        ),
    ]);
    let source = |project: &Project| {
        let items = completion(project);
        let item = items.iter().find(|item| item.label == "app-card")?;
        item.detail.clone()
    };
    assert!(source(&project).is_some());
    project.change_on_disk("parts", None);
    assert_eq!(source(&project), None);
    project.change_on_disk("parts/card.ts", Some(card));
    project.move_directory("parts", "shared");
    assert!(source(&project).is_some());
    project.close();
}

#[test]
fn components_of_a_package_that_is_installed_later() {
    let project = Project::new(&[
        ("package.json", r#"{"dependencies":{"@angular/core":"21.0.0","ui":"1.0.0"}}"#),
        ("node_modules/@angular/core/index.d.ts", CORE),
        ("page.component.html", "<ui-pa/*|*/></ui-pa>\n"),
        (
            "page.component.ts",
            "import { Component } from '@angular/core'
@Component({ selector: 'app-page', templateUrl: './page.component.html' })
export class PageComponent {}
",
        ),
    ]);
    assert!(!has(&completion(&project), "ui-panel"));
    project.change_on_disk(
        "node_modules/ui/package.json",
        Some(r#"{"name":"ui","types":"index.d.ts","peerDependencies":{"@angular/core":"21.0.0"}}"#),
    );
    project.change_on_disk(
        "node_modules/ui/index.d.ts",
        Some(
            "import * as i0 from '@angular/core'
export declare class Panel {
  static ɵcmp: i0.ɵɵComponentDeclaration<Panel, \"ui-panel\", never, {}, {}, never, never, true, never>
}
",
        ),
    );
    assert!(has(&completion(&project), "ui-panel"));
    project.close();
}

#[test]
fn a_script_with_a_template_that_changes() {
    // Without a CSS Module the index reads such a script only while it is open.
    let spec = "@Component({ template: '<p class=\"card\"></p>' })\nclass Host {}\n";
    let project = Project::new(&[
        ("a.css", ".card { color: red }\n"),
        ("a.spec.ts", spec),
        ("page.html", "<p class=\"ca/*|*/rd\"></p>\n"),
    ]);
    let found = references(&project);
    assert_eq!(found.len(), 2);
    project.change_on_disk("a.spec.ts", Some(spec));
    assert_eq!(references(&project), found);
    project.close();
}

#[test]
fn a_css_module_in_a_new_directory() {
    let mut project = Project::new(&[
        ("old/a.module.css", ".card { color: red }\n"),
        ("a.tsx", "import styles from './theme/a.module.css'\nstyles./*|*/\n"),
    ]);
    assert!(!has(&completion(&project), "card"));
    project.move_directory("old", "theme");
    assert!(has(&completion(&project), "card"));
    project.close();
}

#[test]
fn a_directory_with_the_name_of_a_file() {
    let mut project = Project::new(&[
        ("chart.js/a.css", ".card { color: red }\n"),
        ("page.html", "<p class=\"ca/*|*/rd\"></p>\n"),
    ]);
    project.move_directory("chart.js", "plot.js");
    assert_eq!(references(&project), ["page.html:1:card", "plot.js/a.css:1:card"]);
    project.close();
}

fn class_names(index: &Index) -> Vec<Box<str>> {
    index.defined_names(NameKind::Class, &Arc::from("/page.html"))
}

#[test]
fn a_workspace_at_the_root() {
    let fs = vfstest::from_map([("/a.css", ".card { color: red }\n")], true);
    let index = Index::new(Arc::new(fs), &["/".to_string()]);
    index.scan();
    assert_eq!(class_names(&index), ["card".into()]);
}

#[test]
fn a_directory_that_is_deleted_during_the_scan() {
    let files: &'static dyn FS = Box::leak(Box::new(vfstest::from_map(
        [("/p/parts/a.css", ".card { color: red }\n")],
        true,
    )));
    let index = Arc::new(OnceLock::<Arc<Index>>::new());
    let scanned = Arc::clone(&index);
    let replacements = wrapvfs::Replacements {
        read_file: Some(Box::new(move |path| {
            let text = files.read_file(path);
            if path == "/p/parts/a.css" && text.is_some() {
                files.remove("/p/parts").expect("the directory can change");
                let index = scanned.get().unwrap();
                index.file_changed("/p/parts");
                assert_eq!(class_names(index), [] as [Box<str>; 0]);
            }
            text
        })),
        ..Default::default()
    };
    let fs = Arc::new(wrapvfs::wrap(files, replacements));
    let index = index.get_or_init(|| Arc::new(Index::new(fs, &["/p".to_string()])));
    index.scan();
    assert_eq!(class_names(index), [] as [Box<str>; 0]);
}

#[test]
fn a_directory_that_becomes_a_file() {
    let fs: &'static dyn FS = Box::leak(Box::new(vfstest::from_map(
        [("/p/theme/a.css", ".card { color: red }\n")],
        true,
    )));
    let index = Index::new(
        Arc::new(wrapvfs::wrap(fs, wrapvfs::Replacements::default())),
        &["/p".to_string()],
    );
    index.scan();
    assert_eq!(class_names(&index), ["card".into()]);
    fs.remove("/p/theme").expect("the directory can change");
    fs.write_file("/p/theme", "text").expect("the file can change");
    index.file_changed("/p/theme");
    assert_eq!(class_names(&index), [] as [Box<str>; 0]);
}

#[test]
fn a_directory_that_becomes_a_link() {
    let files = [
        ("/p/theme", vfstest::symlink("/q")),
        (
            "/q/a.css",
            vfstest::MapFile { data: b".card { color: red }\n".to_vec(), ..Default::default() },
        ),
    ];
    let index = Index::new(Arc::new(vfstest::from_map(files, true)), &["/p".to_string()]);
    index.scan();
    for path in ["/p/theme", "/p/theme/a.css"] {
        index.file_changed(path);
    }
    assert_eq!(class_names(&index), [] as [Box<str>; 0]);
}
