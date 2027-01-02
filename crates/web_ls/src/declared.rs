//! Where the names that a script imports are declared.

use std::sync::{Arc, Mutex, OnceLock};

use rustc_hash::FxHashMap;
use tsrs_core::tspath;
use web_index::is_plain_script;

use crate::Workspace;
use crate::angular::is_commented;
use crate::imports::imported;
use crate::project::package_of;

/// Files that export from each other can go in circles.
const MOST_STEPS: usize = 16;

/// A class and the file that declares it. A component of Vue is the `default` of its file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Declared {
    pub name: String,
    pub file: Box<str>,
}

/// What a request has found out. The next one starts again, so a change needs no care.
#[derive(Default)]
pub struct Known {
    declared: Mutex<FxHashMap<(Box<str>, Box<str>), Option<Declared>>>,
    /// The only file that declares a class, by its name.
    files: Mutex<FxHashMap<Box<str>, Option<Box<str>>>>,
    other_names: OnceLock<FxHashMap<Box<str>, Vec<String>>>,
}

fn is_part(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '$')
}

pub fn words<'a>(text: &'a str, word: &'a str) -> impl Iterator<Item = usize> + 'a {
    text.match_indices(word).map(|(at, _)| at).filter(move |at| {
        !text[..*at].ends_with(is_part) && !text[at + word.len()..].starts_with(is_part)
    })
}

/// Where the code has the words: a comment can have a declaration that is no longer there.
fn in_code<'a>(text: &'a str, word: &'a str) -> impl Iterator<Item = usize> + 'a {
    words(text, word).filter(|&at| !is_commented(text, at))
}

fn declares(text: &str, class: &str) -> bool {
    text.contains(class) && in_code(text, &format!("class {class}")).next().is_some()
}

impl Workspace {
    /// What the script calls `name`. None if that is not known.
    pub(crate) fn declared(&self, path: &str, name: &str) -> Option<Declared> {
        let known = &self.known.names.declared;
        let key = (path.into(), name.into());
        if let Some(found) = known.lock().unwrap().get(&key) {
            return found.clone();
        }
        let found = self.declared_within(path, name, MOST_STEPS);
        known.lock().unwrap().insert(key, found.clone());
        found
    }

    fn declared_within(&self, path: &str, name: &str, steps: usize) -> Option<Declared> {
        let text = self.index.text(path)?;
        let imported = imported(&text);
        let mut own = imported.iter().filter(|own| own.name == name);
        if let Some(own) = own.find(|own| !is_commented(&text, own.start)) {
            return self.exported(path, own.specifier, own.original, steps.checked_sub(1)?);
        }
        declares(&text, name).then(|| Declared { name: name.to_string(), file: path.into() })
    }

    /// The file that an import is from. For an alias such as `@/name`, the only one that ends with the rest of the path.
    pub(crate) fn module(&self, from: &str, specifier: &str) -> Option<(String, Arc<str>)> {
        if !specifier.starts_with('.') {
            let (_, rest) =
                specifier.split_once('/').filter(|_| !self.is_package(from, specifier))?;
            let ends = [format!("/{rest}"), format!("/{rest}.ts"), format!("/{rest}/index.ts")];
            let components =
                self.index.files_with_extension(".vue").into_iter().map(|path| Box::from(&*path));
            let scripts = self.index.plain_scripts().into_iter();
            let mut files = scripts.chain(components).filter(|path| {
                !path.contains("/node_modules/") && ends.iter().any(|end| path.ends_with(end))
            });
            let file = files.next().filter(|_| files.next().is_none())?;
            return self.index.text(&file).map(|text| (file.to_string(), text));
        }
        let path = tspath::resolve_path(&tspath::get_directory_path(from), &[specifier]);
        let path = path.strip_suffix(".js").unwrap_or(&path);
        let files = [path.to_string(), format!("{path}.ts"), format!("{path}/index.ts")];
        files.into_iter().find_map(|path| self.index.text(&path).map(|text| (path, text)))
    }

    /// What a module exports as `name`.
    fn exported(&self, from: &str, specifier: &str, name: &str, steps: usize) -> Option<Declared> {
        if !specifier.starts_with('.') {
            return self.aliased(from, specifier, name, steps.checked_sub(1)?);
        }
        let (path, text) = self.module(from, specifier)?;
        if name == "default" {
            let mark = "export default class";
            let own = in_code(&text, mark).next().map(|at| text[at + mark.len()..].trim_start());
            let class = own.and_then(|rest| rest.split([' ', '{', '<']).next());
            let is_file = !is_plain_script(&path);
            let name = if is_file { name } else { class? };
            return Some(Declared { name: name.to_string(), file: path.into() });
        }
        if declares(&text, name) {
            return Some(Declared { name: name.to_string(), file: path.into() });
        }
        let steps = steps.checked_sub(1)?;
        let source = |rest: &str| {
            let rest = rest.trim_start().strip_prefix("from")?.trim_start();
            let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\''))?;
            rest[1..].split(quote).next().map(str::to_string)
        };
        let exports = || {
            let mark = "export";
            in_code(&text, mark).map(|at| text[at + mark.len()..].trim_start())
        };
        // A name that a file exports itself hides those of `export *`.
        let own = exports().find_map(|rest| {
            let (list, after) = rest.strip_prefix('{')?.split_once('}')?;
            let original = list.split(',').map(str::trim).find_map(|own| {
                let own = own.trim_start_matches("type ");
                let (original, exported) = own.split_once(" as ").unwrap_or((own, own));
                (exported.trim() == name).then(|| original.trim())
            })?;
            Some((source(after), original))
        });
        if let Some((from, original)) = own {
            return match from {
                Some(specifier) => self.exported(&path, &specifier, original, steps),
                None => self.declared_within(&path, original, steps),
            };
        }
        let mut found = exports().filter_map(|rest| {
            self.exported(&path, &source(rest.strip_prefix('*')?)?, name, steps)
        });
        let first = found.next()?;
        found.all(|own| own == first).then_some(first)
    }

    /// What is neither a relative path nor a package is an alias of the project: that is known if one class has the
    /// name, and no other is exported under it.
    fn aliased(&self, from: &str, specifier: &str, name: &str, steps: usize) -> Option<Declared> {
        if self.is_package(from, specifier) {
            return None;
        }
        if let Some((file, _)) = self.module(from, specifier) {
            let own = format!("./{}", tspath::get_base_file_name(&file));
            let component = self.exported(&file, &own, name, steps);
            if let Some(own) = component.filter(|own| !is_plain_script(&own.file)) {
                return Some(own);
            }
        }
        let known = &self.known.names.files;
        if let Some(file) = known.lock().unwrap().get(name) {
            return file.clone().map(|file| Declared { name: name.to_string(), file });
        }
        let file = self.only_file(name);
        known.lock().unwrap().insert(name.into(), file.clone());
        file.map(|file| Declared { name: name.to_string(), file })
    }

    /// The file that declares the class, if there is one and no script gives the name to something else.
    fn only_file(&self, name: &str) -> Option<Box<str>> {
        if self.scripts_with(&format!("as {name}")).next().is_some() {
            return None;
        }
        let mut files = self.until_cancelled(self.index.plain_scripts()).filter(|path| {
            !path.contains("/node_modules/")
                && self.index.text(path).is_some_and(|text| declares(&text, name))
        });
        let file = files.next()?;
        files.next().is_none().then_some(file)
    }

    fn is_package(&self, from: &str, specifier: &str) -> bool {
        let package = package_of(specifier);
        let mut directory = tspath::get_directory_path(from);
        loop {
            let manifest = ["node_modules", package, "package.json"];
            if self.index.text(&tspath::combine_paths(&directory, &manifest)).is_some() {
                return true;
            }
            let parent = tspath::get_directory_path(&directory);
            if parent == directory {
                return false;
            }
            directory = parent;
        }
    }

    fn scripts_with(&self, name: &str) -> impl Iterator<Item = Arc<str>> {
        self.until_cancelled(self.index.plain_scripts())
            .filter(|path| !path.contains("/node_modules/"))
            .filter_map(|path| self.index.text(&path))
            .filter(move |text| text.contains(name) && words(text, name).next().is_some())
    }

    /// Whether a script imports this class under its name, not another one. None if that is not known.
    pub(crate) fn imports_class(&self, path: &str, class: &str, file: &str) -> Option<bool> {
        let text = self.index.text(path)?;
        imported(&text).iter().find(|own| own.name == class)?;
        self.declared(path, class).map(|own| *own.file == *file && own.name == class)
    }

    /// The names that scripts import or export the class with, if they are not its own.
    pub(crate) fn other_names(&self, class: &str) -> &[String] {
        let known = self.known.names.other_names.get_or_init(|| {
            let mut known: FxHashMap<Box<str>, Vec<String>> = FxHashMap::default();
            // Without the space after it: a class can have the name `as`.
            let mark = " as";
            for text in self.scripts_with("as") {
                for (at, _) in text.match_indices(mark) {
                    // Names can have characters that are neither letters nor digits, but none of ASCII.
                    let is_name = |c: char| is_part(c) || !c.is_ascii();
                    let class = &text[text[..at].trim_end_matches(is_name).len()..at];
                    let Some(rest) = text[at + mark.len()..].strip_prefix(' ') else {
                        continue;
                    };
                    let name = &rest[..rest.find(|c| !is_part(c)).unwrap_or(rest.len())];
                    if !class.is_empty() && name != class {
                        let names = known.entry(class.into()).or_default();
                        if !names.iter().any(|own| own == name) {
                            names.push(name.to_string());
                        }
                    }
                }
            }
            known
        });
        known.get(class).map_or(&[], Vec::as_slice)
    }
}
