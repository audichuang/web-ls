//! Where the names that a script imports are declared.

use std::sync::Arc;

use tsrs_core::tspath;
use web_index::is_plain_script;

use crate::Workspace;
use crate::imports::imported;
use crate::project::package_of;

/// Files that export from each other can go in circles.
const MOST_STEPS: usize = 16;

/// A class and the file that declares it. A component of Vue is the `default` of its file.
#[derive(Debug, PartialEq, Eq)]
pub struct Declared {
    pub name: String,
    pub file: Box<str>,
}

fn is_part(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '$')
}

fn has_word(text: &str, word: &str) -> bool {
    text.match_indices(word).any(|(at, _)| {
        !text[..at].ends_with(is_part) && !text[at + word.len()..].starts_with(is_part)
    })
}

fn declares(text: &str, class: &str) -> bool {
    text.contains(class) && has_word(text, &format!("class {class}"))
}

impl Workspace {
    /// What the script calls `name`. None if that is not known.
    pub(crate) fn declared(&self, path: &str, name: &str) -> Option<Declared> {
        self.declared_within(path, name, MOST_STEPS)
    }

    fn declared_within(&self, path: &str, name: &str, steps: usize) -> Option<Declared> {
        let text = self.index.text(path)?;
        if let Some(own) = imported(&text).iter().find(|own| own.name == name) {
            return self.exported(path, own.specifier, own.original, steps.checked_sub(1)?);
        }
        declares(&text, name).then(|| Declared { name: name.to_string(), file: path.into() })
    }

    /// What a module exports as `name`.
    fn exported(&self, from: &str, specifier: &str, name: &str, steps: usize) -> Option<Declared> {
        if !specifier.starts_with('.') {
            return self.aliased(from, specifier, name);
        }
        let path = tspath::resolve_path(&tspath::get_directory_path(from), &[specifier]);
        let path = path.strip_suffix(".js").unwrap_or(&path);
        let files = [path.to_string(), format!("{path}.ts"), format!("{path}/index.ts")];
        let (path, text) =
            files.into_iter().find_map(|path| self.index.text(&path).map(|text| (path, text)))?;
        if name == "default" {
            let own = text.split_once("export default class ").map(|(_, rest)| rest);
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
            let mark = "export ";
            text.match_indices(mark).map(|(at, _)| &text[at + mark.len()..])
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
    fn aliased(&self, from: &str, specifier: &str, name: &str) -> Option<Declared> {
        let package = package_of(specifier);
        let mut directory = tspath::get_directory_path(from);
        loop {
            let manifest = ["node_modules", package, "package.json"];
            if self.index.text(&tspath::combine_paths(&directory, &manifest)).is_some() {
                return None;
            }
            let parent = tspath::get_directory_path(&directory);
            if parent == directory {
                break;
            }
            directory = parent;
        }
        if self.scripts_with(&format!("as {name}")).next().is_some() {
            return None;
        }
        let mut files = self.index.plain_scripts().into_iter().filter(|path| {
            !path.contains("/node_modules/")
                && self.index.text(path).is_some_and(|text| declares(&text, name))
        });
        let file = files.next()?;
        files.next().is_none().then(|| Declared { name: name.to_string(), file })
    }

    fn scripts_with(&self, words: &str) -> impl Iterator<Item = Arc<str>> {
        self.index
            .plain_scripts()
            .into_iter()
            .filter(|path| !path.contains("/node_modules/"))
            .filter_map(|path| self.index.text(&path))
            .filter(move |text| text.contains(words) && has_word(text, words))
    }

    /// Whether a script imports this class under its name, not another one. None if that is not known.
    pub(crate) fn imports_class(&self, path: &str, class: &str, file: &str) -> Option<bool> {
        let text = self.index.text(path)?;
        imported(&text).iter().find(|own| own.name == class)?;
        self.declared(path, class).map(|own| *own.file == *file && own.name == class)
    }

    /// The names that scripts import or export the class with, if they are not its own.
    pub(crate) fn other_names(&self, class: &str) -> Vec<String> {
        let mark = format!("{class} as ");
        let mut names = Vec::new();
        for text in self.scripts_with(mark.trim_end()) {
            for (at, _) in text.match_indices(&mark) {
                let rest = &text[at + mark.len()..];
                let end = rest.find(|c| !is_part(c)).unwrap_or(rest.len());
                let name = rest[..end].to_string();
                if !text[..at].ends_with(is_part) && name != class && !names.contains(&name) {
                    names.push(name);
                }
            }
        }
        names
    }
}
