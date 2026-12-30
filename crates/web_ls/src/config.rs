//! `package.json` and `tsconfig.json`: completion, explanations and the files they name.

use std::fmt::Write as _;

use tsrs_core::tspath;
use tsrs_ls::lsconv::file_name_to_document_uri;
use tsrs_lsproto::{self as lsproto, CompletionItemKind};
use tsrs_tsoptions::{
    CommandLineOption, CommandLineOptionKind, DefaultValueDescription, OPTIONS_DECLARATIONS,
};
use web_syntax::Span;

use crate::Workspace;
use crate::document::Document;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Package,
    Project,
}

impl Kind {
    fn of(path: &str) -> Option<Kind> {
        let name = path.rsplit('/').next()?;
        let stem = name.strip_suffix(".json")?;
        if name == "package.json" {
            return Some(Kind::Package);
        }
        ["tsconfig", "jsconfig"]
            .iter()
            .any(|base| {
                stem.strip_prefix(base).is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
            })
            .then_some(Kind::Project)
    }
}

pub fn is_config(path: &str) -> bool {
    Kind::of(path).is_some()
}

/// Fields of `package.json`: the name, what to insert, and what it is.
const FIELDS: &[(&str, &str, &str)] = &[
    ("name", "\"$0\"", "The name of the package."),
    ("version", "\"${0:0.0.0}\"", "The version, in the form `major.minor.patch`."),
    ("description", "\"$0\"", "What the package is for. Searches on npm show it."),
    ("private", "${0:true}", "If true, npm refuses to publish the package."),
    ("type", "\"${0:module}\"", "What `.js` files are: ES modules (`module`) or `commonjs`."),
    ("scripts", "{\n\t$0\n}", "Commands for `npm run`."),
    ("dependencies", "{\n\t$0\n}", "The packages this one needs to run."),
    ("devDependencies", "{\n\t$0\n}", "The packages needed only to develop this one."),
    ("peerDependencies", "{\n\t$0\n}", "Packages the project that installs this one has to have."),
    ("peerDependenciesMeta", "{\n\t$0\n}", "Marks peer dependencies as optional."),
    ("optionalDependencies", "{\n\t$0\n}", "Packages whose installation is allowed to fail."),
    ("bundleDependencies", "[$0]", "The dependencies that are published with the package."),
    ("overrides", "{\n\t$0\n}", "Versions npm uses instead of those that dependencies ask for."),
    ("resolutions", "{\n\t$0\n}", "Versions Yarn uses instead of those that dependencies ask for."),
    ("pnpm", "{\n\t$0\n}", "Settings of pnpm."),
    ("workspaces", "[\"${0:packages/*}\"]", "The directories with the packages of a monorepo."),
    ("packageManager", "\"$0\"", "The package manager and its version, such as `pnpm@10.0.0`."),
    ("main", "\"$0\"", "The file that `require` of the package loads."),
    ("module", "\"$0\"", "The entry point as an ES module, for bundlers."),
    ("browser", "\"$0\"", "The entry point for browsers, for bundlers."),
    ("types", "\"$0\"", "The file with the types of the package."),
    ("typings", "\"$0\"", "The same as `types`."),
    ("typesVersions", "{\n\t$0\n}", "Other types for some versions of TypeScript."),
    ("exports", "{\n\t\"${1:.}\": \"$0\"\n}", "The entry points, and all that can be imported."),
    (
        "imports",
        "{\n\t\"#$1\": \"$0\"\n}",
        "Names starting with `#` for modules inside the package.",
    ),
    ("bin", "\"$0\"", "The commands the package installs."),
    ("files", "[\"$0\"]", "The files that are published."),
    ("sideEffects", "${0:false}", "Whether importing a module does something by itself."),
    ("engines", "{\n\t\"node\": \"$0\"\n}", "The versions of Node.js the package works with."),
    ("devEngines", "{\n\t$0\n}", "The runtime and package manager to develop the package with."),
    ("os", "[\"$0\"]", "The operating systems the package works on."),
    ("cpu", "[\"$0\"]", "The processors the package works on."),
    ("libc", "[\"$0\"]", "The C libraries the package works with."),
    ("keywords", "[\"$0\"]", "Words to find the package by."),
    ("author", "\"$0\"", "Who wrote the package."),
    ("contributors", "[$0]", "Who helped."),
    ("maintainers", "[$0]", "Who maintains the package."),
    ("license", "\"${0:MIT}\"", "The license, as an SPDX identifier."),
    ("homepage", "\"$0\"", "The website of the package."),
    ("repository", "{\n\t\"type\": \"git\",\n\t\"url\": \"$0\"\n}", "Where the source is."),
    ("bugs", "\"$0\"", "Where to report problems."),
    ("funding", "\"$0\"", "Where to support the package."),
    ("man", "\"$0\"", "The manual pages."),
    ("directories", "{\n\t$0\n}", "Where the parts of the package are."),
    ("config", "{\n\t$0\n}", "Settings that scripts read from the environment."),
    ("publishConfig", "{\n\t$0\n}", "Settings for publishing."),
    ("gypfile", "${0:true}", "Whether to build the package with node-gyp."),
];

const DEPENDENCIES: [&str; 7] = [
    "dependencies",
    "devDependencies",
    "peerDependencies",
    "optionalDependencies",
    "overrides",
    "resolutions",
    "bundleDependencies",
];

const SCRIPTS: [&str; 14] = [
    "dev",
    "build",
    "start",
    "test",
    "lint",
    "format",
    "typecheck",
    "preview",
    "prepare",
    "prepublishOnly",
    "preinstall",
    "postinstall",
    "clean",
    "watch",
];

/// Fields of `tsconfig.json` besides the compiler options.
const PROJECT_FIELDS: &[(&str, &str, &str)] = &[
    ("compilerOptions", "{\n\t$0\n}", "How TypeScript checks and compiles the project."),
    ("extends", "\"$0\"", "The configuration this one starts from."),
    ("include", "[\"${0:src}\"]", "The files and directories of the project."),
    ("exclude", "[\"$0\"]", "What to leave out of `include`."),
    ("files", "[\"$0\"]", "The files of the project, one by one."),
    ("references", "[{ \"path\": \"$0\" }]", "The projects this one depends on."),
    ("watchOptions", "{\n\t$0\n}", "How `--watch` follows files."),
    ("typeAcquisition", "{\n\t$0\n}", "Which types to download for JavaScript projects."),
    ("compileOnSave", "${0:true}", "Whether editors compile a file when it is saved."),
];

/// What a string or a gap in JSON is.
#[derive(Debug, Default)]
struct Place {
    /// The keys of the objects and arrays around it; arrays have an empty one.
    path: Vec<String>,
    /// The key of a value.
    key: Option<String>,
    is_key: bool,
    /// The text without the quotes.
    span: Span,
    is_quoted: bool,
    /// Whether a colon follows.
    has_value: bool,
    /// The keys the object already has.
    keys: Vec<String>,
}

struct Level {
    is_object: bool,
    name: Option<String>,
    key: Option<String>,
    after_colon: bool,
    keys: Vec<String>,
}

/// Reads JSON with comments up to the offset. It can be incomplete.
fn place_at(text: &str, offset: usize) -> Option<Place> {
    let bytes = text.as_bytes();
    let mut levels: Vec<Level> = Vec::new();
    let mut at = 0;
    let mut found: Option<Place> = None;
    let describe = |levels: &[Level], span: Span, is_quoted: bool| {
        let level = levels.last()?;
        let is_key = level.is_object && !level.after_colon;
        Some(Place {
            path: levels.iter().skip(1).map(|l| l.name.clone().unwrap_or_default()).collect(),
            key: if level.is_object && level.after_colon { level.key.clone() } else { None },
            is_key,
            span,
            is_quoted,
            has_value: text[span.end as usize + usize::from(is_quoted)..]
                .trim_start()
                .starts_with(':'),
            keys: Vec::new(),
        })
    };
    let mut depth_found = 0;
    while at < bytes.len() {
        if found.is_none() && at >= offset {
            found = Some(describe(&levels, Span::new(offset, offset), false)?);
            depth_found = levels.len();
        }
        match bytes[at] {
            b'"' => {
                let start = at + 1;
                at = start;
                while at < bytes.len() && !matches!(bytes[at], b'"' | b'\n') {
                    at += if bytes[at] == b'\\' { 2 } else { 1 };
                }
                let end = at.min(bytes.len());
                let span = Span::new(start, end);
                let content = text.get(start..end)?;
                if found.is_none() && (start..=end).contains(&offset) {
                    found = Some(describe(&levels, span, bytes.get(end) == Some(&b'"'))?);
                    depth_found = levels.len();
                }
                if let Some(level) = levels.last_mut()
                    && level.is_object
                    && !level.after_colon
                {
                    if !(start..=end).contains(&offset) {
                        level.keys.push(content.to_string());
                    }
                    level.key = Some(content.to_string());
                }
                at = end + 1;
                continue;
            }
            b'/' if bytes.get(at + 1) == Some(&b'/') => {
                at += memchr::memchr(b'\n', &bytes[at..]).unwrap_or(bytes.len() - at);
                if found.is_none() && offset <= at {
                    return None;
                }
                continue;
            }
            b'/' if bytes.get(at + 1) == Some(&b'*') => {
                at += memchr::memmem::find(&bytes[at..], b"*/").map_or(bytes.len() - at, |n| n + 2);
                if found.is_none() && offset < at {
                    return None;
                }
                continue;
            }
            b'{' | b'[' => {
                let name = levels.last().and_then(|level| level.key.clone());
                levels.push(Level {
                    is_object: bytes[at] == b'{',
                    name,
                    key: None,
                    after_colon: false,
                    keys: Vec::new(),
                });
            }
            b'}' | b']' => {
                let closed = levels.pop();
                if found.is_some() && levels.len() < depth_found {
                    if let (Some(place), Some(closed)) = (&mut found, closed) {
                        place.keys = closed.keys;
                    }
                    return found;
                }
            }
            b':' => {
                if let Some(level) = levels.last_mut() {
                    level.after_colon = true;
                }
            }
            b',' => {
                if let Some(level) = levels.last_mut() {
                    level.after_colon = false;
                    level.key = level.key.take().filter(|_| !level.is_object);
                }
            }
            _ => {}
        }
        at += 1;
    }
    if let (Some(place), Some(level)) = (&mut found, levels.get(depth_found.wrapping_sub(1))) {
        place.keys.clone_from(&level.keys);
    }
    found
}

fn options() -> impl Iterator<Item = &'static CommandLineOption> {
    OPTIONS_DECLARATIONS.iter().copied().filter(|option| {
        !option.is_command_line_only && !option.name.is_empty() && option.description.is_some()
    })
}

fn option_values(option: &'static CommandLineOption) -> Vec<&'static str> {
    let of = |option: &'static CommandLineOption| match option.kind {
        CommandLineOptionKind::Boolean => vec!["true", "false"],
        _ => option.enum_map().map_or_else(Vec::new, |values| values.keys().copied().collect()),
    };
    match option.elements() {
        Some(element) => of(element),
        None => of(option),
    }
}

fn explain_option(option: &'static CommandLineOption) -> String {
    let mut text =
        option.description.map_or_else(String::new, |description| description.localize(&[]));
    let default = match &option.default_value_description {
        DefaultValueDescription::Bool(value) => Some(value.to_string()),
        DefaultValueDescription::Str(value) => Some((*value).to_string()),
        DefaultValueDescription::Message(value) => Some(value.localize(&[])),
        _ => None,
    };
    if let Some(default) = default.filter(|default| !default.is_empty()) {
        let _ = write!(text, "\n\nDefault: `{}`", default.replace('`', ""));
    }
    text + &format!(
        "\n\n[TSConfig Reference](https://www.typescriptlang.org/tsconfig/#{})",
        option.name
    )
}

/// Whether the place is directly in the object with this key.
fn is_in(place: &Place, key: &str) -> bool {
    matches!(place.path.as_slice(), [only] if only == key)
}

fn dependency_version(workspace: &Workspace, directory: &str, name: &str) -> Option<String> {
    let manifest = package_file(workspace, directory, name)?;
    let text = workspace.index.text(&manifest)?;
    let rest = text.split_once("\"version\"")?.1.trim_start().strip_prefix(':')?;
    Some(rest.trim_start().strip_prefix('"')?.split('"').next()?.to_string())
}

/// The `package.json` of an installed package.
fn package_file(workspace: &Workspace, directory: &str, name: &str) -> Option<String> {
    let mut directory = directory.to_string();
    loop {
        let package = tspath::combine_paths(&directory, &["node_modules", name]);
        if workspace.index.entries(&package).files.iter().any(|file| file == "package.json") {
            return Some(tspath::combine_paths(&package, &["package.json"]));
        }
        let parent = tspath::get_directory_path(&directory);
        if parent == directory {
            return None;
        }
        directory = parent;
    }
}

impl Workspace {
    /// Completion in the two files; None for others.
    #[expect(
        clippy::literal_string_with_formatting_args,
        reason = "Snippets have placeholders of the same form."
    )]
    pub(crate) fn complete_config(
        &self,
        document: &Document,
        position: lsproto::Position,
    ) -> Option<lsproto::CompletionResponse> {
        let kind = Kind::of(&document.path)?;
        let text = &*document.text;
        let offset = document.offset(position) as usize;
        let place = place_at(text, offset)?;
        let mut span = place.span;
        if place.is_quoted {
            span = Span { start: span.start - 1, end: span.end + 1 };
        } else if text[..span.start as usize].ends_with('"') {
            span.start -= 1;
        } else {
            // A word without quotes: `tru`
            let word = |c: char| c.is_alphanumeric() || c == '_';
            span.start = text[..offset].trim_end_matches(word).len() as u32;
            span.end =
                (offset + text[offset..].find(|c| !word(c)).unwrap_or(text.len() - offset)) as u32;
        }
        let mut items = self.items(document, span.start, span.end);
        let mut add_key = |name: &str, value: &str, help: Option<String>| {
            if place.keys.iter().any(|key| key == name) {
                return;
            }
            let quoted = format!("\"{name}\"");
            let added = items.push(name, quoted.clone(), CompletionItemKind::PROPERTY);
            let added = added.filter(quoted.clone()).markdown(help);
            if !place.has_value && !value.is_empty() {
                added.snippet(&format!("{quoted}: {value}"));
            }
        };
        let directory = tspath::get_directory_path(&document.path);
        if place.is_key {
            match kind {
                Kind::Package if place.path.is_empty() => {
                    for (name, value, help) in FIELDS {
                        add_key(name, value, Some((*help).to_string()));
                    }
                }
                Kind::Package if is_in(&place, "scripts") => {
                    for name in SCRIPTS {
                        add_key(name, "\"$0\"", None);
                    }
                }
                Kind::Package if DEPENDENCIES.iter().any(|list| is_in(&place, list)) => {
                    let modules = tspath::combine_paths(&directory, &["node_modules"]);
                    for name in &self.index.entries(&modules).directories {
                        if name.starts_with('.') {
                            continue;
                        }
                        let names = if name.starts_with('@') {
                            let scope = tspath::combine_paths(&modules, &[name]);
                            let packages = self.index.entries(&scope).directories;
                            packages.iter().map(|package| format!("{name}/{package}")).collect()
                        } else {
                            vec![name.clone()]
                        };
                        for name in names {
                            let version = dependency_version(self, &directory, &name)
                                .map_or_else(|| "*".to_string(), |version| format!("^{version}"));
                            add_key(&name, &format!("\"${{0:{version}}}\""), None);
                        }
                    }
                }
                Kind::Project if place.path.is_empty() => {
                    for (name, value, help) in PROJECT_FIELDS {
                        add_key(name, value, Some((*help).to_string()));
                    }
                }
                Kind::Project if is_in(&place, "compilerOptions") => {
                    for option in options() {
                        let value = match option.kind {
                            CommandLineOptionKind::Boolean => "${0:true}",
                            CommandLineOptionKind::List | CommandLineOptionKind::ListOrElement => {
                                "[$0]"
                            }
                            CommandLineOptionKind::Object => "{$0}",
                            CommandLineOptionKind::Number => "$0",
                            _ => "\"$0\"",
                        };
                        add_key(option.name, value, Some(explain_option(option)));
                    }
                }
                _ => return None,
            }
            return Some(items.response());
        }
        // An element of an array has the key of the array.
        let ((Some(key), list) | (None, [list @ .., key])) = (&place.key, place.path.as_slice())
        else {
            return None;
        };
        let mut add_value = |value: &str| {
            let is_word = matches!(value, "true" | "false");
            let text = if is_word { value.to_string() } else { format!("\"{value}\"") };
            items.push(value, text.clone(), CompletionItemKind::VALUE).filter(text);
        };
        match (kind, list) {
            (Kind::Project, [parent]) if parent == "compilerOptions" => {
                let option = options().find(|option| option.name == key)?;
                option_values(option).into_iter().for_each(&mut add_value);
            }
            (Kind::Package, []) => match key.as_str() {
                "type" => ["module", "commonjs"].into_iter().for_each(&mut add_value),
                "private" | "sideEffects" => {
                    ["true", "false"].into_iter().for_each(&mut add_value);
                }
                "license" => {
                    [
                        "MIT",
                        "Apache-2.0",
                        "ISC",
                        "BSD-3-Clause",
                        "MPL-2.0",
                        "GPL-3.0",
                        "UNLICENSED",
                    ]
                    .into_iter()
                    .for_each(&mut add_value);
                }
                _ => return None,
            },
            (Kind::Package, [list]) if DEPENDENCIES.contains(&list.as_str()) => {
                let version = dependency_version(self, &directory, key);
                if let Some(version) = version {
                    for value in [format!("^{version}"), format!("~{version}"), version] {
                        add_value(&value);
                    }
                }
                ["workspace:*", "latest"].into_iter().for_each(&mut add_value);
            }
            _ => return None,
        }
        Some(items.response())
    }

    pub(crate) fn config_hover(
        &self,
        document: &Document,
        position: lsproto::Position,
    ) -> Option<(Span, String)> {
        let kind = Kind::of(&document.path)?;
        let place = place_at(&document.text, document.offset(position) as usize)?;
        let name = place.span.text(&document.text);
        if place.span.is_empty() {
            return None;
        }
        let describe = |fields: &[(&str, &str, &str)]| {
            fields.iter().find(|(own, ..)| *own == name).map(|(.., help)| (*help).to_string())
        };
        let directory = tspath::get_directory_path(&document.path);
        let help = match kind {
            Kind::Package if place.is_key && place.path.is_empty() => describe(FIELDS),
            Kind::Project if place.is_key && place.path.is_empty() => describe(PROJECT_FIELDS),
            Kind::Project if place.is_key && is_in(&place, "compilerOptions") => {
                options().find(|option| option.name == name).map(explain_option)
            }
            Kind::Package if DEPENDENCIES.iter().any(|list| is_in(&place, list)) => {
                let package = if place.is_key { name } else { place.key.as_deref()? };
                let version = dependency_version(self, &directory, package);
                Some(
                    match version {
                        Some(version) => format!("Installed: `{version}`"),
                        None => "Not installed.".to_string(),
                    } + &format!("\n\n[npm](https://www.npmjs.com/package/{package})"),
                )
            }
            _ => None,
        }?;
        Some((place.span, help))
    }

    /// The file a dependency, `extends` or a path leads to.
    pub(crate) fn config_definition(
        &self,
        document: &Document,
        position: lsproto::Position,
    ) -> Option<lsproto::DefinitionResponse> {
        let kind = Kind::of(&document.path)?;
        let place = place_at(&document.text, document.offset(position) as usize)?;
        let name = place.span.text(&document.text);
        if name.is_empty() {
            return None;
        }
        let directory = tspath::get_directory_path(&document.path);
        let is_dependency =
            kind == Kind::Package && DEPENDENCIES.iter().any(|list| is_in(&place, list));
        let file = if is_dependency {
            let package = if place.is_key { name } else { place.key.as_deref().unwrap_or(name) };
            package_file(self, &directory, package)?
        } else if place.is_key {
            return None;
        } else {
            self.named_file(&directory, name)?
        };
        Some(lsproto::DefinitionResponse {
            locations: Some(vec![lsproto::Location {
                uri: file_name_to_document_uri(&file),
                range: lsproto::Range::default(),
            }]),
            ..Default::default()
        })
    }

    fn named_file(&self, directory: &str, name: &str) -> Option<String> {
        let exists = |path: String| {
            let (parent, file) = path.rsplit_once('/')?;
            self.index.entries(parent).files.iter().any(|own| own == file).then_some(path)
        };
        let find = |path: &str| {
            ["", ".json", "/tsconfig.json"]
                .iter()
                .find_map(|suffix| exists(format!("{path}{suffix}")))
        };
        if name.contains(['*', ' ', ':']) {
            return None;
        }
        if let Some(file) = find(&tspath::resolve_path(directory, &[name])) {
            return Some(file);
        }
        // `"extends": "@tsconfig/node22/tsconfig.json"`
        if name.starts_with(['.', '/']) {
            return None;
        }
        let mut directory = directory.to_string();
        loop {
            let path = tspath::combine_paths(&directory, &["node_modules", name]);
            if let Some(file) = find(&path) {
                return Some(file);
            }
            let parent = tspath::get_directory_path(&directory);
            if parent == directory {
                return None;
            }
            directory = parent;
        }
    }
}
