//! The pipes in Angular's templates that nothing in the scope of the component declares.
//!
//! The scope is put together here and not by the type checker, which starts anew after every edit: in the types of the
//! generated code it made each edit a third slower. The program has the syntax tree of every file and knows which file an
//! import leads to, so the names are followed to the classes like Angular's compiler does.

use std::sync::{Arc, Mutex};

use rustc_hash::{FxHashMap, FxHashSet};
use tsrs_ast::SourceFile;
use tsrs_compiler::Program;
use tsrs_core::{CompilerOptions, P};
use tsrs_ls::LanguageService;
use tsrs_lsproto::{self as lsproto, DocumentUri};
use web_mapper::{
    AngularClass, AngularFacts, AngularGroup, AngularItem, TemplateNames, angular_facts_of,
    inline_templates, template_names,
};

use crate::Workspace;
use crate::angular::is_standalone_by_default;
use crate::document::Document;

/// Names that lead to others beyond this are not followed: two modules can have each other.
const MAX_DEPTH: usize = 32;

/// What was read from the files of programs. Nothing in it refers to their syntax trees.
#[derive(Default)]
pub struct Cache {
    /// By file, with the hash of its text.
    files: Mutex<FxHashMap<Box<str>, (u128, Arc<AngularFacts>)>>,
    /// By the configuration file of the program: a workspace can have several.
    known: Mutex<FxHashMap<String, Known>>,
}

/// What is the same until a file declares something else for Angular.
#[derive(Default)]
struct Known {
    /// The hashes of the texts of the program's files, or 0 for templates.
    texts: Vec<u128>,
    /// The address of the modules that the names in the files lead to. A program takes these over from the last one if only
    /// the text of a file changed.
    modules: usize,
    /// These lead the names of modules elsewhere, too, and the address of modules that are gone can be used again.
    options: CompilerOptions,
    /// The components that name template files, by these: the file and the class.
    owners: Option<FxHashMap<String, (String, String)>>,
    /// The modules that declare a class, by its file and place there: their files and places.
    declaring: Option<Declaring>,
    /// The scopes of components, by file and class. None if not all of one is known.
    scopes: FxHashMap<(String, String), Option<Arc<Scope>>>,
}

type Declaring = FxHashMap<(String, usize), Vec<(String, usize)>>;

/// What a template can use.
#[derive(Default)]
struct Scope {
    pipes: FxHashSet<String>,
    /// Whether there can be pipes whose names are not known.
    has_other_pipes: bool,
}

/// A class or a group in the facts of a file.
#[derive(Clone)]
struct Place {
    file: P<SourceFile>,
    facts: Arc<AngularFacts>,
    at: usize,
}

enum Found {
    Class(Place),
    Group(Place),
    Text(String),
    /// A class that is none of Angular's.
    Other,
}

struct Reader<'a> {
    program: &'static Program,
    cache: &'a Cache,
    /// The files that `export * from` leads to, by the address of the file with these.
    reexported: FxHashMap<usize, Vec<P<SourceFile>>>,
    /// The places in the scope, by the address of the file.
    seen: FxHashSet<(usize, bool, usize)>,
}

impl Place {
    fn class(&self) -> &AngularClass {
        &self.facts.classes[self.at]
    }

    fn group(&self) -> &AngularGroup {
        &self.facts.groups[self.at]
    }
}

impl Reader<'_> {
    fn facts(&self, file: P<SourceFile>) -> Arc<AngularFacts> {
        let hash = file.hash.get();
        if let Some((known, facts)) = self.cache.files.lock().unwrap().get(file.file_name())
            && *known == hash
        {
            return Arc::clone(facts);
        }
        let facts = Arc::new(angular_facts_of(file));
        let known = (hash, Arc::clone(&facts));
        self.cache.files.lock().unwrap().insert(file.file_name().into(), known);
        facts
    }

    /// Whether a file says the same as when its text had this hash. Those of packages have more that is looked at.
    fn declares_the_same(&self, file: P<SourceFile>, hash: u128) -> bool {
        let old = self.cache.files.lock().unwrap().get(file.file_name()).cloned();
        let new = self.facts(file);
        !file.is_declaration_file()
            && old.is_some_and(|(known, facts)| known == hash && facts == new)
    }

    /// The file that a module name in a file leads to. None if that depends on the import.
    fn module(&self, file: P<SourceFile>, name: &str) -> Option<P<SourceFile>> {
        let mut modules =
            file.imports().iter().filter(|import| import.text() == name).map(|&import| {
                let module =
                    self.program.get_resolved_module_from_module_specifier(file, import)?;
                self.program.get_source_file(module.resolved_file_name)
            });
        let module = modules.next()??;
        modules
            .all(|other| other.is_some_and(|other| other.addr() == module.addr()))
            .then_some(module)
    }

    /// None if the item cannot be followed.
    fn find(&mut self, file: P<SourceFile>, item: &AngularItem, depth: usize) -> Option<Found> {
        if depth > MAX_DEPTH {
            return None;
        }
        match item {
            AngularItem::Own(name) => {
                let facts = self.facts(file);
                let place = |at| Place { file, facts: Arc::clone(&facts), at };
                if let Some(at) = facts.classes.iter().position(|class| class.name == *name) {
                    return Some(Found::Class(place(at)));
                }
                if let Some(at) = facts.groups.iter().position(|group| group.name == *name) {
                    return Some(Found::Group(place(at)));
                }
                if let Some((_, text)) = facts.texts.iter().find(|(own, _)| own == name) {
                    return Some(Found::Text(text.clone()));
                }
                facts.others.contains(name).then_some(Found::Other)
            }
            AngularItem::Imported { module, name, .. } => {
                let module = self.module(file, module)?;
                self.exported(module, name, depth + 1)
            }
            AngularItem::Call(module, method) => {
                let Found::Group(module) = self.find(file, module, depth + 1)? else {
                    return None;
                };
                let methods = &module.group().methods;
                let (_, returned) = methods.iter().find(|(name, _)| name == method)?;
                // Two calls for each one would not end.
                if matches!(returned, AngularItem::Call(..)) {
                    return None;
                }
                self.find(module.file, returned, depth + 1)
            }
            AngularItem::Unknown => None,
        }
    }

    /// What a module has for others under a name.
    fn exported(&mut self, file: P<SourceFile>, name: &str, depth: usize) -> Option<Found> {
        let mut files = vec![file];
        let mut seen: FxHashSet<usize> = FxHashSet::default();
        let mut at = 0;
        while let Some(&file) = files.get(at) {
            at += 1;
            if !seen.insert(file.addr()) {
                continue;
            }
            let facts = self.facts(file);
            if let Some((_, item)) = facts.exports.iter().find(|(own, _)| own == name) {
                return self.find(file, item, depth + 1);
            }
            if !self.reexported.contains_key(&file.addr()) {
                let modules =
                    facts.reexported.iter().filter_map(|module| self.module(file, module));
                let modules = modules.collect();
                self.reexported.insert(file.addr(), modules);
            }
            files.extend(&self.reexported[&file.addr()]);
        }
        None
    }

    /// Adds what a component or a module imports. None if not all of it is known.
    fn add(&mut self, file: P<SourceFile>, items: &[AngularItem], scope: &mut Scope) -> Option<()> {
        for item in items {
            match self.find(file, item, 0)? {
                Found::Class(place) => {
                    if self.seen.insert((place.file.addr(), true, place.at)) {
                        self.add_class(&place, scope);
                    }
                }
                Found::Group(place) => {
                    if self.seen.insert((place.file.addr(), false, place.at)) {
                        self.add(place.file, &place.group().exports, scope)?;
                    }
                }
                Found::Text(_) | Found::Other => return None,
            }
        }
        Some(())
    }

    fn add_class(&mut self, place: &Place, scope: &mut Scope) {
        let class = place.class();
        if !class.is_pipe {
            return;
        }
        let name = match &class.constant {
            Some(constant) => match self.find(place.file, constant, 0) {
                Some(Found::Text(text)) => Some(text),
                _ => None,
            },
            None => class.pipe.clone(),
        };
        scope.has_other_pipes |= name.is_none();
        scope.pipes.extend(name);
    }

    /// The scope of the component `class` of a file. None if not all of it is known.
    fn scope(
        &mut self,
        file: P<SourceFile>,
        class: &str,
        declaring: &mut Option<Declaring>,
    ) -> Option<Scope> {
        let facts = self.facts(file);
        let is_own = |own: &AngularClass| own.is_component && own.name == class;
        let at = facts.classes.iter().position(is_own)?;
        let own = &facts.classes[at];
        if own.imports.contains(&AngularItem::Unknown) {
            return None;
        }
        let mut scope = Scope::default();
        let is_standalone = match own.is_standalone {
            Some(is_standalone) => is_standalone,
            None => is_standalone_by_default(self.module(file, "@angular/core")?.text()),
        };
        if is_standalone {
            self.add(file, &[AngularItem::Own(class.to_string())], &mut scope)?;
            self.add(file, &own.imports, &mut scope)?;
            return Some(scope);
        }
        let declaring = declaring.get_or_insert_with(|| self.declaring());
        for (name, at) in declaring.get(&(file.file_name().to_string(), at))? {
            let other = self.program.get_source_file(name)?;
            let facts = self.facts(other);
            let module = &facts.groups[*at];
            self.add(other, &module.declarations, &mut scope)?;
            self.add(other, &module.imports, &mut scope)?;
        }
        Some(scope)
    }

    fn declaring(&mut self) -> Declaring {
        let mut result = Declaring::default();
        for &file in self.program.source_files() {
            let name = file.file_name();
            // The module of a test only borrows components.
            if file.is_declaration_file() || name.ends_with(".spec.ts") {
                continue;
            }
            let facts = self.facts(file);
            for (at, module) in facts.groups.iter().enumerate() {
                let mut classes = Vec::new();
                let mut seen = FxHashSet::default();
                self.add_declared(file, &module.declarations, &mut classes, &mut seen);
                for class in classes {
                    let modules = result.entry(class).or_default();
                    let module = (name.to_string(), at);
                    if modules.last() != Some(&module) {
                        modules.push(module);
                    }
                }
            }
        }
        result
    }

    /// Adds the file and the place there of each class in a list. `seen` has the other lists.
    fn add_declared(
        &mut self,
        file: P<SourceFile>,
        items: &[AngularItem],
        classes: &mut Vec<(String, usize)>,
        seen: &mut FxHashSet<(usize, usize)>,
    ) {
        for item in items {
            match self.find(file, item, 0) {
                Some(Found::Class(place)) => {
                    classes.push((place.file.file_name().to_string(), place.at));
                }
                Some(Found::Group(list)) if seen.insert((list.file.addr(), list.at)) => {
                    self.add_declared(list.file, &list.group().exports, classes, seen);
                }
                _ => {}
            }
        }
    }

    /// The component that names a template file. Of several it is the one with the name of the template, or else the
    /// first, as in the generated code (`web_mapper::angular_types`).
    fn owner(
        &self,
        template: &str,
        owners: &mut Option<FxHashMap<String, (String, String)>>,
    ) -> Option<(P<SourceFile>, String)> {
        let is_owner = |class: &&AngularClass| class.template.as_deref() == Some(template);
        let own = format!("{}.ts", template.strip_suffix(".html")?);
        if let Some(file) = self.program.get_source_file(&own)
            && let Some(class) = self.facts(file).classes.iter().find(is_owner)
        {
            return Some((file, class.name.clone()));
        }
        let (file, class) = owners.get_or_insert_with(|| self.owners()).get(template)?;
        Some((self.program.get_source_file(file)?, class.clone()))
    }

    fn owners(&self) -> FxHashMap<String, (String, String)> {
        let mut owners = FxHashMap::default();
        for file in self.program.source_files().iter().filter(|file| !file.is_declaration_file()) {
            for class in &self.facts(*file).classes {
                if let Some(template) = &class.template {
                    let owner = || (file.file_name().to_string(), class.name.clone());
                    owners.entry(template.clone()).or_insert_with(owner);
                }
            }
        }
        owners
    }
}

impl Workspace {
    /// The pipes in the templates of a file, which is one or a module, that are not in the scope of their components.
    pub(crate) fn unknown_names(
        &self,
        ls: &LanguageService,
        uri: &DocumentUri,
        document: &Document,
    ) -> Vec<lsproto::Diagnostic> {
        let (program, file) = ls.get_program_and_file(uri);
        let cache = &self.libraries.angular.names;
        let templates = template_names(file, &document.text);
        // This reads every file after every edit, so nothing but the file itself.
        let files = program.source_files().iter();
        let text =
            |file: &P<SourceFile>| if file.is_content_mapped() { 0 } else { file.hash.get() };
        let texts: Vec<u128> = files.map(text).collect();
        let modules = std::ptr::from_ref(program.get_resolved_modules()).addr();
        let mut known = cache.known.lock().unwrap();
        let options = program.options();
        let known = known.entry(options.config_file_path.clone()).or_default();
        let reader = || Reader {
            program,
            cache,
            reexported: FxHashMap::default(),
            seen: FxHashSet::default(),
        };
        // Most edits of a script change nothing that it declares for Angular.
        let is_known =
            known.modules == modules
                && known.options == *options
                && known.texts.len() == texts.len()
                && program.source_files().iter().zip(known.texts.iter().zip(&texts)).all(
                    |(&file, (&old, &new))| old == new || reader().declares_the_same(file, old),
                );
        if !is_known {
            *known = Known { modules, options: (*options).clone(), ..Default::default() };
        }
        known.texts = texts;
        let Known { owners, declaring, scopes, .. } = known;
        let owners: Vec<(P<SourceFile>, String)> = if document.inline.is_none() {
            reader().owner(&document.path, owners).into_iter().collect()
        } else {
            let classes = inline_templates(file).into_iter();
            classes.map(|(class, ..)| (file, class.to_string())).collect()
        };
        if templates.len() != owners.len() {
            return Vec::new();
        }
        let mut problems = Vec::new();
        for ((owner, class), TemplateNames { pipes, .. }) in owners.into_iter().zip(templates) {
            let scope = scopes.entry((owner.file_name().to_string(), class)).or_insert_with_key(
                |(_, class)| {
                    let mut reader = reader();
                    let exported = match class.as_str() {
                        "default" => reader.exported(owner, class, 0),
                        _ => None,
                    };
                    match exported {
                        Some(Found::Class(place)) => {
                            reader.scope(owner, &place.class().name, declaring)
                        }
                        _ => reader.scope(owner, class, declaring),
                    }
                    .map(Arc::new)
                },
            );
            let Some(scope) = scope else {
                continue;
            };
            for name in pipes {
                let text = name.text(&document.text);
                if !scope.has_other_pipes && !scope.pipes.contains(text) {
                    problems.push((name, 8004, format!("No pipe found with name '{text}'.")));
                }
            }
        }
        let problems = problems.into_iter().map(|(span, code, text)| lsproto::Diagnostic {
            range: document.range(web_syntax::Span { start: span.start, end: span.end }),
            severity: Some(lsproto::DiagnosticSeverity::ERROR),
            code: Some(lsproto::IntegerOrString { integer: Some(code), ..Default::default() }),
            source: Some(crate::template::SOURCE.to_string()),
            message: lsproto::StringOrMarkupContent { string: Some(text), ..Default::default() },
            ..Default::default()
        });
        problems.collect()
    }
}
