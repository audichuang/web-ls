//! What other programs do to the files while the server runs: its answers have to be those of a new one.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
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

fn errors(project: &Project) -> Vec<i32> {
    let response: lsproto::DocumentDiagnosticResponse =
        project.typed(Method::TEXT_DOCUMENT_DIAGNOSTIC, "");
    let items = response.full_document_diagnostic_report.unwrap().items;
    items.iter().filter_map(|item| item.code.as_ref()?.integer).collect()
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
fn a_package_that_is_installed_after_an_edit() {
    let project = Project::new(&[
        ("tsconfig.json", r#"{"compilerOptions":{"noLib":true},"files":["a.ts"]}"#),
        ("node_modules/other/index.d.ts", "export declare const c: 1\n"),
        (
            "a.ts",
            "import { a } from 'pkg'\nimport { c } from './c'\nexport const b = [a, c]/*|*/\n",
        ),
        ("c.ts", "export const c = 1\n"),
    ]);
    assert_eq!(errors(&project), [2307]);
    // The program for this is a copy of the last one.
    project.change_on_disk("c.ts", Some("export const c = 2\n"));
    assert_eq!(errors(&project), [2307]);
    project.change_on_disk("node_modules/pkg/index.d.ts", Some("export declare const a: 1\n"));
    assert_eq!(errors(&project), [] as [i32; 0]);
    project.close();
}

/// The server releases files that it no longer needs after 30 seconds without a change.
#[test]
fn a_package_that_is_installed_after_the_idle_clean() {
    let mut project = Project::new(&[
        ("tsconfig.json", r#"{"compilerOptions":{"noLib":true},"files":["a.ts"]}"#),
        (
            "a.ts",
            "import './old'\nimport { a } from 'pkg'\nimport { c } from './c'\nexport const b = [a, c]/*|*/\n",
        ),
        ("old.ts", "export const old = 1\n"),
        ("c.ts", "export const c = 1\n"),
    ]);
    assert_eq!(errors(&project), [2307]);
    // The program for this was built while `old.ts` was still cached, and the next one is a copy of it.
    project.select("import './old'\n");
    project.type_text("");
    assert_eq!(errors(&project), [2307]);
    project.change_on_disk("c.ts", Some("export const c = 2\n"));
    assert_eq!(errors(&project), [2307]);
    std::thread::sleep(std::time::Duration::from_secs(33));
    assert_eq!(errors(&project), [2307]);
    // Only that the directory was missing tells that the file matters.
    project.change_on_disk("node_modules/pkg/index.d.ts", Some("export declare const a: 1\n"));
    assert_eq!(errors(&project), [] as [i32; 0]);
    project.close();
}

#[test]
fn a_package_whose_installation_is_reported_as_a_change() {
    // The watcher of the server itself does not tell new files from changed ones.
    let project = Project::new(&[
        ("tsconfig.json", r#"{"compilerOptions":{"noLib":true},"files":["a.ts"]}"#),
        ("node_modules/other/index.d.ts", "export declare const c: 1\n"),
        ("a.ts", "import { a } from 'pkg'\nexport const b = a/*|*/\n"),
    ]);
    assert_eq!(errors(&project), [2307]);
    let types = ("index.d.ts", "export declare const a: 1\n");
    project.replace_directory("node_modules/pkg", &[types], 0);
    assert_eq!(errors(&project), [] as [i32; 0]);
    project.close();
}

#[test]
fn paths_of_new_imports() {
    let config = |paths: &str| {
        format!(
            r#"{{"compilerOptions":{{"noLib":true,"module":"esnext","moduleResolution":"bundler","paths":{{{paths}}}}}}}"#
        )
    };
    let project = Project::new(&[
        ("tsconfig.json", &config("")),
        ("lib/deep/tools.ts", "export const hammer = 1\n"),
        ("src/app/a.ts", "hamm/*|*/\n"),
    ]);
    let source = || {
        let items = completion(&project);
        let item = items.into_iter().find(|item| item.label == "hammer").expect("no import");
        item.label_details?.description
    };
    assert_eq!(source().as_deref(), Some("../../lib/deep/tools"));
    project.change_on_disk("tsconfig.json", Some(&config(r#""@lib/*":["./lib/deep/*"]"#)));
    assert_eq!(source().as_deref(), Some("@lib/tools"));
    project.close();
}

#[test]
fn a_package_that_is_replaced() {
    // An installation can report so many files that the events are not looked at one by one.
    for others in [0, 2000] {
        let project = Project::new(&[
            ("tsconfig.json", r#"{"compilerOptions":{"noLib":true},"files":["a.ts"]}"#),
            ("node_modules/pkg/index.d.ts", "export declare const a: 1\n"),
            ("a.ts", "import { a } from 'pkg'\nexport const b = a/*|*/\n"),
        ]);
        assert_eq!(errors(&project), [] as [i32; 0]);
        let other = ("index.d.ts", "export declare const c: 1\n");
        project.replace_directory("node_modules/pkg", &[other], others);
        assert_eq!(errors(&project), [2305], "{others}");
        project.replace_directory("node_modules/pkg", &[], others);
        assert_eq!(errors(&project), [2307], "{others}");
        project.close();
    }
}

#[test]
fn the_configuration_of_a_package() {
    let base = "node_modules/.pnpm/base/tsconfig.json";
    let project = Project::new(&[
        (base, r#"{"compilerOptions":{"strict":false}}"#),
        (
            "tsconfig.json",
            r#"{"extends":"./node_modules/.pnpm/base/tsconfig.json","compilerOptions":{"noLib":true}}"#,
        ),
        ("a.ts", "export const a: string = null/*|*/\n"),
    ]);
    assert_eq!(errors(&project), [] as [i32; 0]);
    project.change_on_disk(base, Some(r#"{"compilerOptions":{"strict":true}}"#));
    assert_eq!(errors(&project), [2322]);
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
fn imports_from_a_package_that_is_replaced() {
    for others in [0, 2000] {
        let project = Project::new(&[
            ("tsconfig.json", r#"{"compilerOptions":{"noLib":true}}"#),
            ("package.json", r#"{"dependencies":{"pkg":"*"}}"#),
            ("node_modules/pkg/index.d.ts", "export declare const hammer: 1\n"),
            ("a.ts", "hamm/*|*/\n"),
        ]);
        assert!(has(&completion(&project), "hammer"));
        let other = ("index.d.ts", "export declare const hammock: 1\n");
        project.replace_directory("node_modules/pkg", &[other], others);
        let items = completion(&project);
        assert!(has(&items, "hammock") && !has(&items, "hammer"), "{others}");
        let types = "export declare const hammertoe: 1\n";
        project.change_among("node_modules/pkg/index.d.ts", Some(types), others);
        assert!(has(&completion(&project), "hammertoe"), "{others}");
        project.replace_directory("node_modules/pkg", &[], others);
        assert!(!has(&completion(&project), "hammertoe"), "{others}");
        project.close();
    }
}

#[test]
fn a_link_to_a_package_that_is_replaced() {
    for others in [0, 2000] {
        let old = "node_modules/.pnpm/pkg@1/node_modules/pkg";
        let project = Project::new(&[
            ("tsconfig.json", r#"{"compilerOptions":{"noLib":true},"files":["a.ts"]}"#),
            (&format!("{old}/package.json"), r#"{"name":"pkg","version":"1.0.0"}"#),
            (&format!("{old}/index.d.ts"), "export declare const a: 1\n"),
            ("node_modules/pkg", &format!("link:/p/{old}")),
            ("a.ts", "import { a } from 'pkg'\nexport const b = a/*|*/\n"),
        ]);
        assert_eq!(errors(&project), [] as [i32; 0]);
        // Other packages can still use the old version, so it stays.
        let other = ("index.d.ts", "export declare const c: 1\n");
        project.replace_directory("node_modules/pkg", &[other], others);
        assert_eq!(errors(&project), [2305], "{others}");
        project.close();
    }
}

#[test]
fn an_entry_point_that_a_new_version_of_a_package_adds() {
    let types = ("index.d.ts", "export declare const a: 1\n");
    for others in [0, 2000] {
        let project = Project::new(&[
            ("tsconfig.json", r#"{"compilerOptions":{"noLib":true},"files":["a.ts"]}"#),
            ("node_modules/pkg/index.d.ts", types.1),
            ("a.ts", "import { a } from 'pkg'\nexport { c } from 'pkg/extra'\nexport { a }/*|*/\n"),
        ]);
        assert_eq!(errors(&project), [2307]);
        let extra = ("extra.d.ts", "export declare const c: 1\n");
        project.replace_directory("node_modules/pkg", &[types, extra], others);
        assert_eq!(errors(&project), [] as [i32; 0], "{others}");
        project.close();
    }
}

#[test]
fn a_link_to_a_configuration_that_is_replaced() {
    let old = "node_modules/.pnpm/base@1/node_modules/base";
    for others in [0, 2000] {
        let project = Project::new(&[
            (&format!("{old}/tsconfig.json"), r#"{"compilerOptions":{"strict":false}}"#),
            ("node_modules/base", &format!("link:/p/{old}")),
            (
                "tsconfig.json",
                r#"{"extends":"base/tsconfig.json","compilerOptions":{"noLib":true},"files":["a.ts"]}"#,
            ),
            ("a.ts", "export const a: string = null/*|*/\n"),
        ]);
        assert_eq!(errors(&project), [] as [i32; 0]);
        let new = ("tsconfig.json", r#"{"compilerOptions":{"strict":true}}"#);
        project.replace_directory("node_modules/base", &[new], others);
        assert_eq!(errors(&project), [2322], "{others}");
        project.close();
    }
}

#[test]
fn a_new_version_of_typescript() {
    // It decides the default of `strict`.
    let manifest = |version: &str| format!(r#"{{"name":"typescript","version":"{version}"}}"#);
    let path = "node_modules/typescript/package.json";
    for others in [0, 2000] {
        let project = Project::new(&[
            ("tsconfig.json", r#"{"compilerOptions":{"noLib":true},"files":["a.ts"]}"#),
            (path, &manifest("5.9.3")),
            ("a.ts", "export const a: string = null/*|*/\n"),
        ]);
        assert_eq!(errors(&project), [] as [i32; 0]);
        let new = manifest("6.0.2");
        project.replace_directory("node_modules/typescript", &[("package.json", &new)], others);
        assert_eq!(errors(&project), [2322], "{others}");
        project.change_on_disk(path, Some(&manifest("5.9.3")));
        assert_eq!(errors(&project), [] as [i32; 0], "{others}");
        project.replace_directory("node_modules", &[], others);
        assert_eq!(errors(&project), [2322], "{others}");
        project.close();
    }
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

/// A rename keeps the texts that it reads, and of a directory nothing but the directory itself is reported.
#[test]
fn texts_that_are_kept_while_a_directory_changes() {
    for directory in ["/p/parts", "/p/parts/", "/p/chart.js"] {
        let path = format!("{}/a.css", directory.trim_end_matches('/'));
        let files: Arc<dyn FS> =
            Arc::new(vfstest::from_map([(&*path, ".old { color: red }\n")], true));
        let index = Index::new(Arc::clone(&files), &["/p".to_string()]);
        index.scan();
        let _texts = index.keep_texts();
        assert_eq!(index.text(&path).as_deref(), Some(".old { color: red }\n"));
        files.write_file(&path, ".new { color: red }\n").expect("the file can change");
        index.file_changed(directory);
        assert_eq!(index.text(&path).as_deref(), Some(".new { color: red }\n"), "{directory}");
        assert_eq!(class_names(&index), ["new".into()], "{directory}");
    }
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

/// What is kept with the version of the styles must not outlive the change.
#[test]
fn a_stylesheet_that_changes_during_the_scan() {
    let files: &'static dyn FS = Box::leak(Box::new(vfstest::from_map(
        [("/p/a.css", "@theme { --color-brand: red }\n")],
        true,
    )));
    let index = Arc::new(OnceLock::<Arc<Index>>::new());
    let seen = Arc::new(OnceLock::new());
    let (scanned, seen_during) = (Arc::clone(&index), Arc::clone(&seen));
    let replacements = wrapvfs::Replacements {
        read_file: Some(Box::new(move |path| {
            let text = files.read_file(path);
            if text.as_ref().is_some_and(|text| text.contains("@theme")) {
                let index = scanned.get().unwrap();
                let before = index.styles_version();
                files.write_file(path, ".card { color: red }\n").expect("the file can change");
                index.file_changed(path);
                let after = index.styles_version();
                assert_ne!(after, before);
                assert_eq!(index.tailwind_files("/p"), [] as [Arc<str>; 0]);
                seen_during.set(after).unwrap();
            }
            // The scan goes on with the old text.
            text
        })),
        ..Default::default()
    };
    let fs = Arc::new(wrapvfs::wrap(files, replacements));
    let index = index.get_or_init(|| Arc::new(Index::new(fs, &["/p".to_string()])));
    index.scan();
    assert_ne!(index.styles_version(), *seen.get().unwrap());
    assert_eq!(index.tailwind_files("/p"), [] as [Arc<str>; 0]);
}

/// An index whose files call `on_read` with the path when they are read.
fn watched_index(
    files: &'static [(&str, &str)],
    on_read: impl Fn(&Arc<Index>, &str) + Send + Sync + 'static,
) -> Arc<Index> {
    let files = vfstest::from_map(files.to_vec(), true);
    let slot = Arc::new(OnceLock::<std::sync::Weak<Index>>::new());
    let own = Arc::clone(&slot);
    let files: &'static dyn FS = Box::leak(Box::new(files));
    let replacements = wrapvfs::Replacements {
        read_file: Some(Box::new(move |path| {
            on_read(&own.get().unwrap().upgrade().unwrap(), path);
            files.read_file(path)
        })),
        ..Default::default()
    };
    let fs = Arc::new(wrapvfs::wrap(files, replacements));
    let index = Arc::new(Index::new(fs, &["/p".to_string()]));
    slot.set(Arc::downgrade(&index)).expect("set once");
    index
}

#[test]
fn a_directory_that_changes_during_the_scan_is_read_once_more_then() {
    let reads = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&reads);
    let files = &[("/p/new/b.css", ".card { color: red }\n"), ("/p/z.css", ".z { color: red }\n")];
    let index = watched_index(files, move |index, path| {
        if path == "/p/new/b.css" {
            counted.fetch_add(1, Ordering::SeqCst);
        } else if counted.load(Ordering::SeqCst) == 0 {
            index.file_changed("/p/new");
            for _ in 0..3 {
                assert_eq!(class_names(index), ["card".into()]);
            }
            assert_eq!(counted.load(Ordering::SeqCst), 1);
        }
    });
    index.scan();
    assert_eq!(reads.load(Ordering::SeqCst), 2);
    assert_eq!(class_names(&index).len(), 2);
    assert_eq!(reads.load(Ordering::SeqCst), 3);
}

/// Notifications are handled one after the other, so one that waits holds up everything.
#[test]
fn a_change_that_is_reported_while_another_is_read() {
    let is_scanned = Arc::new(AtomicBool::new(false));
    let was_scanned = Arc::clone(&is_scanned);
    let (sender, noted) = std::sync::mpsc::channel();
    let index = watched_index(&[("/p/new/b.css", ".card { color: red }\n")], move |index, _| {
        if was_scanned.swap(false, Ordering::SeqCst) {
            let (done, is_done) = std::sync::mpsc::channel();
            let index = Arc::clone(index);
            std::thread::spawn(move || {
                index.file_changed("/p/c.css");
                let _ = done.send(());
            });
            sender.send(is_done.recv_timeout(std::time::Duration::from_secs(5))).unwrap();
        }
    });
    index.scan();
    is_scanned.store(true, Ordering::SeqCst);
    index.file_changed("/p/new");
    assert_eq!(class_names(&index), ["card".into()]);
    assert_eq!(noted.recv().unwrap(), Ok(()));
}

#[test]
fn configurations_that_lead_to_a_package_that_is_replaced() {
    let config = |strict: bool| format!(r#"{{"compilerOptions":{{"strict":{strict}}}}}"#);
    let extends =
        r#"{"extends":"./shared.json","compilerOptions":{"noLib":true},"files":["a.ts"]}"#;
    // The second is a link to a directory that is not in `node_modules`.
    for old in ["node_modules/.pnpm/base@1/node_modules/base", "configs/v1"] {
        let project = Project::new(&[
            (&format!("{old}/tsconfig.json"), &config(false)),
            ("node_modules/base", &format!("link:/p/{old}")),
            ("shared.json", r#"{"extends":"base/tsconfig.json"}"#),
            ("tsconfig.json", extends),
            ("a.ts", "export const a: string = null/*|*/\n"),
        ]);
        assert_eq!(errors(&project), [] as [i32; 0]);
        project.replace_directory("node_modules/base", &[("tsconfig.json", &config(true))], 0);
        assert_eq!(errors(&project), [2322], "{old}");
        project.close();
    }
}

#[test]
fn paths_of_a_configuration_that_is_replaced() {
    let old = "node_modules/.pnpm/base@1/node_modules/base";
    let mut project = Project::new(&[
        (
            &format!("{old}/tsconfig.json"),
            r#"{"compilerOptions":{"paths":{"@lib/*":["/p/lib/*"]}}}"#,
        ),
        ("node_modules/base", &format!("link:/p/{old}")),
        ("tsconfig.json", r#"{"extends":"base/tsconfig.json","compilerOptions":{"noLib":true}}"#),
        ("lib/tools.ts", "export const hammer = 1\n"),
        ("src/app/a.ts", "export const b = hamm/*|*/\n"),
    ]);
    let import = |project: &mut Project| {
        let items = completion(project);
        let item = items.iter().find(|item| item.label == "hammer").expect("it is offered");
        item.label_details.as_ref()?.description.clone()
    };
    assert_eq!(import(&mut project).as_deref(), Some("@lib/tools"));
    project.replace_directory("node_modules/base", &[("tsconfig.json", "{}")], 0);
    assert_eq!(import(&mut project).as_deref(), Some("../../lib/tools"));
    project.close();
}

#[test]
fn a_typescript_that_comes_with_all_packages() {
    let project = Project::new(&[
        ("tsconfig.json", r#"{"compilerOptions":{"noLib":true},"files":["a.ts"]}"#),
        ("node_modules/other/index.d.ts", "export {}\n"),
        ("a.ts", "export const a: string = null/*|*/\n"),
    ]);
    assert_eq!(errors(&project), [2322]);
    let manifest = r#"{"name":"typescript","version":"5.9.3"}"#;
    project.replace_directory("node_modules", &[("typescript/package.json", manifest)], 0);
    assert_eq!(errors(&project), [] as [i32; 0]);
    project.close();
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
