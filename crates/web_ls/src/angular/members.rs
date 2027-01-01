//! What the names in a template are for: the class of a component, directive or pipe, or the member of it that is an input
//! or output.
//!
//! The types of the generated code cannot lead there: a name that is not the member's own is one of a mapped type, which
//! has no declaration. So the names are followed here, once for all features.

use web_mapper::{TemplateHost, TemplateName, angular_facts, angular_member};

use super::{
    All, Arc, Declaration, Entries, Entry, FxHashMap, FxHashSet, Installed, Language, Span,
    Visible, Workspace, imports, lsproto, markup, names,
};
use crate::document::Document;

/// A class, or a member of it.
#[derive(Clone)]
pub struct Target {
    declaration: Arc<Declaration>,
    member: Option<String>,
}

impl Target {
    fn is(&self, other: &Target) -> bool {
        self.member == other.member
            && self.declaration.class == other.declaration.class
            && self.declaration.file == other.declaration.file
    }

    pub fn is_class(&self) -> bool {
        self.member.is_none()
    }

    pub fn is_pipe(&self) -> bool {
        self.declaration.pipe.is_some()
    }

    /// The class of a pipe instead of the method that templates call: other classes have one with that name, too.
    pub fn for_references(self) -> Target {
        if self.is_pipe() { Target { member: None, ..self } } else { self }
    }
}

/// An input or output, and the class that has it.
#[derive(Clone, Copy)]
pub struct Found<'a> {
    pub public: &'a str,
    pub is_output: bool,
    declaration: &'a Arc<Declaration>,
    name: &'a str,
    /// Whether it is that of a host directive.
    is_hosted: bool,
}

impl<'a> Entries<'a> {
    fn classes(&self, links: &[super::Link]) -> Vec<&'a Arc<Declaration>> {
        let entries = self.all_of(links).into_iter();
        let classes = entries.filter_map(|entry| match entry {
            Entry::Declaration(own) => Some(*own),
            Entry::Module(_) => None,
        });
        classes.collect()
    }

    /// The inputs and outputs of a declaration, those of its host directives and those that it inherits.
    pub fn members(&self, declaration: &'a Arc<Declaration>) -> Vec<Found<'a>> {
        self.members_with(declaration, &mut FxHashMap::default())
    }

    /// `known` has the declarations that were asked for before, by address: several can have the same host directives.
    fn members_with(
        &self,
        declaration: &'a Arc<Declaration>,
        known: &mut FxHashMap<usize, Vec<Found<'a>>>,
    ) -> Vec<Found<'a>> {
        let address = Arc::as_ptr(declaration).addr();
        if let Some(members) = known.get(&address) {
            return members.clone();
        }
        // One that needs itself has nothing more from that.
        known.insert(address, Vec::new());
        let mut found: Vec<Found<'a>> = Vec::new();
        let mut add = |own: Found<'a>| {
            let is_known =
                |other: &Found| other.public == own.public && other.is_output == own.is_output;
            if !found.iter().any(is_known) {
                found.push(own);
            }
        };
        for own in &declaration.members {
            let (public, name, is_output) = (&own.public, &own.name, own.is_output);
            add(Found { public, is_output, declaration, name, is_hosted: false });
        }
        for (class, exposed) in &declaration.hosts {
            for host in self.classes(class) {
                let members = self.members_with(host, known);
                // What its own host directives have can be used in any case.
                members.iter().filter(|own| own.is_hosted).for_each(|own| add(*own));
                for own in exposed {
                    let mut same_kind = members.iter().filter(|one| one.is_output == own.is_output);
                    if let Some(member) = same_kind.find(|one| own.name == one.public) {
                        add(Found { public: &own.public, is_hosted: true, ..*member });
                    }
                }
            }
        }
        for parent in self.classes(&declaration.parent) {
            for own in self.members_with(parent, known) {
                // A class can declare a member again, with another name.
                let is_again =
                    |one: &super::Member| one.name == own.name && one.is_output == own.is_output;
                if own.is_hosted || !declaration.members.iter().any(is_again) {
                    add(own);
                }
            }
        }
        known.insert(address, found.clone());
        found
    }

    /// What the name of an attribute is for, inputs and outputs before the directives that it selects.
    fn of_name(
        &self,
        available: &[&'a Arc<Declaration>],
        host: &TemplateHost,
        name: &TemplateName,
    ) -> Vec<Target> {
        let matching = || {
            available
                .iter()
                .copied()
                .filter(|own| own.matched_by.iter().any(|one| one.is_match(&host.tokens)))
        };
        let mut targets = Vec::new();
        let mut members: Vec<Found> = matching().flat_map(|own| self.members(own)).collect();
        // `[(name)]` is one of each.
        members.sort_by_key(|own| own.is_output);
        for own in members {
            let written = if own.is_output { &name.output } else { &name.input };
            if written.as_deref() == Some(own.public) {
                let member = Some(own.name.to_string());
                targets.push(Target { declaration: Arc::clone(own.declaration), member });
            }
        }
        let written = name.input.iter().chain(&name.output);
        let written: Vec<String> = written.map(|name| format!("[{name}")).collect();
        let is_selector = |own: &&Arc<Declaration>| {
            let mut selectors = own.matched_by.iter().filter(|one| one.is_match(&host.tokens));
            let is_token = |token: &str, one: &str| {
                one.strip_prefix(token).is_some_and(|rest| rest.starts_with([']', '=']))
            };
            let is_written = |one: &String| written.iter().any(|token| is_token(token, one));
            selectors.any(|one| one.tokens.iter().any(is_written))
        };
        let classes = matching().filter(is_selector);
        targets.extend(classes.map(|own| Target { declaration: Arc::clone(own), member: None }));
        targets
    }

    /// The component of an element, or the directive whose selector has its name.
    fn of_tag(available: &[&Arc<Declaration>], host: &TemplateHost, tag: &str) -> Vec<Target> {
        let is_wanted = |own: &&&Arc<Declaration>| {
            let is_named = |tokens: &[String]| {
                own.is_component || tag.contains('-') && tokens.iter().any(|token| token == tag)
            };
            own.matched_by.iter().any(|one| one.is_match(&host.tokens) && is_named(&one.tokens))
        };
        let mut found: Vec<&&Arc<Declaration>> = available.iter().filter(is_wanted).collect();
        // Whatever the order of the imports is, the element is the component.
        found.sort_by_key(|own| !own.is_component);
        let target =
            |own: &&&Arc<Declaration>| Target { declaration: Arc::clone(own), member: None };
        found.iter().map(target).collect()
    }
}

fn has_pipe_name(own: &Declaration, name: &str) -> bool {
    own.pipe.as_deref() == Some(name)
}

/// The bytes from `start` to `end`, for the spans of the crate that reads templates.
fn span(own: web_mapper::Span) -> Span {
    Span { start: own.start, end: own.end }
}

/// The names in the closing tags, by the start of that in the opening tag.
fn closing_tags(document: &Document) -> FxHashMap<u32, Span> {
    let text = &*document.text;
    let whole = [Span::new(0, text.len())];
    let parts = document.inline.as_ref().map_or(&whole[..], |(inline, _)| &inline.templates);
    let mut ends = FxHashMap::default();
    for part in parts {
        let at = part.start;
        for own in markup::parse(part.text(text), Language::Html).elements {
            if let Some(close) = own.close {
                let close = Span { start: close.start + at, end: close.end + at };
                ends.insert(own.tag.start + at, close);
            }
        }
    }
    ends
}

/// Whether the project has several classes that can be the one that is meant: with `paths` the name is all that there is
/// to find it, and the types know more.
fn is_unclear(targets: &[Target]) -> bool {
    targets.iter().enumerate().any(|(i, one)| {
        targets[..i].iter().any(|other| {
            let is_same = one.declaration.class == other.declaration.class
                && one.member == other.member
                && one.declaration.file != other.declaration.file;
            is_same && matches!(one.declaration.origin, super::Origin::File(_))
        })
    })
}

impl Workspace {
    /// What the name at the offset of a template is for, and that name. Nothing for what only the DOM knows.
    pub(crate) fn template_targets(
        &self,
        document: &Document,
        offset: u32,
    ) -> Option<(Span, Vec<Target>)> {
        if document.language != Some(Language::Html) || !self.is_angular(document) {
            return None;
        }
        let text = &*document.text;
        let names = names(document);
        let pipe = names.pipes.iter().map(|own| span(*own)).find(|own| own.touches(offset));
        let before = &text[..offset as usize];
        let tag = before.rfind('<').map_or("", |at| &before[at..]);
        let is_closing = tag.starts_with("</") && !tag.contains('>');
        let ends = if is_closing { closing_tags(document) } else { FxHashMap::default() };
        let used = names.hosts.iter().find_map(|host| {
            let tag = host.tag.map(span);
            let mut tags = tag.into_iter().chain(tag.and_then(|own| ends.get(&own.start).copied()));
            if let Some(tag) = tags.find(|own| own.touches(offset)) {
                return Some((tag, host, None));
            }
            let name = host.names.iter().find(|name| span(name.span).touches(offset))?;
            Some((span(name.span), host, Some(name)))
        });
        // Most names are those of an expression, and to read what the project and its packages declare takes long.
        if pipe.is_none() && used.is_none() {
            return None;
        }
        let (scripts, installed) =
            (self.scripts_for(&document.path), self.installed(&document.path));
        let all = All::new(&scripts, &installed);
        let visible = || Some(self.visible(&all, document, offset, None)?.declarations);
        if let Some(pipe) = pipe {
            // Of several with the name, Angular takes the last.
            let is_named = |own: &&Arc<Declaration>| has_pipe_name(own, pipe.text(text));
            let declaration = visible()?.into_iter().rfind(is_named).cloned().or_else(|| {
                let scope = self.angular_scope(document, offset, None);
                scope.importable.iter().find(is_named).cloned()
            })?;
            return Some((pipe, vec![Target { declaration, member: Some("transform".into()) }]));
        }
        let (name, host, attribute) = used?;
        let available = visible()?;
        let targets = match attribute {
            Some(attribute) => all.entries.of_name(&available, host, attribute),
            None => Entries::of_tag(&available, host, name.text(text)),
        };
        (!targets.is_empty() && !is_unclear(&targets)).then_some((name, targets))
    }

    /// Where the class or the member is declared, for a file that uses it.
    pub(crate) fn target_locations(&self, path: &str, target: &Target) -> Vec<lsproto::Location> {
        let Target { declaration, member } = target;
        let places = |own: &Declaration, member: Option<&str>| -> Vec<lsproto::Location> {
            let Some(text) = self.index.text(&own.file) else {
                return Vec::new();
            };
            let places = angular_member(&own.file, &text, &own.class, member);
            // shortcut: with `preserveSymlinks` the programs have the path of the link; if that is used, ask them.
            let is_package = own.file.contains("/node_modules/");
            let path =
                if is_package { self.index.real_path(&own.file) } else { own.file.to_string() };
            let file = self.other_document(&path, text);
            places.into_iter().map(|own| file.location(span(own))).collect()
        };
        let found = places(declaration, member.as_deref());
        if !found.is_empty() || member.is_none() {
            return found;
        }
        // The method can be one of a class that is no pipe.
        if target.is_pipe() {
            return places(declaration, None);
        }
        // `inputs: ['name']` can be about a member of a class that it extends.
        let (scripts, installed) = (self.scripts_for(&declaration.file), self.installed(path));
        let all = All::new(&scripts, &installed);
        let mut seen: FxHashSet<usize> = FxHashSet::default();
        let mut queue = all.entries.classes(&declaration.parent);
        while let Some(own) = queue.pop() {
            if seen.insert(Arc::as_ptr(own).addr()) {
                let found = places(own, member.as_deref());
                if !found.is_empty() {
                    return found;
                }
                queue.extend(all.entries.classes(&own.parent));
            }
        }
        Vec::new()
    }

    /// The component, directive or pipe that the word at the offset of a script names, by its class or an import of it, or
    /// the input or output that it declares.
    pub(crate) fn script_target(
        &self,
        path: &str,
        text: &str,
        word: &str,
        offset: u32,
    ) -> Option<Target> {
        // Most words are neither, and to look at the file is much less than to look at all.
        let member = text.contains("@angular/core").then(|| {
            angular_facts(path, text).classes.into_iter().find(|own| {
                own.inputs.iter().chain(&own.outputs).any(|(_, name)| name == word)
                    && angular_member(path, text, &own.name, Some(word))
                        .into_iter()
                        .any(|place| span(place).touches(offset))
            })
        });
        let (class, member) = match member.flatten() {
            Some(class) => (class.name, Some(word.to_string())),
            None if word.starts_with(|c: char| c.is_ascii_uppercase()) => (word.to_string(), None),
            None => return None,
        };
        let is_imported = member.is_none() && imports(text).iter().any(|(name, _)| *name == word);
        let scripts = self.scripts_for(path);
        let mut declarations = scripts.iter().flat_map(|facts| &facts.declarations);
        let is_wanted =
            |own: &&Arc<Declaration>| own.class == class && (*own.file == *path || is_imported);
        Some(Target { declaration: Arc::clone(declarations.find(is_wanted)?), member })
    }

    /// Where templates use the component, directive or pipe, or the input or output.
    pub(crate) fn template_uses(&self, target: &Target) -> Vec<lsproto::Location> {
        let declaration = &target.declaration;
        let is_member = target.member.is_some();
        let scripts = self.scripts();
        let all = || scripts.iter().flat_map(|facts| &facts.declarations);
        let mut names: Vec<&str> = Vec::new();
        if let Some(member) = &target.member {
            let own = declaration.members.iter().filter(|own| own.name == *member);
            names.extend(own.map(|own| &*own.public));
            // Those that have it from a host directive can give it another name.
            // shortcut: only those of the project, if a package does that with a directive its other names are missing.
            let exposed = all().flat_map(|own| &own.hosts).flat_map(|(_, members)| members);
            let others: Vec<&str> =
                exposed.filter(|own| names.contains(&&*own.name)).map(|own| &*own.public).collect();
            names.extend(others);
        } else {
            names.extend(declaration.pipe.as_deref());
            for selector in &declaration.selectors {
                // An element that all templates have says less than the attribute.
                let is_own = |tag: &&str| {
                    tag.contains('-') && !tag.starts_with("ng-") || selector.attributes.is_empty()
                };
                let tag = selector.tag.as_deref().filter(is_own);
                names.extend(tag.or_else(|| selector.attributes.first().map(String::as_str)));
            }
        }
        let mut written = names.clone();
        if is_member {
            // `[(name)]` is also for `nameChange`, and `else` for `ngIfElse`.
            written.extend(names.iter().filter_map(|name| name.strip_suffix("Change")));
            let selectors = all().chain([declaration]).flat_map(|own| &own.selectors);
            let directives = selectors.flat_map(|own| &own.attributes);
            let is_start = |own: &&String| names.iter().any(|name| name.starts_with(&***own));
            written.extend(directives.filter(is_start).map(String::as_str));
        }
        let is_used = |text: &str| {
            let has =
                |name: &&str| memchr::memmem::find(text.as_bytes(), name.as_bytes()).is_some();
            written.iter().any(has)
        };
        let tests = self.scripts_that(|path| {
            super::is_test(path) && self.index.text(path).is_some_and(|text| is_used(&text))
        });
        let with_tests = [&*scripts, &*tests].concat();
        let mut found = Vec::new();
        let templates = self.index.files_with_extension(".html");
        let templates = templates.iter().filter_map(|path| {
            let text = self.index.text(path).filter(|text| is_used(text))?;
            self.document_with_text(path, text).filter(|document| self.is_angular(document))
        });
        let inline = with_tests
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
        let documents = templates.chain(inline);
        let documents: Vec<(Arc<Installed>, Document)> =
            documents.map(|document| (self.installed(&document.path), document)).collect();
        // What there is to look in is the same for all templates of a package.
        for group in documents.chunk_by(|(a, _), (b, _)| Arc::ptr_eq(a, b)) {
            let all = All::new(&with_tests, &group[0].0);
            for (_, document) in group {
                let uses = self.uses(&all, document, target, &names);
                found.extend(uses.into_iter().map(|span| document.location(span)));
            }
        }
        found
    }

    /// Where the templates of a test have the input or output that is declared at the place, if it has its own name there.
    pub(crate) fn uses_in_test(&self, document: &Document, place: Span) -> Vec<Span> {
        let (path, text) = (&*document.path, &*document.text);
        let word = place.text(text);
        // Few tests have the name in a template, and to read what the project declares takes long.
        let Some(template) = self.inline_document(path, Arc::clone(&document.text)).filter(|own| {
            let inline = own.inline.iter().flat_map(|(inline, _)| &inline.templates);
            inline.into_iter().any(|part| part.text(text).contains(word))
        }) else {
            return Vec::new();
        };
        let target = self.script_target(path, text, word, place.start).filter(|target| {
            let mut members = target.declaration.members.iter();
            // `@Input('size') size` keeps its name in templates.
            let end = text[place.end as usize..].find([';', '\n']);
            let line = &text[..end.map_or(text.len(), |end| place.end as usize + end)];
            let line = &line[line[..place.start as usize].rfind(['@', ';', '{']).unwrap_or(0)..];
            let is_written = ["'", "\"", "`"]
                .iter()
                .any(|quote| line.contains(&format!("{quote}{word}{quote}")));
            target.member.is_some()
                && !is_written
                && members.any(|own| own.name == word && own.public == word)
        });
        let Some(target) = target else {
            return Vec::new();
        };
        let (scripts, installed) = (self.scripts_for(path), self.installed(path));
        let uses = self.uses(&All::new(&scripts, &installed), &template, &target, &[word]);
        let names = uses.into_iter().filter_map(|own| {
            let start = own.start + own.text(text).find(word)? as u32;
            let name = Span { start, end: start + place.end - place.start };
            // `[(size)]` is for `sizeChange`, too.
            let is_whole = own.text(text).trim_matches(|c| "[()]".contains(c)) == word;
            is_whole.then_some(name)
        });
        names.collect()
    }

    fn uses(&self, all: &All, document: &Document, target: &Target, names: &[&str]) -> Vec<Span> {
        let text = &*document.text;
        // A script can have the templates of several components.
        let mut visible: FxHashMap<Option<u32>, Option<Visible>> = FxHashMap::default();
        let mut has = |offset: u32, test: &dyn Fn(&[&Arc<Declaration>]) -> bool| {
            let inline = document.inline.as_ref().and_then(|(inline, _)| inline.at(offset));
            let visible = visible
                .entry(inline.map(|part| part.start))
                .or_insert_with(|| self.visible(all, document, offset, None));
            visible.as_ref().is_some_and(|own| test(&own.declarations))
        };
        let of_template = super::names(document);
        if target.is_pipe() {
            let is_own = |own: &&Arc<Declaration>| {
                target.is(&Target { declaration: Arc::clone(own), member: None })
            };
            let pipes = of_template.pipes.into_iter().map(span);
            let named = pipes.filter(|own| names.contains(&own.text(text)));
            return named.filter(|own| has(own.start, &|all| all.iter().any(is_own))).collect();
        }
        let ends = closing_tags(document);
        let mut uses = Vec::new();
        for host in &of_template.hosts {
            if let Some(tag) = host.tag.map(span)
                && names.contains(&tag.text(text))
                && has(tag.start, &|available| {
                    let targets = Entries::of_tag(available, host, tag.text(text));
                    targets.iter().any(|own| own.is(target))
                })
            {
                uses.push(tag);
                uses.extend(ends.get(&tag.start));
                continue;
            }
            for name in &host.names {
                let mut written = name.input.iter().chain(&name.output);
                if written.any(|own| names.contains(&&**own))
                    && has(name.span.start, &|available| {
                        let targets = all.entries.of_name(available, host, name);
                        targets.iter().any(|own| own.is(target))
                    })
                {
                    uses.push(span(name.span));
                }
            }
        }
        uses
    }
}
