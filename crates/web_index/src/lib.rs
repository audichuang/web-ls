//! Which files define and use the names that stylesheets, markup and scripts share.
//!
//! The index keeps names and offsets, not texts or trees. A query rereads the few files its answer lies in, and
//! reindexes one whose text has changed, so an edit made from an answer never uses stale offsets.

mod script;

use std::collections::VecDeque;
use std::hash::Hasher;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError, RwLock, Weak};

use memchr::memmem;
use rustc_hash::{FxHashMap, FxHashSet, FxHasher};
use tsrs_core::tspath;
use tsrs_vfs::{Entries, FS};
use web_syntax::css::{self, Dialect};
use web_syntax::{Fact, NameKind, Role, Span, html};

pub use script::{
    ScriptFacts, collect as collect_script, css_module_binding, is_css_module, is_plain_script,
    is_relevant,
};

/// Larger files are bundles, not sources.
const MAX_FILE_SIZE: usize = 1 << 20;

const SKIPPED_DIRECTORIES: [&str; 6] =
    ["node_modules", "bower_components", "dist", "build", "out", "coverage"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    Style(Dialect),
    /// HTML, Vue, Svelte and Astro.
    Markup,
    Script,
}

impl FileKind {
    pub fn from_path(path: &str) -> Option<FileKind> {
        let name = &path[path.rfind('/').map_or(0, |i| i + 1)..];
        let extension = &name[name.rfind('.')? + 1..];
        match extension {
            "html" | "htm" | "vue" | "svelte" | "astro" => Some(FileKind::Markup),
            "ts" | "mts" | "cts" if name.contains(".d.") => None,
            "ts" | "tsx" | "js" | "jsx" | "mts" | "cts" | "mjs" | "cjs" => Some(FileKind::Script),
            _ => Dialect::from_extension(extension).map(FileKind::Style),
        }
    }
}

#[derive(Debug)]
struct Import {
    specifier: Box<str>,
    loads: bool,
}

#[derive(Debug)]
pub struct FileFacts {
    pub path: Arc<str>,
    pub kind: FileKind,
    pub facts: Vec<Fact>,
    imports: Vec<Import>,
    /// The classes the file defines are visible only in it, or to scripts that import it.
    local_classes: bool,
    /// A stylesheet that loads Tailwind or has a theme for it.
    is_tailwind: bool,
    hash: u64,
}

impl FileFacts {
    fn new(path: Arc<str>, kind: FileKind, text: &str) -> FileFacts {
        let mut local_classes = false;
        let mut is_tailwind = false;
        let (facts, imports) = match kind {
            FileKind::Style(dialect) => {
                local_classes = is_css_module(&path);
                is_tailwind = ["tailwind", "@theme"]
                    .iter()
                    .any(|name| memmem::find(text.as_bytes(), name.as_bytes()).is_some());
                let sheet = css::parse(text, dialect);
                let imports = sheet
                    .imports
                    .into_iter()
                    .map(|import| Import { specifier: import.specifier, loads: import.loads })
                    .collect();
                (sheet.facts, imports)
            }
            FileKind::Markup => {
                let document = html::parse(text);
                local_classes = path.ends_with(".svelte")
                    || path.ends_with(".astro")
                    || document.styles.iter().any(|style| style.scoped);
                let mut facts = document.facts;
                facts.extend(script::class_expressions(text, &document.class_expressions));
                (facts, loaded(document.imports))
            }
            FileKind::Script => {
                let ScriptFacts { facts, imports } = script::scan(&path, text);
                (facts, loaded(imports))
            }
        };
        FileFacts { path, kind, facts, imports, local_classes, is_tailwind, hash: hash(text) }
    }

    fn defines_class(&self, name: &str) -> bool {
        self.facts.iter().any(|fact| {
            fact.kind == NameKind::Class && fact.role == Role::Definition && *fact.name == *name
        })
    }
}

fn loaded(specifiers: Vec<Box<str>>) -> Vec<Import> {
    specifiers.into_iter().map(|specifier| Import { specifier, loads: true }).collect()
}

fn hash(text: &str) -> u64 {
    let mut hasher = FxHasher::default();
    hasher.write(text.as_bytes());
    hasher.write_usize(text.len());
    hasher.finish()
}

/// Where a name is visible.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scope {
    Workspace,
    /// The classes of one file: a CSS Module or a component with scoped styles.
    File(Arc<str>),
    /// Stylesheets connected by `@use`, `@forward` and `@import` with this one.
    Connected(Arc<str>),
}

/// A name and where it is visible.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Name {
    pub kind: NameKind,
    pub text: Box<str>,
    pub scope: Scope,
}

/// A file's part of a query's answer. The spans are offsets in `text`.
pub struct Occurrences {
    pub path: Arc<str>,
    pub text: Arc<str>,
    pub facts: Vec<Fact>,
}

struct Overlay {
    text: Arc<str>,
    /// Whether `files` lags behind `text`.
    stale: bool,
}

/// Scripts not read yet. Without a stylesheet or markup their class names connect to nothing, and those without JSX
/// need a CSS Module.
#[derive(Default)]
struct Postponed {
    scripts: FxHashSet<Box<str>>,
    has_styles: bool,
    has_modules: bool,
}

impl Postponed {
    /// Notes a file that is not a script.
    fn found(&mut self, path: &str) {
        self.has_styles = true;
        self.has_modules |= is_css_module(path);
    }

    fn is_ready(&self, script: &str) -> bool {
        self.has_styles && (self.has_modules || !is_plain_script(script))
    }

    fn take_ready(&mut self) -> Vec<Box<str>> {
        if !self.has_styles {
            return Vec::new();
        }
        let has_modules = self.has_modules;
        self.scripts.extract_if(|path| has_modules || !is_plain_script(path)).collect()
    }
}

#[derive(Default)]
struct State {
    files: FxHashMap<Arc<str>, Arc<FileFacts>>,
    /// The files that mention a name.
    names: FxHashMap<(NameKind, Box<str>), Vec<Arc<str>>>,
}

impl State {
    fn remove(&mut self, path: &str) {
        let Some(facts) = self.files.remove(path) else {
            return;
        };
        for fact in &facts.facts {
            let key = (fact.kind, fact.name.clone());
            if let Some(paths) = self.names.get_mut(&key) {
                paths.retain(|p| **p != *path);
                if paths.is_empty() {
                    self.names.remove(&key);
                }
            }
        }
    }

    fn insert(&mut self, facts: FileFacts) {
        self.remove(&facts.path);
        for fact in &facts.facts {
            let paths = self.names.entry((fact.kind, fact.name.clone())).or_default();
            // A file's names are inserted together, so a repeated one is at the end.
            if paths.last().is_none_or(|last| *last != facts.path) {
                paths.push(Arc::clone(&facts.path));
            }
        }
        self.files.insert(Arc::clone(&facts.path), Arc::new(facts));
    }
}

/// The texts of files that were read, and that some are not there.
#[derive(Default)]
pub struct Texts(Mutex<FxHashMap<Box<str>, Option<Arc<str>>>>);

pub struct Index {
    fs: Arc<dyn FS>,
    /// The directories of the workspace.
    roots: Vec<String>,
    /// What `keep_texts` returned, while that is used.
    texts: Mutex<Weak<Texts>>,
    /// Counts the changes on disk and the documents that were closed.
    changes: AtomicU32,
    state: RwLock<State>,
    overlays: Mutex<FxHashMap<Box<str>, Overlay>>,
    /// Files and directories changed on disk since the last query.
    changed: Mutex<FxHashSet<Box<str>>>,
    /// Held by the query that reads the changes: another must not answer before these are read, nor read an older text
    /// after them. Apart from `changed`, as a notification must not wait for that. It has what was read during the scan.
    refreshing: Mutex<FxHashSet<Box<str>>>,
    postponed: Mutex<Postponed>,
    scanned: (Mutex<bool>, Condvar),
    closed: AtomicBool,
    /// Counts the changes of stylesheets.
    styles_version: AtomicU32,
    /// Counts the changes of `package.json` files.
    packages_version: AtomicU32,
}

impl Index {
    pub fn new(fs: Arc<dyn FS>, roots: &[String]) -> Index {
        Index {
            fs,
            roots: roots.to_vec(),
            texts: Mutex::default(),
            changes: AtomicU32::new(0),
            state: RwLock::default(),
            overlays: Mutex::default(),
            changed: Mutex::default(),
            refreshing: Mutex::default(),
            postponed: Mutex::default(),
            scanned: (Mutex::new(false), Condvar::new()),
            closed: AtomicBool::new(false),
            styles_version: AtomicU32::new(0),
            packages_version: AtomicU32::new(0),
        }
    }

    /// Indexes the files of the workspace. Runs once, on a thread of its own.
    pub fn scan(&self) {
        self.read_directories(self.roots.iter().cloned().collect());
        self.read_postponed();
        self.finish_scan();
        // The thread ends here, and nothing else would return what it read the files into.
        tsrs_core::memsplit::heap_collect(true);
    }

    fn read_directories(&self, mut queue: VecDeque<String>) {
        let mut seen = FxHashSet::default();
        while let Some(directory) = queue.pop_front() {
            if !seen.insert(directory.clone()) {
                continue;
            }
            let entries = self.fs.get_accessible_entries(&directory);
            for name in &entries.files {
                // Relaxed: only asks the scan to stop early; no other data depends on it.
                if self.closed.load(Ordering::Relaxed) {
                    break;
                }
                let path = tspath::combine_paths(&directory, &[name]);
                let Some(kind) = FileKind::from_path(name) else {
                    continue;
                };
                if self.overlays.lock().unwrap().contains_key(path.as_str()) {
                    continue;
                }
                if kind == FileKind::Script {
                    self.postponed.lock().unwrap().scripts.insert(path.into());
                } else {
                    self.postponed.lock().unwrap().found(&path);
                    self.update(&path);
                }
            }
            queue.extend(
                entries
                    .directories
                    .iter()
                    .filter(|name| !is_skipped(name) && !is_symlink(&entries, name))
                    .map(|name| tspath::combine_paths(&directory, &[name])),
            );
        }
    }

    /// Whether tools keep it for themselves, as in `.cache` or `.git`.
    pub fn is_hidden(&self, path: &str) -> bool {
        self.roots.iter().any(|root| {
            path.strip_prefix(root.trim_end_matches('/')).is_some_and(|rest| rest.contains("/."))
        })
    }

    /// Whether `scan` gets to what is directly in the directory.
    fn is_scanned(&self, directory: &str) -> bool {
        self.roots.iter().any(|root| {
            directory.strip_prefix(root.trim_end_matches('/')).is_some_and(|rest| {
                rest.is_empty() || rest.starts_with('/') && !rest[1..].split('/').any(is_skipped)
            })
        })
    }

    fn read_postponed(&self) {
        let ready = self.postponed.lock().unwrap().take_ready();
        for path in ready {
            // Relaxed: see `scan`.
            if self.closed.load(Ordering::Relaxed) {
                break;
            }
            if !self.overlays.lock().unwrap().contains_key(&path) {
                self.update(&path);
            }
        }
    }

    fn finish_scan(&self) {
        self.styles_version.fetch_add(1, Ordering::Release);
        *self.scanned.0.lock().unwrap() = true;
        self.scanned.1.notify_all();
    }

    /// Waits for `scan`: an answer that has to be complete needs every file.
    pub fn wait_until_scanned(&self) {
        let mut done = self.scanned.0.lock().unwrap();
        while !*done {
            done = self.scanned.1.wait(done).unwrap();
        }
    }

    pub fn close(&self) {
        // Relaxed: see `scan`.
        self.closed.store(true, Ordering::Relaxed);
        self.finish_scan();
    }

    /// A number that is another one after a stylesheet changed, also one of an installed package. Read it before what
    /// is kept with it.
    pub fn styles_version(&self) -> u32 {
        self.refresh();
        self.styles_version.load(Ordering::Acquire)
    }

    /// The same for `package.json` files.
    pub fn packages_version(&self) -> u32 {
        self.packages_version.load(Ordering::Acquire)
    }

    /// The stylesheets in the directory that load Tailwind or have a theme for it.
    pub fn tailwind_files(&self, directory: &str) -> Vec<Arc<str>> {
        self.styles(directory, |file| file.is_tailwind)
    }

    /// The stylesheets in the directory that import others.
    pub fn importing_styles(&self, directory: &str) -> Vec<Arc<str>> {
        self.styles(directory, |file| {
            matches!(file.kind, FileKind::Style(_)) && !file.imports.is_empty()
        })
    }

    fn styles(&self, directory: &str, is_wanted: impl Fn(&FileFacts) -> bool) -> Vec<Arc<str>> {
        self.refresh();
        let state = self.state.read().unwrap();
        let is_inside = |path: &str| {
            path.strip_prefix(directory)
                .is_some_and(|rest| rest.starts_with('/') || directory == "/")
        };
        let files = state.files.values();
        files
            .filter(|file| is_wanted(file) && is_inside(&file.path))
            .map(|file| Arc::clone(&file.path))
            .collect()
    }

    /// The text of an open document replaces the file's.
    pub fn set_overlay(&self, path: &str, text: Arc<str>) {
        self.overlays.lock().unwrap().insert(path.into(), Overlay { text, stale: true });
        self.note(path);
    }

    pub fn remove_overlay(&self, path: &str) {
        self.overlays.lock().unwrap().remove(path);
        self.forget_text(path);
        self.changed.lock().unwrap().insert(path.into());
    }

    pub fn overlay(&self, path: &str) -> Option<Arc<str>> {
        self.overlays.lock().unwrap().get(path).map(|overlay| Arc::clone(&overlay.text))
    }

    /// A file or directory was created, changed or deleted on disk.
    pub fn file_changed(&self, path: &str) {
        let path = path.trim_end_matches('/');
        self.forget_text(path);
        if path.ends_with("/package.json") {
            self.packages_version.fetch_add(1, Ordering::Release);
        }
        // What builds write is not kept: in a workspace without styles no query may ever take it.
        if self.is_scanned(&tspath::get_directory_path(path)) || self.is_scanned(path) {
            self.changed.lock().unwrap().insert(path.into());
        } else if is_style(path) {
            // Others can import it.
            self.styles_version.fetch_add(1, Ordering::Release);
        }
    }

    fn forget_text(&self, path: &str) {
        self.changes.fetch_add(1, Ordering::SeqCst);
        let texts = self.texts.lock().unwrap().upgrade();
        if let Some(texts) = texts {
            let mut texts = texts.0.lock().unwrap();
            // It can be a directory, also one with a name like `chart.js`. Of the files in it nothing is reported.
            if texts.remove(path).flatten().is_none() {
                texts.clear();
            }
        }
    }

    /// The directory of a package was replaced, and with it its `package.json` and stylesheets.
    pub fn packages_changed(&self) {
        self.packages_version.fetch_add(1, Ordering::Release);
    }

    fn note(&self, path: &str) {
        if FileKind::from_path(path).is_some_and(|kind| kind != FileKind::Script) {
            self.postponed.lock().unwrap().found(path);
        }
    }

    pub fn entries(&self, directory: &str) -> Entries {
        self.fs.get_accessible_entries(directory)
    }

    /// The path that links lead to, which is the one that programs have.
    pub fn real_path(&self, path: &str) -> String {
        self.fs.realpath(path)
    }

    pub fn text(&self, path: &str) -> Option<Arc<str>> {
        self.overlay(path).or_else(|| {
            let read = || self.fs.read_file(path).map(Arc::from);
            let texts = self.texts.lock().unwrap().upgrade();
            let Some(texts) = texts else {
                return read();
            };
            if let Some(known) = texts.0.lock().unwrap().get(path) {
                return known.clone();
            }
            let changes = self.changes.load(Ordering::SeqCst);
            let text = read();
            let mut texts = texts.0.lock().unwrap();
            // Otherwise this can be the text from before the change.
            if self.changes.load(Ordering::SeqCst) == changes {
                texts.insert(path.into(), text.clone());
            }
            text
        })
    }

    /// Reads each file only once as long as the result is there: for work that asks for all files again and again.
    pub fn keep_texts(&self) -> Arc<Texts> {
        let mut known = self.texts.lock().unwrap();
        known.upgrade().unwrap_or_else(|| {
            let texts = Arc::default();
            *known = Arc::downgrade(&texts);
            texts
        })
    }

    /// Brings the index up to date with edits. Every query starts with it.
    fn refresh(&self) {
        let mut read_during_scan = self.refreshing.lock().unwrap_or_else(PoisonError::into_inner);
        let is_scanning = !*self.scanned.0.lock().unwrap();
        let mut changed = std::mem::take(&mut *self.changed.lock().unwrap());
        // The scan can still write what it read before a change, so those are read again when it is done.
        if is_scanning {
            read_during_scan.extend(changed.iter().cloned());
        } else {
            changed.extend(std::mem::take(&mut *read_during_scan));
        }
        let mut has_styles = self.read_changed(changed);
        let mut paths: Vec<Box<str>> = Vec::new();
        #[expect(clippy::iter_over_hash_type, reason = "the files are indexed independently")]
        for (path, overlay) in self.overlays.lock().unwrap().iter_mut() {
            if std::mem::take(&mut overlay.stale) {
                paths.push(path.clone());
            }
        }
        for path in &paths {
            self.update(path);
        }
        has_styles |= paths.iter().any(|path| is_style(path));
        if has_styles {
            // After the change itself, so that nobody keeps what was before it.
            self.styles_version.fetch_add(1, Ordering::Release);
        }
        self.read_postponed();
    }

    /// Returns whether stylesheets can be among what changed.
    fn read_changed(&self, changed: FxHashSet<Box<str>>) -> bool {
        let mut has_styles = changed.iter().any(|path| is_style(path));
        let mut paths = Vec::new();
        // Of a directory that is deleted or moved, clients report nothing but the directory itself.
        let mut directories = FxHashSet::default();
        let mut created = VecDeque::new();
        #[expect(clippy::iter_over_hash_type, reason = "the files are indexed independently")]
        for path in changed {
            let parent = tspath::get_directory_path(&path);
            let is_file = self.fs.file_exists(&path);
            if let Some(kind) = FileKind::from_path(&path) {
                let is_scanned = is_file && self.is_scanned(&parent);
                if is_scanned {
                    self.note(&path);
                }
                let mut postponed = self.postponed.lock().unwrap();
                let is_read = kind != FileKind::Script || postponed.is_ready(&path);
                if is_scanned && is_read || self.overlay(&path).is_some() {
                    paths.push(path);
                    continue;
                }
                self.state.write().unwrap().remove(&path);
                if is_scanned {
                    postponed.scripts.insert(path);
                    continue;
                }
                postponed.scripts.remove(&path);
            }
            if self.is_scanned(&path) {
                if !is_file && self.fs.directory_exists(&path) {
                    let name = tspath::get_base_file_name(&path);
                    if !is_symlink(&self.fs.get_accessible_entries(&parent), &name) {
                        created.push_back(path.to_string());
                    }
                }
                directories.insert(path);
            }
        }
        if !directories.is_empty() {
            let is_inside = |path: &str| {
                path.rmatch_indices('/').any(|(at, _)| directories.contains(&path[..at]))
            };
            self.postponed.lock().unwrap().scripts.retain(|path| !is_inside(path));
            // Those on disk are read with the directory, or not at all if it is a link now.
            paths.retain(|path| !is_inside(path) || self.overlay(path).is_some());
            let mut state = self.state.write().unwrap();
            let files: Vec<_> =
                state.files.keys().filter(|path| is_inside(path)).cloned().collect();
            for path in files {
                has_styles |= is_style(&path);
                state.remove(&path);
                if self.overlay(&path).is_some() {
                    paths.push(Box::from(&*path));
                }
            }
        }
        for path in paths {
            self.update(&path);
        }
        has_styles |= !created.is_empty();
        self.read_directories(created);
        has_styles
    }

    fn update(&self, path: &str) {
        let Some(kind) = FileKind::from_path(path) else {
            return;
        };
        let text = self.text(path).filter(|text| text.len() <= MAX_FILE_SIZE);
        let facts = text.map(|text| FileFacts::new(Arc::from(path), kind, &text));
        let mut state = self.state.write().unwrap();
        match facts {
            Some(facts) => state.insert(facts),
            None => state.remove(path),
        }
    }

    pub fn file(&self, path: &str) -> Option<Arc<FileFacts>> {
        self.refresh();
        let file = self.state.read().unwrap().files.get(path).cloned();
        if file.is_some() {
            return file;
        }
        self.update(path);
        self.state.read().unwrap().files.get(path).cloned()
    }

    /// The name at `offset`, with the span it is written in and whether the span is exactly the name.
    pub fn name_at(&self, path: &str, offset: u32) -> Option<(Name, Fact)> {
        let file = self.file(path)?;
        let fact = file
            .facts
            .iter()
            .filter(|fact| fact.span.touches(offset))
            .min_by_key(|fact| fact.span.end - fact.span.start)?;
        Some((self.name_of(&file, fact)?, fact.clone()))
    }

    fn name_of(&self, file: &FileFacts, fact: &Fact) -> Option<Name> {
        let scope = match fact.kind {
            NameKind::Class => match fact.import {
                Some(import) => {
                    Scope::File(self.resolve_indexed(&file.path, import_of(file, import)?)?)
                }
                None if file.local_classes && file.defines_class(&fact.name) => {
                    Scope::File(Arc::clone(&file.path))
                }
                None => Scope::Workspace,
            },
            NameKind::Id | NameKind::CustomProperty | NameKind::Keyframes => Scope::Workspace,
            NameKind::Variable | NameKind::Placeholder | NameKind::Mixin | NameKind::Function => {
                Scope::Connected(Arc::clone(&file.path))
            }
        };
        Some(Name { kind: fact.kind, text: fact.name.clone(), scope })
    }

    /// Every place that defines or uses `name`, by file.
    pub fn occurrences(&self, name: &Name) -> Vec<Occurrences> {
        self.refresh();
        // A file can change on disk without a notification. Its new facts can only add or drop that file, so one
        // more pass is enough unless files keep changing.
        for _ in 0..3 {
            let mut changed = false;
            let result = self
                .matching_facts(name)
                .into_iter()
                .filter_map(|(file, facts)| {
                    let text = self.text(&file.path);
                    if text.as_ref().is_none_or(|text| hash(text) != file.hash) {
                        self.update(&file.path);
                        changed = true;
                    }
                    Some(Occurrences { path: Arc::clone(&file.path), text: text?, facts })
                })
                .collect();
            if !changed {
                return result;
            }
        }
        Vec::new()
    }

    fn matching_facts(&self, name: &Name) -> Vec<(Arc<FileFacts>, Vec<Fact>)> {
        let mut files: Vec<Arc<FileFacts>> = {
            let state = self.state.read().unwrap();
            let key = (name.kind, name.text.clone());
            state
                .names
                .get(&key)
                .into_iter()
                .flatten()
                .filter_map(|path| state.files.get(path).cloned())
                .collect()
        };
        if let Scope::Connected(path) = &name.scope {
            let connected = self.connected(path);
            files.retain(|file| connected.contains(&file.path));
        }
        files.sort_by(|a, b| a.path.cmp(&b.path));
        files
            .into_iter()
            .filter_map(|file| {
                let local = file.local_classes && file.defines_class(&name.text);
                let facts: Vec<Fact> = file
                    .facts
                    .iter()
                    .filter(|fact| (fact.kind, &fact.name) == (name.kind, &name.text))
                    .filter(|fact| match (&name.scope, fact.import) {
                        (_, _) if name.kind != NameKind::Class => true,
                        (Scope::File(target), Some(import)) => import_of(&file, import)
                            .and_then(|specifier| self.resolve_indexed(&file.path, specifier))
                            .is_some_and(|path| path == *target),
                        (Scope::File(target), None) => file.path == *target,
                        (_, Some(_)) => false,
                        (_, None) => !local,
                    })
                    .cloned()
                    .collect();
                (!facts.is_empty()).then_some((file, facts))
            })
            .collect()
    }

    /// The stylesheets that load, or are loaded by, `path`, directly or not.
    fn connected(&self, path: &Arc<str>) -> FxHashSet<Arc<str>> {
        let files: Vec<Arc<FileFacts>> = {
            let state = self.state.read().unwrap();
            state.files.values().filter(|f| f.kind != FileKind::Script).cloned().collect()
        };
        let mut edges: FxHashMap<Arc<str>, Vec<Arc<str>>> = FxHashMap::default();
        for file in &files {
            for import in file.imports.iter().filter(|import| import.loads) {
                if let Some(target) = self.resolve_indexed(&file.path, &import.specifier) {
                    edges.entry(Arc::clone(&file.path)).or_default().push(Arc::clone(&target));
                    edges.entry(target).or_default().push(Arc::clone(&file.path));
                }
            }
        }
        let mut connected = FxHashSet::default();
        let mut stack = vec![Arc::clone(path)];
        while let Some(path) = stack.pop() {
            if connected.insert(Arc::clone(&path)) {
                stack.extend(edges.remove(&path).into_iter().flatten());
            }
        }
        connected
    }

    /// The indexed stylesheet a specifier in `from` refers to.
    pub fn resolve(&self, from: &str, specifier: &str) -> Option<Arc<str>> {
        self.refresh();
        self.resolve_indexed(from, specifier)
    }

    fn resolve_indexed(&self, from: &str, specifier: &str) -> Option<Arc<str>> {
        let state = self.state.read().unwrap();
        let find = |path: &str| {
            candidates(path).into_iter().find_map(|path| {
                state.files.get_key_value(path.as_str()).map(|(path, _)| Arc::clone(path))
            })
        };
        let directory = tspath::get_directory_path(from);
        let found = find(&tspath::resolve_path(&directory, &[specifier]));
        if found.is_some() || specifier.starts_with('.') || specifier.starts_with('/') {
            return found;
        }
        // `@/styles/a.module.css`: the alias is configured in one of several tools. Accept the file the rest of the
        // path names if there is only one.
        let (_, rest) = specifier.split_once('/')?;
        let suffix = format!("/{rest}");
        let mut matches = state.files.keys().filter(|path| path.ends_with(&suffix));
        let only = matches.next()?;
        matches.next().is_none().then(|| Arc::clone(only))
    }

    /// The names of a kind that markup and scripts use, whether a stylesheet has them or not.
    pub fn used_names(&self, kind: NameKind) -> Vec<Box<str>> {
        self.refresh();
        let state = self.state.read().unwrap();
        let mut names: Vec<Box<str>> = state
            .files
            .values()
            .flat_map(|file| &file.facts)
            .filter(|fact| fact.kind == kind && fact.role == Role::Use && fact.import.is_none())
            .map(|fact| fact.name.clone())
            .collect();
        drop(state);
        names.sort_unstable();
        names.dedup();
        names
    }

    /// The TypeScript files without JSX, whether the index has read them or not.
    pub fn plain_scripts(&self) -> Vec<Box<str>> {
        self.refresh();
        let mut paths: Vec<Box<str>> =
            self.postponed.lock().unwrap().scripts.iter().cloned().collect();
        let state = self.state.read().unwrap();
        paths.extend(state.files.keys().map(|path| Box::from(&**path)));
        drop(state);
        paths.retain(|path| is_plain_script(path));
        paths.sort_unstable();
        paths.dedup();
        paths
    }

    /// The indexed stylesheets and markup.
    pub fn documents(&self) -> Vec<Arc<str>> {
        self.refresh();
        let state = self.state.read().unwrap();
        let mut paths: Vec<Arc<str>> = state
            .files
            .values()
            .filter(|file| file.kind != FileKind::Script)
            .map(|file| Arc::clone(&file.path))
            .collect();
        drop(state);
        paths.sort_unstable();
        paths
    }

    /// The definitions in stylesheets whose name contains `part`, which is in lower case, the best matches first.
    pub fn definitions_like(&self, part: &str, limit: usize) -> Vec<(Arc<str>, Fact)> {
        self.refresh();
        let state = self.state.read().unwrap();
        let mut found: Vec<(Arc<str>, Fact)> = state
            .files
            .values()
            .filter(|file| file.kind != FileKind::Script)
            .flat_map(|file| file.facts.iter().map(move |fact| (file, fact)))
            .filter(|(_, fact)| {
                fact.role == Role::Definition && fact.name.to_lowercase().contains(part)
            })
            .map(|(file, fact)| (Arc::clone(&file.path), fact.clone()))
            .collect();
        drop(state);
        found.sort_by(|(a_path, a), (b_path, b)| {
            (a.name.len(), &a.name, a_path, a.span.start).cmp(&(
                b.name.len(),
                &b.name,
                b_path,
                b.span.start,
            ))
        });
        found.truncate(limit);
        found
    }

    /// The indexed files with an extension, such as `.vue`.
    pub fn files_with_extension(&self, extension: &str) -> Vec<Arc<str>> {
        self.refresh();
        let state = self.state.read().unwrap();
        let mut paths: Vec<Arc<str>> =
            state.files.keys().filter(|path| path.ends_with(extension)).cloned().collect();
        drop(state);
        paths.sort_unstable();
        paths
    }

    /// Definitions of a kind, by name, for completion. Classes that only one file can see are left out.
    pub fn defined_names(&self, kind: NameKind, visible_from: &Arc<str>) -> Vec<Box<str>> {
        self.refresh();
        let connected = matches!(
            kind,
            NameKind::Variable | NameKind::Placeholder | NameKind::Mixin | NameKind::Function
        )
        .then(|| self.connected(visible_from));
        let state = self.state.read().unwrap();
        let mut names: Vec<Box<str>> = state
            .files
            .values()
            .filter(|file| {
                file.path == *visible_from
                    || match &connected {
                        Some(connected) => connected.contains(&file.path),
                        None => kind != NameKind::Class || !file.local_classes,
                    }
            })
            .flat_map(|file| &file.facts)
            .filter(|fact| fact.kind == kind && fact.role == Role::Definition)
            .map(|fact| fact.name.clone())
            .collect();
        drop(state);
        names.sort_unstable();
        names.dedup();
        names
    }
}

fn is_style(path: &str) -> bool {
    matches!(FileKind::from_path(path), Some(FileKind::Style(_)))
}

/// Whether `Index::scan` does not enter directories of the name.
fn is_skipped(name: &str) -> bool {
    name.starts_with('.') || SKIPPED_DIRECTORIES.contains(&name)
}

fn is_symlink(entries: &Entries, name: &str) -> bool {
    entries.symlinks.as_ref().is_some_and(|links| links.contains(name))
}

fn import_of(file: &FileFacts, import: u32) -> Option<&str> {
    file.imports.get(import as usize).map(|import| &*import.specifier)
}

/// The files a Sass or CSS specifier can name.
fn candidates(path: &str) -> Vec<String> {
    let (directory, name) = path.rsplit_once('/').unwrap_or(("", path));
    let mut paths = vec![path.to_string(), format!("{directory}/_{name}")];
    for extension in ["scss", "less", "css"] {
        paths.push(format!("{path}.{extension}"));
        paths.push(format!("{directory}/_{name}.{extension}"));
        paths.push(format!("{path}/_index.{extension}"));
        paths.push(format!("{path}/index.{extension}"));
    }
    paths
}

/// The part of `text` in `span`'s node, for showing a definition.
pub fn definition_source(text: &str, kind: FileKind, span: Span) -> Option<String> {
    let (sheet, offset, source) = match kind {
        FileKind::Style(dialect) => (css::parse(text, dialect), 0, text),
        FileKind::Markup => {
            let style = html::parse(text)
                .styles
                .into_iter()
                .find(|style| style.content.touches(span.start))?;
            let source = style.content.text(text);
            (css::parse(source, style.dialect), style.content.start, source)
        }
        FileKind::Script => return None,
    };
    let position = span.start.checked_sub(offset)?;
    let node = sheet.nodes.iter().rev().find(|node| node.range.touches(position))?;
    Some(node.range.text(source).to_string())
}
