//! The components, directives and modules of Angular: those of the project from their decorators, those of packages
//! from the declarations the Angular compiler writes into their types.

use std::sync::{Arc, Mutex};

use rustc_hash::{FxHashMap, FxHashSet};
use tsrs_compiler::Program;
use tsrs_core::json::{self, Value};
use tsrs_core::tspath;
use tsrs_ls::lsconv::file_name_to_document_uri;
use tsrs_lsproto as lsproto;
use web_index::is_plain_script;
use web_mapper::{AngularItem, AngularSelector};
use web_syntax::Span;
use web_syntax::markup::{self, Language};

use crate::Workspace;
use crate::document::Document;
use crate::imports::imports;
use crate::lint::without_comments;
use crate::project::{dependencies, package_of};

/// The command of an item that also edits another file.
pub const EDIT_COMMAND: &str = "web-ls.edit";

/// One alternative of a selector: `button[mat-button]`.
#[derive(Debug, PartialEq, Eq)]
pub struct Selector {
    pub tag: Option<String>,
    pub attributes: Vec<String>,
}

/// Where a class can be imported from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    File(Box<str>),
    Package(Box<str>),
}

/// A component, a directive or a pipe.
pub struct Declaration {
    class: String,
    pub selectors: Vec<Selector>,
    /// The same with all that Angular looks at.
    pub matched_by: Vec<AngularSelector>,
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
    /// Whether it renders the element it is on as a template: `*name`.
    pub is_structural: bool,
    /// Whether a component can import it without a module. None if the version of Angular decides.
    is_standalone: Option<bool>,
    is_component: bool,
    /// The name of a pipe. Pipes have no selectors.
    pub pipe: Option<String>,
    /// The `imports` of a component.
    imports: Vec<Link>,
    origin: Origin,
    /// Where it is declared.
    file: Box<str>,
    export: Exported,
    /// The class that it extends.
    parent: Vec<Link>,
    /// The names of the inputs of its host directives.
    host_inputs: Vec<String>,
    /// Whether it can have inputs that are not known here.
    is_open: bool,
}

/// How the file that declares a class exports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exported {
    Named,
    Default,
    No,
}

/// Whether components are standalone if they do not say so, by the types of `@angular/core`: this function is as new as
/// that default.
pub fn is_standalone_by_default(core: &str) -> bool {
    core.contains("linkedSignal")
}

#[derive(Default)]
struct Facts {
    /// What the files `export * from`: the paths of both like in `Link`.
    reexported: Vec<(String, Vec<String>)>,
    declarations: Vec<Arc<Declaration>>,
    /// The files that components name in `templateUrl`.
    templates: Vec<(String, Arc<Declaration>)>,
    modules: Vec<Arc<Module>>,
}

/// A module, or another name for classes: a list of them, or an alias.
pub struct Module {
    name: String,
    /// Whether it is an `NgModule`.
    is_module: bool,
    /// Whether it is only another name for others.
    is_alias: bool,
    declarations: Vec<Link>,
    imports: Vec<Link>,
    exports: Vec<Link>,
    origin: Origin,
    file: Box<str>,
    export: Exported,
}

/// What an item of a list names.
struct Link {
    /// The name that it has in the module.
    name: String,
    /// The name of it if the module is not found.
    local: String,
    /// The path of the module without its extension, or the name of a package's.
    module: String,
    /// Whether it is a name in the file itself, exported or not.
    is_own: bool,
}

/// A module that a file names, like in `Link`.
fn module_of(path: &str, name: &str) -> String {
    if name.starts_with('.') {
        stem(&tspath::resolve_path(&tspath::get_directory_path(path), &[name])).to_string()
    } else {
        name.to_string()
    }
}

fn links(path: &str, items: &[AngularItem]) -> Vec<Link> {
    let link = |mut item: &AngularItem| {
        while let AngularItem::Call(module, _) = item {
            item = module;
        }
        let local = item.name()?.to_string();
        Some(match item {
            AngularItem::Imported { module, name, .. } => {
                Link { name: name.clone(), local, module: module_of(path, module), is_own: false }
            }
            _ => Link { name: local.clone(), local, module: stem(path).to_string(), is_own: true },
        })
    };
    items.iter().filter_map(link).collect()
}

/// The path of a module without what an import of it can leave out.
fn stem(path: &str) -> &str {
    let extensions = [".d.ts", ".d.mts", ".ts", ".mts", ".js", ".mjs"];
    let stem = extensions.iter().find_map(|extension| path.strip_suffix(extension)).unwrap_or(path);
    stem.strip_suffix("/index").unwrap_or(stem)
}

/// The packages of a project, as long as its manifests are the same.
struct Installed {
    manifests: String,
    facts: Arc<Facts>,
    /// Whether components are by default. None without the types of Angular.
    is_standalone: Option<bool>,
}

#[derive(Default)]
pub struct Cache {
    pub names: crate::angular_names::Cache,
    /// The TypeScript files of the project; those without declarations have none.
    scripts: Mutex<FxHashMap<Box<str>, Option<Arc<Facts>>>>,
    /// The components of template files. None until they are asked for, and after a script changed.
    templates: Mutex<Option<FxHashMap<String, Arc<Declaration>>>>,
    installed: Mutex<FxHashMap<Box<str>, Arc<Installed>>>,
}

impl Cache {
    pub fn file_changed(&self, path: &str) {
        if is_plain_script(path) {
            self.scripts.lock().unwrap().remove(path);
            *self.templates.lock().unwrap() = None;
        }
    }
}

/// The text up to the bracket that closes the one before it. Strings can hold anything.
fn balanced(text: &str) -> Option<&str> {
    let mut depth = 0;
    let mut quote = None;
    let mut is_escaped = false;
    for (i, c) in text.char_indices() {
        if let Some(open) = quote {
            // A string ends with its line, so an apostrophe in a comment does no harm beyond it.
            if !is_escaped && c == open || c == '\n' && open != '`' {
                quote = None;
            }
            is_escaped = c == '\\' && !is_escaped;
            continue;
        }
        match c {
            '"' | '\'' | '`' => quote = Some(c),
            '(' | '[' | '{' | '<' => depth += 1,
            '>' if text[..i].ends_with('=') => {}
            ')' | ']' | '}' | '>' if depth == 0 => return Some(&text[..i]),
            ')' | ']' | '}' | '>' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// The content of the string that the text starts with.
fn string(text: &str) -> Option<&str> {
    let quote = text.chars().next().filter(|c| matches!(c, '"' | '\'' | '`'))?;
    text[1..].split(quote).next()
}

/// The identifier the text starts with.
fn identifier(text: &str) -> &str {
    let is_name = |c: char| c.is_alphanumeric() || matches!(c, '_' | '$');
    &text[..text.find(|c| !is_name(c)).unwrap_or(text.len())]
}

impl Facts {
    /// Adds what a file declares.
    fn add(&mut self, path: &str, text: &str, origin: impl Fn() -> Origin) {
        let found = web_mapper::angular_facts(path, text);
        // Lists cannot use what is only a type.
        let exports = || found.exports.iter().filter(|(name, _)| !found.types.contains(name));
        let exported = |name: &str| {
            let is_own = |item: &AngularItem| matches!(item, AngularItem::Own(own) if own == name);
            let mut aliases = exports().filter(|(_, item)| is_own(item));
            match aliases.clone().any(|(alias, _)| alias == name) {
                true => Exported::Named,
                false if aliases.any(|(alias, _)| alias == "default") => Exported::Default,
                false => Exported::No,
            }
        };
        self.modules.extend(found.groups.iter().map(|group| {
            Arc::new(Module {
                name: group.name.clone(),
                is_module: group.is_module,
                is_alias: false,
                declarations: links(path, &group.declarations),
                imports: links(path, &group.imports),
                exports: links(path, &group.exports),
                origin: origin(),
                file: path.into(),
                export: exported(&group.name),
            })
        }));
        for (alias, item) in exports() {
            if !matches!(item, AngularItem::Own(name) if name == alias) {
                self.modules.push(Arc::new(Module {
                    name: alias.clone(),
                    is_module: false,
                    is_alias: true,
                    declarations: Vec::new(),
                    imports: Vec::new(),
                    exports: links(path, std::slice::from_ref(item)),
                    origin: origin(),
                    file: path.into(),
                    export: Exported::Named,
                }));
            }
        }
        if !found.reexported.is_empty() {
            let modules = found.reexported.iter().filter(|own| !found.type_modules.contains(own));
            let modules = modules.map(|module| module_of(path, module));
            self.reexported.push((stem(path).to_string(), modules.collect()));
        }
        // Those with this letter are not for others.
        for class in found.classes.into_iter().filter(|class| !class.name.starts_with('ɵ')) {
            let selectors = class.selectors.iter().filter_map(Selector::of).collect();
            let declaration = Arc::new(Declaration {
                export: exported(&class.name),
                parent: links(path, class.parent.as_slice()),
                host_inputs: class
                    .hosts
                    .into_iter()
                    .flat_map(|host| host.inputs)
                    .map(|(public, _)| public)
                    .collect(),
                is_open: class.is_open,
                class: class.name,
                selectors,
                matched_by: class.selectors,
                inputs: class.inputs.into_iter().map(|(public, _)| public).collect(),
                outputs: class.outputs,
                is_structural: class.is_structural,
                is_standalone: class.is_standalone,
                is_component: class.is_component,
                pipe: class.pipe,
                imports: links(path, &class.imports),
                origin: origin(),
                file: path.into(),
            });
            let template = class.template.map(|template| (template, Arc::clone(&declaration)));
            self.templates.extend(template);
            self.declarations.push(declaration);
        }
    }
}

fn class_after(text: &str) -> &str {
    text.split_once("class ").map_or("", |(_, rest)| identifier(rest.trim_start()))
}

/// The files that the `types` of a package name.
fn type_files(manifest: &Value, files: &mut Vec<String>) {
    let Value::Object(members) = manifest else {
        return;
    };
    for (key, value) in members {
        match value {
            Value::String(path) if matches!(key, "types" | "typings") => {
                if !path.contains('*') {
                    files.push(path.clone());
                }
            }
            Value::Object(_) => type_files(value, files),
            _ => {}
        }
    }
}

/// What a template can use, and what it could use after an import.
#[derive(Default)]
pub struct Scope {
    pub available: Vec<Arc<Declaration>>,
    pub importable: Vec<Arc<Declaration>>,
    /// The file and the class of the component.
    pub own: (Box<str>, String),
    /// The modules that seem to declare it, or none if it is standalone.
    pub owners: Vec<(Box<str>, String)>,
    /// The modules that export a declaration or another module, by the address of that.
    exporters: FxHashMap<usize, Vec<Arc<Module>>>,
    /// Whether components are standalone if they do not say so.
    is_standalone: bool,
    /// All that there is.
    facts: Vec<Arc<Facts>>,
}

/// A project of an Nx workspace.
#[derive(Clone, PartialEq, Eq)]
struct NxProject {
    directory: Arc<str>,
    is_application: bool,
}

impl NxProject {
    fn new(directory: &str, config: &Value) -> Option<Self> {
        let Value::Object(members) = config else {
            return None;
        };
        let Some(Value::String(kind)) = members.get("projectType") else {
            return None;
        };
        Some(NxProject { directory: directory.into(), is_application: *kind == "application" })
    }
}

/// What a list has.
enum Entry<'a> {
    Declaration(&'a Arc<Declaration>),
    Module(&'a Arc<Module>),
}

/// The declarations and modules of a project and its packages.
#[derive(Default)]
pub struct Entries<'a> {
    by_name: FxHashMap<&'a str, Vec<Entry<'a>>>,
    /// What files `export * from`.
    reexported: FxHashMap<&'a str, &'a [String]>,
    /// The other names under which files export a class, by its name.
    aliases: FxHashMap<&'a str, Vec<&'a str>>,
}

impl Entry<'_> {
    fn origin(&self) -> (&Origin, &str) {
        match self {
            Entry::Declaration(own) => (&own.origin, &own.file),
            Entry::Module(own) => (&own.origin, &own.file),
        }
    }

    /// Whether it is another name for others, and how its file exports it.
    fn export(&self) -> (bool, Exported) {
        match self {
            Entry::Declaration(own) => (false, own.export),
            Entry::Module(own) => (own.is_alias, own.export),
        }
    }
}

impl<'a> Entries<'a> {
    fn new(all: impl Iterator<Item = &'a Arc<Facts>>) -> Self {
        let mut entries = Entries::default();
        for facts in all {
            let reexported = facts.reexported.iter().map(|(file, modules)| (&**file, &**modules));
            entries.reexported.extend(reexported);
            for own in &facts.declarations {
                entries.by_name.entry(&own.class).or_default().push(Entry::Declaration(own));
            }
            for own in &facts.modules {
                entries.by_name.entry(&own.name).or_default().push(Entry::Module(own));
                if own.is_alias && own.export == Exported::Named {
                    for link in own.exports.iter().filter(|link| link.local != own.name) {
                        entries.aliases.entry(&link.local).or_default().push(&own.name);
                    }
                }
            }
        }
        entries
    }

    /// What a link leads to. Modules in different files can have the same name, and short names of what the files of a
    /// package share are used again in each: the file decides. If it is not known, such as with `paths`, it is all with the
    /// name in the same package or in the project.
    fn find(&self, link: &Link) -> Vec<&Entry<'a>> {
        let exact = self.find_in_file(link);
        if !exact.is_empty() {
            return exact;
        }
        let named = self.by_name.get(&*link.local).map_or(&[][..], |own| own).iter();
        let package = match link.module.rsplit_once("/node_modules/") {
            Some((_, path)) => Some(package_of(path)),
            None if link.module.starts_with('/') => None,
            None => Some(package_of(&link.module)),
        };
        let is_of = |own: &&Entry, package: Option<&str>| match own.origin().0 {
            Origin::Package(name) => package == Some(&**name),
            Origin::File(_) => package.is_none(),
        };
        let of_package: Vec<_> = named.clone().filter(|own| is_of(own, package)).collect();
        // `@app/card` can be a path of the project.
        if of_package.is_empty() && !link.module.starts_with('/') {
            return named.filter(|own| is_of(own, None)).collect();
        }
        of_package
    }

    /// What the file of a link has, or those that it exports all from.
    fn find_in_file(&self, link: &Link) -> Vec<&Entry<'a>> {
        let named = self.by_name.get(&*link.name).map_or(&[][..], |own| own).iter();
        let mut files = vec![&*link.module];
        let mut at = 0;
        while let Some(&file) = files.get(at) {
            let is_named = |own: &&Entry| {
                let (is_alias, export) = own.export();
                let is_visible = if link.is_own { !is_alias } else { export == Exported::Named };
                let (origin, path) = own.origin();
                // Packages export what their other entry points have by the name of those.
                let is_there = match origin {
                    Origin::Package(name) if !file.starts_with('/') => **name == *package_of(file),
                    _ => stem(path) == file,
                };
                is_there && is_visible
            };
            let found: Vec<_> = named.clone().filter(is_named).collect();
            // `export *` leaves this one out.
            if !found.is_empty() || link.is_own || link.name == "default" {
                return found;
            }
            at += 1;
            for module in self.reexported.get(file).copied().unwrap_or_default() {
                if !files.contains(&&**module) {
                    files.push(module);
                }
            }
        }
        Vec::new()
    }

    /// Whether a declaration has an input, its own or of a class that it extends or a host directive.
    pub fn has_input(&self, declaration: &Declaration, name: &str) -> bool {
        let mut queue = vec![declaration];
        let mut seen: FxHashSet<usize> = FxHashSet::default();
        let token = format!("[{name}]");
        while let Some(own) = queue.pop() {
            if !seen.insert(std::ptr::from_ref(own).addr()) {
                continue;
            }
            // Its selector says enough if its inputs cannot be read.
            let is_named = || own.matched_by.iter().any(|one| one.tokens.contains(&token));
            if own.inputs.iter().chain(&own.host_inputs).any(|input| input == name)
                || own.is_open && is_named()
            {
                return true;
            }
            for entry in own.parent.iter().flat_map(|link| self.find(link)) {
                if let Entry::Declaration(parent) = entry {
                    queue.push(parent);
                }
            }
        }
        false
    }

    /// The names that files could export a class under, its own first.
    pub fn names(&self, class: &'a str) -> Vec<&'a str> {
        let mut names = vec![class];
        let mut at = 0;
        while let Some(name) = names.get(at) {
            for other in self.aliases.get(name).into_iter().flatten() {
                if !names.contains(other) {
                    names.push(other);
                }
            }
            at += 1;
        }
        names
    }

    /// Whether what a module exports is known without the program. A name behind `paths` can be that of several classes.
    pub fn is_clear(&self, way: &Way) -> bool {
        let named = self.by_name.get(way.class).into_iter().flatten();
        named.filter(|own| own.origin().1 == way.file).all(|own| match own {
            Entry::Module(own) => own
                .exports
                .iter()
                .all(|link| !self.find_in_file(link).is_empty() || self.find(link).len() < 2),
            Entry::Declaration(_) => true,
        })
    }

    /// Whether a file seems to export the class of a way under a name, as a value. The program knows better, if it has the
    /// file.
    pub fn has(&self, file: &str, name: &str, way: &Way) -> bool {
        // The files of a package can go through a link.
        let split = |path| str::rsplit_once(path, "/node_modules/");
        let path = match (split(way.file), split(file)) {
            (Some((directory, _)), Some((_, inside))) => {
                format!("{directory}/node_modules/{inside}")
            }
            _ => file.to_string(),
        };
        let name = name.to_string();
        let module = stem(&path).to_string();
        let link = Link { local: name.clone(), name, module, is_own: false };
        !self.find_in_file(&link).is_empty()
            && self.all_of(std::slice::from_ref(&link)).into_iter().any(|own| {
                let class = match own {
                    Entry::Declaration(own) => &own.class,
                    Entry::Module(own) => &own.name,
                };
                class == way.class && own.origin().1 == way.file
            })
    }

    /// What a list has, with what is in lists that are constants.
    fn all_of<'l>(&'l self, links: &'l [Link]) -> Vec<&'l Entry<'a>> {
        let mut queue: Vec<&Link> = links.iter().collect();
        let mut lists: FxHashSet<usize> = FxHashSet::default();
        let mut found = Vec::new();
        while let Some(link) = queue.pop() {
            for entry in self.find(link) {
                match entry {
                    Entry::Module(list) if !list.is_module => {
                        if lists.insert(Arc::as_ptr(list).addr()) {
                            queue.extend(&list.exports);
                        }
                    }
                    _ => found.push(entry),
                }
            }
        }
        found
    }
}

/// One way to get a declaration into a scope: the class to import, which is its own or that of a module.
#[derive(Clone, Copy)]
pub struct Way<'a> {
    pub class: &'a str,
    pub file: &'a str,
    pub origin: &'a Origin,
    pub export: Exported,
    /// The place in the list of the module that this one exports, if it is not for the declaration itself. It is only
    /// needed if that one cannot be imported.
    pub instead_of: Option<usize>,
}

impl Way<'_> {
    /// Whether the class is one that a package has only for its own, like those that `FormsModule` exports.
    pub fn is_internal(&self) -> bool {
        self.class.starts_with('ɵ')
    }
}

impl Scope {
    /// What to show with one of `importable`: its class, and its file with as many directories as tell it from another that
    /// would look the same.
    pub fn title(&self, declaration: &Declaration) -> String {
        let Declaration { class, origin, .. } = declaration;
        let mut shown = declaration.origin();
        if let Origin::File(path) = origin {
            let others = self.available.iter().chain(&self.importable).filter(|own| {
                own.class == *class
                    && own.origin != *origin
                    && own.origin() == shown
                    && own.has_name_of(declaration)
            });
            let others: Vec<&str> = others.map(|own| own.file()).collect();
            let mut ends = path.rmatch_indices('/').map(|(at, _)| &path[at..]);
            let end = ends.find(|end| !others.iter().any(|own| own.ends_with(end)));
            shown = end.map_or(path, |end| &end[1..]);
        }
        format!("{class} ({shown})")
    }

    pub fn entries(&self) -> Entries<'_> {
        Entries::new(self.facts.iter())
    }

    /// The ways to import a declaration, the most direct first.
    pub fn ways<'a>(&'a self, declaration: &'a Declaration) -> Vec<Way<'a>> {
        let mut ways = Vec::new();
        if declaration.is_standalone.unwrap_or(self.is_standalone) {
            let Declaration { class, file, origin, export, .. } = declaration;
            ways.push(Way { class, file, origin, export: *export, instead_of: None });
        }
        let mut seen: FxHashSet<usize> = FxHashSet::default();
        let mut queue = vec![(std::ptr::from_ref(declaration).addr(), None)];
        let mut at = 0;
        while let Some(&(address, instead_of)) = queue.get(at) {
            at += 1;
            for module in self.exporters.get(&address).into_iter().flatten() {
                let address = Arc::as_ptr(module).addr();
                if !seen.insert(address) {
                    continue;
                }
                let Module { name, file, origin, export, .. } = &**module;
                if !self.owners.iter().any(|own| own.0 == *file && own.1 == *name) {
                    queue.push((address, Some(ways.len())));
                    ways.push(Way { class: name, file, origin, export: *export, instead_of });
                }
            }
        }
        ways
    }
}

impl Workspace {
    fn scripts(&self) -> Vec<Arc<Facts>> {
        let read = |path: &str| {
            let text = self.index.text(path)?;
            // Other files can lead to those that have it.
            let has = |part: &str| memchr::memmem::find(text.as_bytes(), part.as_bytes()).is_some();
            let has_list = || has("export const") && has("[");
            if !has("@angular/") && !has("export *") && !has("export {") && !has_list() {
                return None;
            }
            let mut facts = Facts::default();
            facts.add(path, &text, || Origin::File(path.into()));
            let is_empty = facts.declarations.is_empty()
                && facts.modules.is_empty()
                && facts.reexported.is_empty();
            (!is_empty).then(|| Arc::new(facts))
        };
        let paths = self.index.plain_scripts();
        let mut known = self.libraries.angular.scripts.lock().unwrap();
        paths
            .into_iter()
            .filter(|path| !path.ends_with(".spec.ts"))
            .filter_map(|path| known.entry(path).or_insert_with_key(|path| read(path)).clone())
            .collect()
    }

    /// Whether a manifest above the file lists Angular.
    pub(crate) fn uses_angular(&self, path: &str) -> bool {
        path.rmatch_indices('/').any(|(at, _)| {
            let manifest = self.index.text(&format!("{}/package.json", &path[..at]));
            manifest.is_some_and(|text| text.contains("\"@angular/core\""))
        })
    }

    /// The component that names the file in `templateUrl`. Of several it is the one with the name of the template, as
    /// in the program (`web_mapper::angular_types`).
    pub(crate) fn component_of(&self, template: &str) -> Option<Arc<Declaration>> {
        if !self.uses_angular(template) {
            return None;
        }
        // The component can be in any script, and this decides who answers for the file.
        self.index.wait_until_scanned();
        let mut known = self.libraries.angular.templates.lock().unwrap();
        let components = known.get_or_insert_with(|| {
            let mut components: FxHashMap<String, Arc<Declaration>> = FxHashMap::default();
            for (template, declaration) in self.scripts().iter().flat_map(|facts| &facts.templates) {
                let is_own = |declaration: &Declaration| matches!(&declaration.origin, Origin::File(path) if path.strip_suffix(".ts") == template.strip_suffix(".html"));
                if components.get(template).is_none_or(|known| !is_own(known) && is_own(declaration)) {
                    components.insert(template.clone(), Arc::clone(declaration));
                }
            }
            components
        });
        components.get(template).cloned()
    }

    /// Reads the types of the packages that a directory's manifests list, unless they are known.
    fn installed(&self, from: &str) -> Arc<Installed> {
        let mut directories = vec![tspath::get_directory_path(from)];
        loop {
            let parent = tspath::get_directory_path(directories.last().expect("it is not empty"));
            if directories.last() == Some(&parent) {
                break;
            }
            directories.push(parent);
        }
        let read = |directory: &str, name: &str| {
            self.index.text(&tspath::combine_paths(directory, &[name, "package.json"]))
        };
        let mut manifests = String::new();
        let mut names = Vec::new();
        let mut owner = None;
        for directory in &directories {
            if let Some(text) = read(directory, "") {
                owner.get_or_insert(&**directory);
                names.extend(dependencies(&text, &["dependencies", "devDependencies"]));
                manifests.push_str(&text);
            }
        }
        let owner = owner.unwrap_or_default();
        let known = &self.libraries.angular.installed;
        if let Some(found) = known.lock().unwrap().get(owner)
            && found.manifests == manifests
        {
            return Arc::clone(found);
        }
        let mut facts = Facts::default();
        let mut is_standalone = None;
        names.sort_unstable();
        names.dedup();
        for name in names {
            let package = directories.iter().find_map(|directory| {
                let directory = tspath::combine_paths(directory, &["node_modules", &name]);
                Some((read(&directory, "")?, directory))
            });
            let Some((manifest, directory)) = package else {
                continue;
            };
            let Ok(manifest_value) = json::unmarshal(&manifest) else {
                continue;
            };
            if !manifest.contains("\"@angular/core\"") {
                continue;
            }
            let mut files = Vec::new();
            type_files(&manifest_value, &mut files);
            let mut queue: Vec<String> =
                files.iter().map(|file| tspath::resolve_path(&directory, &[file])).collect();
            let mut seen: FxHashSet<String> = queue.iter().cloned().collect();
            while let Some(file) = queue.pop() {
                let Some(text) = self.index.text(&file) else {
                    continue;
                };
                if name == "@angular/core" {
                    *is_standalone.get_or_insert(false) |= is_standalone_by_default(&text);
                }
                facts.add(&file, &text, || Origin::Package(name.as_str().into()));
                // The parts that entry points share.
                let directory = tspath::get_directory_path(&file);
                for (at, _) in text.match_indices("from '.").chain(text.match_indices("from \".")) {
                    let Some(specifier) = string(&text[at + "from ".len()..]) else {
                        continue;
                    };
                    let path = tspath::resolve_path(&directory, &[specifier]);
                    let path = path.strip_suffix(".js").unwrap_or(&path);
                    for path in [format!("{path}.d.ts"), format!("{path}/index.d.ts")] {
                        if seen.insert(path.clone()) {
                            queue.push(path);
                        }
                    }
                }
            }
        }
        let installed = Arc::new(Installed { manifests, facts: Arc::new(facts), is_standalone });
        known.lock().unwrap().insert(owner.into(), Arc::clone(&installed));
        installed
    }

    /// What the component of a template has in its scope, and what it could import. Of several components of a template
    /// file it is the one that the problems are about if there is a program.
    pub(crate) fn angular_scope(
        &self,
        document: &Document,
        offset: u32,
        program: Option<&'static Program>,
    ) -> Scope {
        let template = &*document.path;
        let component =
            format!("{}.ts", template.trim_end_matches(".html").trim_end_matches(".ts"));
        // A script can have several components; the template is in the decorator before the class.
        let class = document.inline.as_ref().and_then(|(_, script)| {
            let decorator = "@Component(";
            let start = script[..offset as usize].rfind(decorator)? + decorator.len();
            let object = balanced(&script[start..])?;
            Some(class_after(&script[start + object.len()..]))
        });
        let scripts = self.scripts();
        let installed = self.installed(template);
        let all = || scripts.iter().chain(std::iter::once(&installed.facts));
        let is_own = |declaration: &&Arc<Declaration>| {
            matches!(&declaration.origin, Origin::File(path) if **path == *component)
                && declaration.pipe.is_none()
                && class.is_none_or(|class| class == declaration.class)
        };
        // A template file belongs to the component that names it, wherever that is.
        let owner = program
            .filter(|_| document.inline.is_none())
            .and_then(|program| self.angular_reader(program).owner(template, &mut None));
        let mut declarations = scripts.iter().flat_map(|facts| &facts.declarations);
        let own = if let Some((file, class)) = owner {
            declarations.find(|own| *own.file == *file.file_name() && own.class == class).cloned()
        } else {
            let named = if document.inline.is_none() { self.component_of(template) } else { None };
            named.or_else(|| declarations.find(is_own).cloned())
        };
        let Some(own) = own else {
            return Scope::default();
        };
        let Origin::File(component) = &own.origin else {
            return Scope::default();
        };
        let entries = Entries::new(all());
        let declares = |module: &&Arc<Module>| {
            let mut declared = entries.all_of(&module.declarations).into_iter();
            declared
                .any(|entry| matches!(entry, Entry::Declaration(found) if Arc::ptr_eq(found, &own)))
        };
        let by_default = installed.is_standalone.unwrap_or(true);
        let is_standalone = own.is_standalone.unwrap_or(by_default);
        let modules = scripts.iter().flat_map(|facts| &facts.modules);
        let owners: Vec<&Arc<Module>> = modules
            .filter(|module| !is_standalone && module.is_module && declares(module))
            .collect();
        let mut queue: Vec<&Link> = match owners.first() {
            Some(module) => module.declarations.iter().chain(&module.imports).collect(),
            None => own.imports.iter().collect(),
        };
        let mut seen: FxHashSet<usize> = FxHashSet::default();
        while let Some(link) = queue.pop() {
            for entry in entries.find(link) {
                match entry {
                    Entry::Declaration(found) => {
                        seen.insert(Arc::as_ptr(found).addr());
                    }
                    Entry::Module(found) => {
                        if seen.insert(Arc::as_ptr(found).addr()) {
                            queue.extend(&found.exports);
                        }
                    }
                }
            }
        }

        let mut scope = Scope { is_standalone: by_default, ..Default::default() };
        scope.facts = all().cloned().collect();
        scope.own = (component.clone(), own.class.clone());
        scope.owners = owners.iter().map(|own| (own.file.clone(), own.name.clone())).collect();
        // An application of an Nx workspace has nothing for others. What else the program lacks can be imported, such as from
        // a library that nothing uses yet.
        let nx = program.and_then(|program| Some((program, self.nx_root(component)?)));
        let mut projects = nx.map_or_default(|(_, root)| self.nx_projects(root));
        let mut project_of =
            |path: &str| self.nx_project(tspath::get_directory_path(path), &mut projects);
        let own_project = nx.and_then(|_| project_of(component));
        let mut is_elsewhere = |origin: &Origin| {
            let (Some((program, root)), Origin::File(path)) = (nx, origin) else {
                return false;
            };
            program.get_source_file(path).is_none()
                && path.strip_prefix(root).is_some_and(|path| path.starts_with('/'))
                && project_of(path)
                    .is_some_and(|other| other.is_application && Some(other) != own_project)
        };
        for module in all().flat_map(|facts| &facts.modules) {
            if !module.is_module || is_elsewhere(&module.origin) {
                continue;
            }
            for entry in entries.all_of(&module.exports) {
                let address = match entry {
                    Entry::Declaration(found) => Arc::as_ptr(found).addr(),
                    Entry::Module(found) => Arc::as_ptr(found).addr(),
                };
                scope.exporters.entry(address).or_default().push(Arc::clone(module));
            }
        }
        let can_import = is_standalone || !owners.is_empty();
        let is_known = program.is_some_and(|own| own.get_source_file(component).is_some());
        for declaration in all().flat_map(|facts| &facts.declarations) {
            let address = Arc::as_ptr(declaration).addr();
            // The names of modules in `paths` can lead to several, and the program knows which one it has.
            if seen.contains(&address) {
                if !is_known || !is_elsewhere(&declaration.origin) {
                    scope.available.push(Arc::clone(declaration));
                }
            } else if can_import
                && !Arc::ptr_eq(declaration, &own)
                && (declaration.is_standalone.unwrap_or(by_default)
                    || scope.exporters.contains_key(&address))
                && !is_elsewhere(&declaration.origin)
            {
                scope.importable.push(Arc::clone(declaration));
            }
        }
        scope
    }

    /// The directory of the Nx workspace that a file is in.
    fn nx_root<'a>(&self, path: &'a str) -> Option<&'a str> {
        let mut directories = path.rmatch_indices('/').map(|(at, _)| &path[..at]);
        directories.find(|directory| self.index.text(&format!("{directory}/nx.json")).is_some())
    }

    /// What is known of the directories of an Nx workspace without a look into them: nothing outside is of it, and
    /// `angular.json` can list projects that have no file of their own.
    fn nx_projects(&self, root: &str) -> FxHashMap<String, Option<NxProject>> {
        let mut known = FxHashMap::default();
        known.insert(tspath::get_directory_path(root), None);
        let Some(Value::Object(config)) = self.read_json(&format!("{root}/angular.json")) else {
            return known;
        };
        let Some(Value::Object(projects)) = config.get("projects") else {
            return known;
        };
        for (_, project) in projects {
            if let Value::Object(members) = project
                && let Some(Value::String(directory)) = members.get("root")
            {
                let directory = tspath::resolve_path(root, &[directory]);
                let directory = directory.trim_end_matches('/');
                let own = self.nx_project_in(directory);
                let own = own.or_else(|| NxProject::new(directory, project));
                known.insert(directory.to_string(), own);
            }
        }
        known
    }

    /// The project that has a directory: the closest one around it that says what it is.
    fn nx_project(
        &self,
        directory: String,
        known: &mut FxHashMap<String, Option<NxProject>>,
    ) -> Option<NxProject> {
        if let Some(found) = known.get(&directory) {
            return found.clone();
        }
        let found = self.nx_project_in(&directory).or_else(|| {
            let parent = tspath::get_directory_path(&directory);
            if parent == directory { None } else { self.nx_project(parent, known) }
        });
        known.insert(directory, found.clone());
        found
    }

    /// The project that the file in a directory is for. Other tools have files with this name, too.
    fn nx_project_in(&self, directory: &str) -> Option<NxProject> {
        NxProject::new(directory, &self.read_json(&format!("{directory}/project.json"))?)
    }

    fn read_json(&self, path: &str) -> Option<Value> {
        json::unmarshal(&without_comments(&self.index.text(path)?)).ok()
    }
}

/// What the components of a document can use. All but scripts have one component.
struct Scopes<'a> {
    workspace: &'a Workspace,
    document: &'a Document,
    known: FxHashMap<Option<u32>, Scope>,
}

impl<'a> Scopes<'a> {
    fn new(workspace: &'a Workspace, document: &'a Document) -> Self {
        Scopes { workspace, document, known: FxHashMap::default() }
    }

    fn at(&mut self, offset: u32) -> &Scope {
        let inline = self.document.inline.as_ref();
        let template = inline.and_then(|(inline, _)| inline.at(offset)).map(|part| part.start);
        self.known
            .entry(template)
            .or_insert_with(|| self.workspace.angular_scope(self.document, offset, None))
    }
}

/// The names of the pipes in the expressions of a template.
fn pipes(document: &Document) -> Vec<Span> {
    let text = &*document.text;
    let mut expressions = Vec::new();
    let mut pos = 0;
    while let Some(open) = text[pos..].find("{{").map(|at| pos + at + 2) {
        let end = text[open..].find("}}").map_or(text.len(), |at| open + at);
        expressions.push(Span::new(open, end));
        pos = end;
    }
    let tree = markup::parse(text, Language::Html);
    for attribute in tree.elements.iter().flat_map(|element| &element.attributes) {
        if attribute.name.text(text).starts_with(['[', '*'])
            && let Some(value) = attribute.value
        {
            expressions.push(value);
        }
    }
    let mut found = Vec::new();
    for expression in expressions {
        let bytes = expression.text(text).as_bytes();
        let start = expression.start as usize;
        let mut quote = None;
        let mut i = 0;
        while i < bytes.len() {
            match (quote, bytes[i]) {
                (Some(_), b'\\') => i += 1,
                (Some(own), byte) if own == byte => quote = None,
                (None, byte @ (b'"' | b'\'' | b'`')) => quote = Some(byte),
                (None, b'|') if bytes.get(i + 1) == Some(&b'|') => i += 1,
                (None, b'|') => {
                    let rest = &text[start + i + 1..expression.end as usize];
                    let name = identifier(rest.trim_start());
                    let at = start + i + 1 + (rest.len() - rest.trim_start().len());
                    if !name.is_empty() {
                        found.push(Span::new(at, at + name.len()));
                    }
                }
                _ => {}
            }
            i += 1;
        }
    }
    found
}

impl Workspace {
    /// The class of the pipe at the offset.
    pub(crate) fn pipe_definition(
        &self,
        document: &Document,
        offset: u32,
    ) -> Option<lsproto::Location> {
        if document.language != Some(Language::Html) || !self.is_angular(document) {
            return None;
        }
        let name = pipes(document).into_iter().find(|name| name.touches(offset))?;
        let scope = self.angular_scope(document, offset, None);
        let declaration = scope
            .available
            .iter()
            .chain(&scope.importable)
            .find(|own| own.pipe.as_deref() == Some(name.text(&document.text)))?;
        self.class_location(declaration)
    }

    /// The class in a package that an element or an attribute of a template is for: `<router-outlet>`, `[ngClass]`.
    /// Those of the project are the language service's to find.
    pub(crate) fn library_definition(
        &self,
        document: &Document,
        offset: u32,
    ) -> Option<lsproto::Location> {
        if document.language != Some(Language::Html) || !self.is_angular(document) {
            return None;
        }
        let text = &*document.text;
        let bare = |name: Span| -> &str {
            let name = name.text(text).trim_matches(['[', ']', '(', ')', '*']);
            name.split('.').next().unwrap_or_default()
        };
        let tree = markup::parse(text, Language::Html);
        let element = tree.elements.iter().find(|element| {
            element.open.touches(offset) || element.close.is_some_and(|close| close.touches(offset))
        })?;
        let is_tag =
            element.tag.touches(offset) || element.close.is_some_and(|close| close.touches(offset));
        let attribute =
            element.attributes.iter().map(|own| own.name).find(|own| own.touches(offset));
        let tag = element.tag.text(text);
        let names: Vec<&str> = element.attributes.iter().map(|own| bare(own.name)).collect();
        let is_on_element = |own: &Declaration| {
            own.selectors.iter().any(|selector| {
                selector.tag.as_deref().is_none_or(|own| own == tag)
                    && selector.attributes.iter().all(|own| names.contains(&own.as_str()))
            })
        };
        if !is_tag && attribute.is_none() || is_tag && !tag.contains('-') {
            return None;
        }
        let scope = self.angular_scope(document, offset, None);
        let mut packaged =
            scope.available.iter().filter(|own| matches!(own.origin, Origin::Package(_)));
        let found = match attribute.map(bare) {
            Some(name) if !is_tag => {
                let on_element: Vec<_> = packaged.filter(|own| is_on_element(own)).collect();
                let is_selector = |own: &&&Arc<Declaration>| {
                    own.selectors
                        .iter()
                        .any(|selector| selector.attributes.iter().any(|a| a == name))
                };
                let is_member = |own: &&&Arc<Declaration>| {
                    own.inputs.iter().chain(&own.outputs).any(|a| a == name)
                };
                on_element
                    .iter()
                    .find(is_selector)
                    .or_else(|| on_element.iter().find(is_member))
                    .copied()
            }
            _ => packaged.find(|own| {
                own.selectors.iter().any(|selector| selector.tag.as_deref() == Some(tag))
            }),
        }?;
        self.class_location(found)
    }

    fn class_location(&self, declaration: &Declaration) -> Option<lsproto::Location> {
        let text = self.index.text(&declaration.file)?;
        let class = format!("class {}", declaration.class);
        let at = text.match_indices(&class).map(|(at, _)| at).find(|at| {
            !text[at + class.len()..].starts_with(|c: char| c.is_alphanumeric() || c == '_')
        })? + "class ".len();
        let file = self.other_document(&declaration.file, text);
        Some(file.location(Span::new(at, at + declaration.class.len())))
    }

    /// The component, directive or pipe that the element or the name at the offset of a template is for, and its class.
    pub(crate) fn template_target(
        &self,
        document: &Document,
        offset: u32,
    ) -> Option<(Arc<Declaration>, lsproto::Location)> {
        let text = &*document.text;
        let is_pipe = pipes(document).into_iter().find(|name| name.touches(offset));
        let tree = markup::parse(text, Language::Html);
        let is_tag = tree.elements.iter().find(|element| {
            element.tag.touches(offset) || element.close.is_some_and(|close| close.touches(offset))
        });
        let is_wanted = |own: &&Arc<Declaration>| match (is_pipe, is_tag) {
            (Some(name), _) => own.pipe.as_deref() == Some(name.text(text)),
            (None, Some(element)) => {
                let tag = element.tag.text(text);
                own.selectors.iter().any(|selector| selector.tag.as_deref() == Some(tag))
            }
            _ => false,
        };
        if is_pipe.is_none() && is_tag.is_none_or(|element| !element.tag.text(text).contains('-')) {
            return None;
        }
        let scope = self.angular_scope(document, offset, None);
        let declaration = scope.available.iter().find(is_wanted)?;
        Some((Arc::clone(declaration), self.class_location(declaration)?))
    }

    /// The component, directive or pipe that the word at the offset of a script names: its class, or an import of it.
    pub(crate) fn script_target(
        &self,
        path: &str,
        text: &str,
        word: &str,
    ) -> Option<Arc<Declaration>> {
        if !word.starts_with(|c: char| c.is_ascii_uppercase()) {
            return None;
        }
        let is_imported = imports(text).iter().any(|(name, _)| *name == word);
        self.scripts()
            .iter()
            .flat_map(|facts| &facts.declarations)
            .find(|own| own.class == word && (*own.file == *path || is_imported))
            .cloned()
    }

    /// Where templates use the component, directive or pipe.
    pub(crate) fn template_uses(&self, declaration: &Declaration) -> Vec<lsproto::Location> {
        let mut names: Vec<&str> = declaration.pipe.as_deref().into_iter().collect();
        for selector in &declaration.selectors {
            names.extend(selector.tag.as_deref().filter(|tag| tag.contains('-')));
            if selector.tag.as_deref().is_none_or(|tag| !tag.contains('-')) {
                names.extend(selector.attributes.first().map(String::as_str));
            }
        }
        let is_used = |text: &str| {
            names
                .iter()
                .any(|name| memchr::memmem::find(text.as_bytes(), name.as_bytes()).is_some())
        };
        let mut found = Vec::new();
        let templates = self.index.files_with_extension(".html");
        let templates = templates.iter().filter_map(|path| {
            let text = self.index.text(path).filter(|text| is_used(text))?;
            self.document_with_text(path, text).filter(|document| self.is_angular(document))
        });
        let scripts = self.scripts();
        let inline = scripts
            .iter()
            .flat_map(|facts| &facts.declarations)
            .filter(|own| own.is_component)
            .map(|own| &*own.file)
            .collect::<std::collections::BTreeSet<&str>>()
            .into_iter()
            .filter_map(|path| {
                let text = self.index.text(path).filter(|text| is_used(text))?;
                self.inline_document(path, text)
            });
        for document in templates.chain(inline) {
            let text = &*document.text;
            let mut uses: Vec<Span> = Vec::new();
            if declaration.pipe.is_some() {
                uses.extend(
                    pipes(&document).iter().filter(|name| names.contains(&name.text(text))),
                );
            } else {
                for element in &markup::parse(text, Language::Html).elements {
                    if names.contains(&element.tag.text(text)) {
                        uses.push(element.tag);
                        uses.extend(element.close);
                        continue;
                    }
                    let is_name = |span: &Span| {
                        names.contains(&span.text(text).trim_matches(['[', ']', '(', ')', '*']))
                    };
                    uses.extend(element.attributes.iter().map(|own| own.name).find(is_name));
                }
            }
            let mut scopes = Scopes::new(self, &document);
            uses.retain(|span| {
                let available = &scopes.at(span.start).available;
                available
                    .iter()
                    .any(|own| own.class == declaration.class && own.file == declaration.file)
            });
            found.extend(uses.into_iter().map(|span| document.location(span)));
        }
        found
    }

    /// The template or the styles that a path in the decorator of a component names.
    pub(crate) fn component_file(
        &self,
        document: &Document,
        offset: u32,
    ) -> Option<lsproto::Location> {
        let text = &*document.text;
        let before = &text[..offset as usize];
        let line = &before[before.rfind('\n').map_or(0, |at| at + 1)..];
        let quote = line.rfind(['"', '\'', '`'])?;
        let mark = line[quote..].chars().next()?;
        let start = offset as usize - (line.len() - quote) + 1;
        let end = start + text[start..].find(mark)?;
        let property = before[..start - 1].trim_end_matches(|c: char| {
            c.is_whitespace()
                || matches!(c, '[' | ',' | '"' | '\'' | '`' | '.' | '/' | '-')
                || c.is_ascii_alphanumeric()
        });
        let names = &before[..property.len()];
        let is_path = ["templateUrl", "styleUrl", "styleUrls"]
            .iter()
            .any(|name| names.strip_suffix(':').is_some_and(|own| own.trim_end().ends_with(name)));
        if !is_path || !text.contains("@Component") {
            return None;
        }
        let directory = tspath::get_directory_path(&document.path);
        let path = tspath::resolve_path(&directory, &[&text[start..end]]);
        self.index.text(&path)?;
        Some(lsproto::Location {
            uri: file_name_to_document_uri(&path),
            range: lsproto::Range::default(),
        })
    }
}

impl Declaration {
    /// The file that declares it.
    pub fn file(&self) -> &str {
        &self.file
    }

    pub fn class(&self) -> &str {
        &self.class
    }

    /// Whether templates can use both under one name.
    fn has_name_of(&self, other: &Declaration) -> bool {
        let mut selectors = self.selectors.iter().flat_map(|own| {
            other.selectors.iter().map(move |other| {
                own.tag.is_some() && own.tag == other.tag
                    || own.attributes.iter().any(|name| other.attributes.contains(name))
            })
        });
        self.pipe.is_some() && self.pipe == other.pipe || selectors.any(|is_same| is_same)
    }

    /// Where it comes from, to show with it.
    pub fn origin(&self) -> &str {
        match &self.origin {
            Origin::File(path) => path.rsplit('/').next().unwrap_or(path),
            Origin::Package(package) => package,
        }
    }
}

impl Selector {
    /// What it does not match does not matter for what the user can write, and neither does a class, which is an
    /// attribute's value that nobody looks for. None if there is no attribute to look for then.
    fn of(selector: &web_mapper::AngularSelector) -> Option<Self> {
        let mut result = Selector { tag: None, attributes: Vec::new() };
        let mut has_class = false;
        for token in &selector.tokens {
            if let Some(attribute) = token.strip_prefix('[') {
                result.attributes.extend(attribute.split([']', '=']).next().map(str::to_string));
            } else if token.starts_with('.') {
                has_class = true;
            } else {
                result.tag = Some(token.clone());
            }
        }
        (!has_class || !result.attributes.is_empty()).then_some(result)
    }

    pub fn can_be_on(&self, tag: &str) -> bool {
        self.tag.as_deref().is_none_or(|own| own == tag)
    }

    /// The attribute that an element needs for the selector to match.
    pub fn missing_attribute(&self, written: &FxHashSet<&str>) -> Option<&str> {
        self.attributes.iter().map(String::as_str).find(|name| !written.contains(name))
    }
}
