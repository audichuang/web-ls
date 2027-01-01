//! The names in Angular's templates that nothing in the scope of the component declares: elements, properties, pipes and
//! required inputs.
//!
//! The scope is put together here and not by the type checker, which starts anew after every edit: in the types of the
//! generated code it made each edit a third slower. The program has the syntax tree of every file and knows which file an
//! import leads to, so the names are followed to the classes like Angular's compiler does.

use std::cell::OnceCell;
use std::fmt::Write as _;
use std::sync::{Arc, Mutex};

use rustc_hash::{FxHashMap, FxHashSet};
use tsrs_ast::{self as ast, Kind as SyntaxKind, Node, SourceFile};
use tsrs_compiler::Program;
use tsrs_core::{CompilerOptions, P};
use tsrs_ls::LanguageService;
use tsrs_lsproto::{self as lsproto, DocumentUri};
use web_mapper::{
    AngularClass, AngularFacts, AngularGroup, AngularItem, AngularSchemas, AngularSelector,
    Options, Span, TemplateElement, TemplateNames, angular_facts_of, host_properties,
    inline_templates, is_element, template_names,
};

use crate::Workspace;
use crate::angular::is_standalone_by_default;
use crate::document::Document;

/// Events that Angular knows, but that the types of the DOM have for other things than elements, or not at all.
const OTHER_EVENTS: [&str; 16] = [
    "beforecopy",
    "beforecut",
    "beforepaste",
    "beforexrselect",
    "begin",
    "contentvisibilityautostatechange",
    "end",
    "mousewheel",
    "promptaction",
    "promptdismiss",
    "repeat",
    "search",
    "validationstatuschange",
    "webglcontextcreationerror",
    "webglcontextlost",
    "webglcontextrestored",
];

/// Elements that Angular knows and the types of the DOM do not. Any property of them is right, as those that Angular knows
/// are not known here.
const OLD_ELEMENTS: [&str; 18] = [
    "content",
    "cursor",
    "dir",
    "discard",
    "font",
    "frame",
    "frameset",
    "geolocation",
    "keygen",
    "marquee",
    "media",
    "menclose",
    "menuitem",
    "mfenced",
    "param",
    "rb",
    "rtc",
    "selectedcontent",
];

/// Properties that Angular knows and the types of the DOM do not.
const OLD_PROPERTIES: [&str; 9] = [
    "allowPaymentRequest",
    "controlsList",
    "credentialless",
    "csp",
    "decoding",
    "elementTiming",
    "incremental",
    "virtualKeyboardPolicy",
    "zoomAndPan",
];

/// The interfaces of the DOM that have the type of each element.
const ELEMENTS: [&str; 3] =
    ["HTMLElementTagNameMap", "SVGElementTagNameMap", "MathMLElementTagNameMap"];

/// What a problem says before the component that has it, if that is not the first of those that share the template.
pub const OTHER_COMPONENT: &str = " Error occurs in the template of component ";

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

/// The files and names of components, by the template that they name.
type Owners = FxHashMap<String, Vec<(String, String)>>;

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
    /// The components that name template files, by these.
    owners: Option<Owners>,
    /// The modules that declare a class, by its file and place there: their files and places.
    declaring: Option<Declaring>,
    /// The scopes of components, by file and class. None if not all of one is known.
    scopes: FxHashMap<(String, String), Option<Arc<Scope>>>,
    /// Whether elements have a property, or are any (""), by both names.
    dom: FxHashMap<(String, String), bool>,
}

type Declaring = FxHashMap<(String, usize), Vec<(String, usize)>>;

/// What a template can use.
#[derive(Default)]
struct Scope {
    classes: Vec<Usable>,
    pipes: FxHashSet<String>,
    schemas: AngularSchemas,
    /// Whether there are classes whose selectors are not known. They can be on any element.
    has_other_classes: bool,
    /// Whether there can be pipes whose names are not known.
    has_other_pipes: bool,
}

/// A component or directive with what it has from others.
#[derive(Default)]
struct Usable {
    /// That of a component.
    name: Option<String>,
    selectors: Vec<AngularSelector>,
    members: Members,
}

#[derive(Default)]
struct Members {
    /// The names in templates, and those in the class.
    inputs: Vec<(String, String)>,
    /// The names in templates, and whether each is that of a host directive.
    outputs: Vec<(String, bool)>,
    /// Those that elements need, with "component Card".
    required: Vec<(String, String)>,
    /// The names in `exportAs`, and whether each is that of a host directive.
    exported: Vec<(String, bool)>,
    /// Whether there can be other names in `exportAs`.
    has_other_exports: bool,
    /// Whether there can be other inputs, and other outputs.
    is_open: bool,
    has_other_outputs: bool,
    /// The elements that its selectors and those of its host directives name.
    tags: Vec<String>,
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

pub struct Reader<'a> {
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
    pub fn module(&self, file: P<SourceFile>, name: &str) -> Option<P<SourceFile>> {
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

    /// Whether a list of a module leads to a class. Both are the name of the file and that of the class. None if the program
    /// does not have the module.
    pub fn lists(
        &mut self,
        module: (&str, &str),
        list: fn(&AngularGroup) -> &[AngularItem],
        class: (&str, &str),
    ) -> Option<bool> {
        let file = self.program.get_source_file(module.0)?;
        let facts = self.facts(file);
        let mut modules = facts.groups.iter().filter(|own| own.is_module && own.name == module.1);
        Some(modules.any(|own| {
            let mut found = Vec::new();
            self.add_declared(file, list(own), &mut found, &mut FxHashSet::default());
            found.iter().any(|(name, at)| {
                let file = self.program.get_source_file(name).filter(|_| name == class.0);
                file.is_some_and(|file| self.facts(file).classes[*at].name == class.1)
            })
        }))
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
        let text = match &class.constant {
            Some(constant) => match self.find(place.file, constant, 0) {
                Some(Found::Text(text)) => Some(text),
                _ => None,
            },
            None => class.pipe.clone(),
        };
        if class.is_pipe {
            scope.has_other_pipes |= text.is_none();
            scope.pipes.extend(text);
            return;
        }
        let mut selectors = match text {
            Some(text) => AngularSelector::parse(&text),
            None => class.selectors.clone(),
        };
        if class.is_component && class.constant.is_none() && selectors.is_empty() {
            selectors = AngularSelector::parse("ng-component");
        }
        scope.has_other_classes |= class.constant.is_some() && selectors.is_empty();
        scope.classes.push(Usable {
            name: class.is_component.then(|| class.name.clone()),
            selectors,
            members: self.members(place, &mut Vec::new(), &mut FxHashSet::default()),
        });
    }

    /// The inputs of a class, those it inherits and those of its host directives. `around` has the classes that this one
    /// is needed for, by the address of the file and the place there. `hosted` has those whose host directives are in the
    /// result of an earlier call.
    fn members(
        &mut self,
        place: &Place,
        around: &mut Vec<(usize, usize)>,
        hosted: &mut FxHashSet<(usize, usize)>,
    ) -> Members {
        let class = place.class();
        let name = |class: &AngularClass| {
            let kind = if class.is_component { "component" } else { "directive" };
            format!("{kind} {}", class.name)
        };
        let of = name(class);
        let mut result = Members {
            inputs: class.inputs.clone(),
            outputs: class.outputs.iter().map(|(public, _)| (public.clone(), false)).collect(),
            has_other_outputs: class.has_open_outputs,
            required: class.required.iter().map(|name| (name.clone(), of.clone())).collect(),
            exported: class.exported.iter().flatten().map(|name| (name.clone(), false)).collect(),
            has_other_exports: class.exported.is_none(),
            is_open: class.is_open,
            tags: {
                let tokens = class.selectors.iter().flat_map(|own| &own.tokens);
                tokens.filter(|token| is_element(token)).cloned().collect()
            },
        };
        let key = (place.file.addr(), place.at);
        if around.contains(&key) {
            result.is_open = true;
            result.has_other_outputs = true;
            return result;
        }
        around.push(key);
        let hosts = if hosted.insert(key) { &*class.hosts } else { &[] };
        for host in hosts {
            let Some(Found::Class(directive)) = self.find(place.file, &host.class, 0) else {
                result.is_open = true;
                result.has_other_outputs = true;
                result.has_other_exports = true;
                continue;
            };
            let is_around = around.contains(&(directive.file.addr(), directive.at));
            let members = self.members(&directive, around, hosted);
            result.is_open |= members.is_open && !is_around;
            result.has_other_outputs |= members.has_other_outputs && !is_around;
            result.tags.extend(members.tags);
            result.outputs.extend(members.outputs.into_iter().filter(|(_, is_host)| *is_host));
            result.outputs.extend(host.outputs.iter().map(|(public, _)| (public.clone(), true)));
            result.has_other_exports |= members.has_other_exports;
            result.exported.extend(members.exported.into_iter().map(|(name, _)| (name, true)));
            // What the host directives of that one have can be used here in any case. Those inputs have no member.
            for (public, _) in members.inputs.iter().filter(|(_, member)| member.is_empty()) {
                let required = members.required.iter().filter(|(required, _)| required == public);
                result.required.extend(required.cloned());
                result.inputs.push((public.clone(), String::new()));
            }
            for (public, name) in &host.inputs {
                let required = members.required.iter().filter(|(required, _)| required == name);
                result.required.extend(required.map(|(_, of)| (public.clone(), of.clone())));
                result.inputs.push((public.clone(), String::new()));
            }
        }
        match class.parent.as_ref().map(|parent| self.find(place.file, parent, 0)) {
            // Like for Angular, a class without a decorator ends the search.
            None | Some(Some(Found::Other)) => {}
            Some(Some(Found::Class(parent))) => {
                let mut inherited = self.members(&parent, around, hosted);
                // A class can declare a member again, with another name or not required.
                if class.is_open {
                    inherited.required.clear();
                }
                inherited.inputs.retain(|(public, member)| {
                    let is_own = class.inputs.iter().any(|(_, own)| own == member);
                    if is_own {
                        inherited.required.retain(|(required, _)| required != public);
                    }
                    !is_own
                });
                result.inputs.append(&mut inherited.inputs);
                result
                    .exported
                    .extend(inherited.exported.into_iter().filter(|(_, is_host)| *is_host));
                // The message is about the class that is used, or about a host directive.
                let of_parent = name(parent.class());
                let required = inherited.required.into_iter();
                result.required.extend(required.map(|(public, own)| {
                    let own = if own == of_parent { of.clone() } else { own };
                    (public, own)
                }));
                result.is_open |= inherited.is_open;
                result.has_other_outputs |= inherited.has_other_outputs;
                result.outputs.append(&mut inherited.outputs);
                result.has_other_exports |= inherited.has_other_exports;
            }
            Some(_) => {
                result.is_open = true;
                result.has_other_outputs = true;
                result.has_other_exports = true;
            }
        }
        around.pop();
        result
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
            scope.schemas = own.schemas;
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
            scope.schemas.is_any |= module.schemas.is_any;
            scope.schemas.is_custom |= module.schemas.is_custom;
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
    pub fn owner(
        &self,
        template: &str,
        owners: &mut Option<Owners>,
    ) -> Option<(P<SourceFile>, String)> {
        let is_owner = |class: &&AngularClass| class.template.as_deref() == Some(template);
        let own = format!("{}.ts", template.strip_suffix(".html")?);
        if let Some(file) = self.program.get_source_file(&own)
            && let Some(class) = self.facts(file).classes.iter().find(is_owner)
        {
            return Some((file, class.name.clone()));
        }
        let (file, class) = owners.get_or_insert_with(|| self.owners()).get(template)?.first()?;
        Some((self.program.get_source_file(file)?, class.clone()))
    }

    /// All components that name a template file, `owner` before the others.
    fn owners_of(
        &self,
        template: &str,
        owners: &mut Option<Owners>,
    ) -> Vec<(P<SourceFile>, String)> {
        let mut result: Vec<_> = self.owner(template, owners).into_iter().collect();
        let all = owners.get_or_insert_with(|| self.owners()).get(template);
        for (file, class) in all.into_iter().flatten().filter(|own| !own.0.ends_with(".spec.ts")) {
            let is_first =
                result.first().is_some_and(|own| own.0.file_name() == file && own.1 == *class);
            if !is_first && let Some(file) = self.program.get_source_file(file) {
                result.push((file, class.clone()));
            }
        }
        result
    }

    fn owners(&self) -> Owners {
        let mut owners = Owners::default();
        for file in self.program.source_files().iter().filter(|file| !file.is_declaration_file()) {
            for class in &self.facts(*file).classes {
                if let Some(template) = &class.template {
                    let owner = (file.file_name().to_string(), class.name.clone());
                    owners.entry(template.clone()).or_default().push(owner);
                }
            }
        }
        owners
    }
}

/// The types of the DOM.
struct Dom<'a> {
    program: &'static Program,
    /// The file with them, once that is needed.
    file: OnceCell<Option<P<SourceFile>>>,
    known: &'a mut FxHashMap<(String, String), bool>,
}

impl Dom<'_> {
    fn interfaces(&self, name: &str) -> impl Iterator<Item = P<Node>> {
        let file = self.file.get_or_init(|| {
            let mut files = self.program.source_files().iter().copied();
            // One of the project can have anything.
            files.find(|file| {
                file.file_name().ends_with("/lib.dom.d.ts")
                    && self.program.is_source_file_default_library(file.path())
            })
        });
        let statements = file.map_or(&[][..], |file| file.statements().nodes());
        statements.iter().copied().filter(move |node| {
            node.kind() == SyntaxKind::InterfaceDeclaration
                && node.name().is_some_and(|own| own.text() == name)
        })
    }

    fn member(&self, interface: &str, is_wanted: impl Fn(&str) -> bool) -> Option<P<Node>> {
        self.interfaces(interface).find_map(|interface| {
            interface.members().iter().copied().find(|member| {
                member.name().is_some_and(|own| {
                    (own.kind() == SyntaxKind::Identifier || ast::is_string_literal_like(own))
                        && is_wanted(own.text())
                })
            })
        })
    }

    fn has_member(&self, interface: &str, name: &str) -> bool {
        self.member(interface, |own| own == name).is_some()
            || self.interfaces(interface).any(|interface| {
                let bases = ast::get_extends_heritage_clause_elements(interface).iter();
                bases
                    .map(|&base| ast::get_heritage_clause_element_name(base))
                    .any(|base| self.has_member_of(base, name))
            })
    }

    /// The same for the name of an interface in the types. One in a namespace, which the types of the DOM that a project
    /// replaces them with can have, may have any.
    fn has_member_of(&self, interface: P<Node>, name: &str) -> bool {
        interface.kind() != SyntaxKind::Identifier || self.has_member(interface.text(), name)
    }

    /// Whether an element, the window or the document has such an event, or did in an older browser.
    fn has_event(&self, name: &str) -> bool {
        let maps = [
            "HTMLElementEventMap",
            "WindowEventMap",
            "DocumentEventMap",
            "HTMLVideoElementEventMap",
            "SVGSVGElementEventMap",
        ];
        name.starts_with("webkit")
            || name.starts_with("moz")
            || OTHER_EVENTS.contains(&name)
            || maps.iter().any(|map| self.has_member(map, name))
    }

    /// Whether there is such an element, with the property if that is not empty.
    fn has(&mut self, tag: &str, property: &str) -> bool {
        let key = (tag.to_string(), property.to_string());
        if let Some(&known) = self.known.get(&key) {
            return known;
        }
        let has = !property.is_empty() && self.has_member("HTMLElement", property)
            || ELEMENTS.iter().any(|elements| {
                // The names of SVG have capital letters, which Angular does not look at.
                let element = self.member(elements, |own| own.eq_ignore_ascii_case(tag));
                let element = element.and_then(|member| member.type_node());
                element.is_some_and(|element| {
                    property.is_empty()
                        || element.kind() != SyntaxKind::TypeReference
                        || self
                            .has_member_of(element.as_type_reference_node().type_name(), property)
                })
            });
        self.known.insert(key, has);
        has
    }
}

/// The problems of an element: where, the code, and the message.
fn check(
    source: &str,
    element: &TemplateElement,
    scope: &Scope,
    dom: &mut Dom,
    options: Options,
    problems: &mut Vec<(Span, i32, String)>,
) {
    let tag = element.tag.text(source);
    if tag.contains(|c: char| c == ':' || c.is_ascii_uppercase()) || tag == "ng-content" {
        return;
    }
    let is_angular = matches!(tag, "ng-container" | "ng-template");
    let is_allowed = scope.schemas.is_any
        || scope.has_other_classes
        || scope.schemas.is_custom && tag.contains('-') && !is_angular;
    let is_match =
        |usable: &&Usable| usable.selectors.iter().any(|own| own.is_match(&element.tokens));
    let classes: Vec<&Usable> = scope.classes.iter().filter(is_match).collect();
    // Several can be on it, a component or not.
    let is_known = if options.has(Options::UNKNOWN_ELEMENTS) {
        let is_tag = |own: &String| own.eq_ignore_ascii_case(tag);
        classes.iter().any(|class| class.name.is_some() || class.members.tags.iter().any(is_tag))
    } else {
        !classes.is_empty()
    };
    if !is_known && !is_angular && !is_allowed && !OLD_ELEMENTS.contains(&tag) && !dom.has(tag, "")
    {
        problems.push((element.tag, 8001, format!("'{tag}' is not a known element.")));
    }
    if element.is_text {
        return;
    }
    let components: Vec<_> = classes.iter().filter_map(|class| class.name.as_ref()).collect();
    if options.has(Options::ONE_COMPONENT) && components.len() > 1 && tag != "ng-template" {
        let names: Vec<String> = components.iter().map(|name| format!("'{name}'")).collect();
        let names = names.join(", ");
        let text = format!("Multiple components match node with tagname {tag}: {names}.");
        problems.push((element.tag, 8023, text));
    }
    for (span, name) in &element.references {
        let is_exported = |class: &&Usable| {
            let Members { has_other_exports, exported, .. } = &class.members;
            *has_other_exports || exported.iter().any(|(own, _)| own == name)
        };
        if !scope.has_other_classes && !classes.iter().any(is_exported) {
            let text = format!("No directive found with exportAs '{}'.", name.trim());
            problems.push((*span, 8003, text));
        }
    }
    for class in &classes {
        let is_missing =
            |(name, _): &&(String, String)| !element.tokens.contains(&format!("[{name}]"));
        let missing: Vec<_> = class.members.required.iter().filter(is_missing).collect();
        let mut owners: Vec<&str> = missing.iter().map(|(_, of)| &**of).collect();
        owners.dedup();
        for of in owners {
            let names = missing.iter().filter(|(_, own)| own == of);
            let names: Vec<String> = names.map(|(name, _)| format!("'{name}'")).collect();
            let plural = if names.len() > 1 { "s" } else { "" };
            let names = names.join(", ");
            let text = format!("Required input{plural} {names} from {of} must be specified.");
            problems.push((element.tag, 8008, text));
        }
    }
    // For Angular, one that can have such an event without a directive says so with a schema.
    let is_event_known = scope.schemas.is_any
        || scope.has_other_classes
        || scope.schemas.is_custom && components.is_empty()
        || classes.is_empty()
        || is_angular
        || !options.has(Options::UNKNOWN_EVENTS);
    for &span in element.events.iter().filter(|_| !is_event_known) {
        let name = span.text(source);
        let is_output = classes.iter().any(|class| {
            let Members { outputs, has_other_outputs, .. } = &class.members;
            *has_other_outputs || outputs.iter().any(|(public, _)| public == name)
        });
        if !is_output && !dom.has_event(&name.to_ascii_lowercase()) {
            let text = format!(
                "Event '{name}' is not emitted by any directive applied to '{tag}' and it isn't a known native DOM event."
            );
            problems.push((span, 8030, text));
        }
    }
    let is_template = tag == "ng-template";
    for &span in element.bound.iter().filter(|_| !is_template && !scope.has_other_classes) {
        let name = span.text(source);
        let is_two_way = source[..span.start as usize].ends_with("[(");
        let has_input = |class: &Usable| {
            class.members.is_open || class.members.inputs.iter().any(|(public, _)| public == name)
        };
        let has_output = |class: &Usable| {
            let is_output = |public: &str| public.strip_suffix("Change") == Some(name);
            class.members.has_other_outputs
                || class.members.outputs.iter().any(|(public, _)| is_output(public))
        };
        let mut owners = classes.iter().filter(|class| has_input(class)).peekable();
        // Angular checks it with the values of events.
        let is_checked = is_two_way && options.has(Options::OUTPUTS);
        if is_checked && owners.peek().is_some() && !owners.any(|class| has_output(class)) {
            let text = format!(
                "The property and event halves of the two-way binding '{name}' are not bound to the same target."
            );
            problems.push((span, 8007, text));
        }
    }
    if is_allowed || is_template && !options.has(Options::TEMPLATES) || OLD_ELEMENTS.contains(&tag)
    {
        return;
    }
    for &span in &element.bound {
        let name = span.text(source);
        let property = property_of(name);
        let is_input = classes.iter().any(|class| {
            class.members.is_open || class.members.inputs.iter().any(|(public, _)| public == name)
        });
        // A directive for `[name]` can be without such an input, but only here.
        let is_selected = || {
            let mut tokens =
                classes.iter().flat_map(|class| &class.selectors).flat_map(|s| &s.tokens);
            tokens.any(|token| {
                let own = token.strip_prefix('[').and_then(|own| own.strip_suffix(']'));
                own.is_some_and(|own| own.split('=').next() == Some(name))
            })
        };
        if is_template && is_selected() {
            continue;
        }
        if is_input || OLD_PROPERTIES.contains(&name) || !is_angular && dom.has(tag, property) {
            continue;
        }
        let text =
            format!("Can't bind to '{property}' since it isn't a known property of '{tag}'.");
        problems.push((span, 8002, text));
    }
}

/// The property that Angular sets for a name.
fn property_of(name: &str) -> &str {
    match name {
        "for" => "htmlFor",
        "formaction" => "formAction",
        "innerHtml" => "innerHTML",
        "readonly" => "readOnly",
        "tabindex" => "tabIndex",
        _ => name,
    }
}

impl Workspace {
    /// The properties that the bindings of host elements set in a script, but the elements do not have.
    pub(crate) fn unknown_host_names(
        &self,
        ls: &LanguageService,
        uri: &DocumentUri,
        document: impl FnOnce() -> Option<Document>,
    ) -> Vec<lsproto::Diagnostic> {
        let (program, file) = ls.get_program_and_file(uri);
        let hosts = if Options(file.parse_options().mapper_options).has(Options::HOST) {
            host_properties(file)
        } else {
            Vec::new()
        };
        if hosts.is_empty() {
            return Vec::new();
        }
        let mut known = FxHashMap::default();
        let mut dom = Dom { program, file: OnceCell::new(), known: &mut known };
        let reader = self.angular_reader(program);
        // Not from the cache, where the names in the template still compare them to the old ones.
        let facts = angular_facts_of(file);
        let mut problems = Vec::new();
        // A project can be without these types.
        let has_dom = dom.has("div", "");
        for (class, names) in hosts.iter().filter(|_| has_dom) {
            let own = facts.classes.iter().find(|own| own.name == *class);
            let Some(own) = own.filter(|own| !own.schemas.is_any) else {
                continue;
            };
            // The schemas of a module would count for one that it declares.
            let is_standalone = own.is_standalone.unwrap_or_else(|| {
                let core = reader.module(file, "@angular/core");
                core.is_some_and(|core| is_standalone_by_default(core.text()))
            });
            if !is_standalone {
                continue;
            }
            let tokens = own.selectors.iter().flat_map(|own| &own.tokens);
            let mut tags: Vec<&str> = tokens.map(|t| &**t).filter(|t| is_element(t)).collect();
            if tags.is_empty() {
                tags.push(if own.is_component { "ng-component" } else { "ng-directive" });
            }
            for &(span, name) in names {
                let property = property_of(name);
                let is_missing = |tag: &&&str| {
                    let is_allowed = tag.contains(':')
                        || own.schemas.is_custom && tag.contains('-')
                        || OLD_ELEMENTS.contains(tag);
                    !is_allowed && !dom.has(tag, property)
                };
                if !OLD_PROPERTIES.contains(&name)
                    && let Some(tag) = tags.iter().find(is_missing)
                {
                    let text = format!(
                        "Can't bind to '{property}' since it isn't a known property of '{tag}'."
                    );
                    problems.push((span, 8002, text));
                }
            }
        }
        let Some(document) = (!problems.is_empty()).then(document).flatten() else {
            return Vec::new();
        };
        let problems = problems
            .into_iter()
            .map(|(span, code, text)| crate::template::diagnostic(&document, span, code, text));
        problems.collect()
    }

    pub(crate) fn angular_reader(&self, program: &'static Program) -> Reader<'_> {
        Reader {
            program,
            cache: &self.libraries.angular.names,
            reexported: FxHashMap::default(),
            seen: FxHashSet::default(),
        }
    }

    /// The names in the templates of a file, which is one or a module, that are not in the scope of their components.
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
        let reader = || self.angular_reader(program);
        let is_same = known.modules == modules && known.options == *options;
        // Most edits of a script change nothing that it declares for Angular.
        let is_known =
            is_same
                && known.texts.len() == texts.len()
                && program.source_files().iter().zip(known.texts.iter().zip(&texts)).all(
                    |(&file, (&old, &new))| old == new || reader().declares_the_same(file, old),
                );
        if !is_known {
            // The types of the DOM are not what is being edited.
            let dom = if is_same { std::mem::take(&mut known.dom) } else { FxHashMap::default() };
            *known = Known { modules, options: (*options).clone(), dom, ..Default::default() };
        }
        known.texts = texts;
        let Known { owners, declaring, scopes, dom: known, .. } = known;
        let owners: Vec<Vec<(P<SourceFile>, String)>> = if document.inline.is_none() {
            vec![reader().owners_of(&document.path, owners)]
        } else {
            let classes = inline_templates(file).into_iter();
            classes.map(|(class, ..)| vec![(file, class.to_string())]).collect()
        };
        if templates.len() != owners.len() {
            return Vec::new();
        }
        let mut dom = Dom { program, file: OnceCell::new(), known };
        // A project can be without these types.
        let has_dom = dom.has("div", "");
        let mut problems = Vec::new();
        for (owners, names) in owners.into_iter().zip(templates) {
            let TemplateNames { elements, pipes, options, .. } = names;
            // Those of the first one, and what only the others lack.
            let first = problems.len();
            for (at, (owner, class)) in owners.into_iter().enumerate() {
                let known = problems.len();
                let scope = scopes
                    .entry((owner.file_name().to_string(), class.clone()))
                    .or_insert_with(|| {
                        let mut reader = reader();
                        let exported = match class.as_str() {
                            "default" => reader.exported(owner, &class, 0),
                            _ => None,
                        };
                        match exported {
                            Some(Found::Class(place)) => {
                                reader.scope(owner, &place.class().name, declaring)
                            }
                            _ => reader.scope(owner, &class, declaring),
                        }
                        .map(Arc::new)
                    });
                let Some(scope) = scope else {
                    continue;
                };
                let text = &document.text;
                for element in elements.iter().filter(|_| has_dom) {
                    check(text, element, scope, &mut dom, options, &mut problems);
                }
                for &name in &pipes {
                    let text = name.text(text);
                    if !scope.has_other_pipes && !scope.pipes.contains(text) {
                        problems.push((name, 8004, format!("No pipe found with name '{text}'.")));
                    }
                }
                if at > 0 {
                    for (span, code, mut text) in problems.split_off(known) {
                        let is_same =
                            |own: &(Span, i32, String)| *own == (span, code, text.clone());
                        if !problems[first..].iter().any(is_same) {
                            let _ = write!(text, "{OTHER_COMPONENT}{class}.");
                            problems.push((span, code, text));
                        }
                    }
                }
            }
        }
        let problems = problems
            .into_iter()
            .map(|(span, code, text)| crate::template::diagnostic(document, span, code, text));
        problems.collect()
    }
}
