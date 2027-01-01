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
    ("bundledDependencies", "[$0]", "The same as `bundleDependencies`."),
    ("patchedDependencies", "{\n\t$0\n}", "Patches that Bun applies to dependencies."),
    ("volta", "{\n\t$0\n}", "The versions of the tools that Volta uses."),
    ("eslintConfig", "{\n\t$0\n}", "Settings of ESLint before version 9."),
    ("prettier", "{\n\t$0\n}", "Settings of Prettier."),
    ("stylelint", "{\n\t$0\n}", "Settings of Stylelint."),
    ("browserslist", "[\"$0\"]", "The browsers the project supports."),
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

const SCRIPTS: [&str; 37] = [
    "dev",
    "build",
    "start",
    "test",
    "lint",
    "format",
    "typecheck",
    "preview",
    "serve",
    "stop",
    "restart",
    "clean",
    "watch",
    "prepare",
    "prepublish",
    "prepublishOnly",
    "prepack",
    "postpack",
    "publish",
    "postpublish",
    "preinstall",
    "install",
    "postinstall",
    "preuninstall",
    "uninstall",
    "postuninstall",
    "preversion",
    "version",
    "postversion",
    "pretest",
    "posttest",
    "prestart",
    "poststart",
    "prestop",
    "poststop",
    "prerestart",
    "postrestart",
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
    (
        "$schema",
        "\"${0:https://json.schemastore.org/tsconfig}\"",
        "The schema that describes the file.",
    ),
    ("compileOnSave", "${0:true}", "Whether editors compile a file when it is saved."),
];

/// The fields of an object: its key, and as above.
type Group = (Kind, &'static str, &'static [(&'static str, &'static str, &'static str)]);

const GROUPS: &[Group] = &[
    (
        Kind::Package,
        "engines",
        &[
            ("node", "\"${0:>=22}\"", "The versions of Node.js."),
            ("npm", "\"$0\"", "The versions of npm."),
            ("pnpm", "\"$0\"", "The versions of pnpm."),
            ("yarn", "\"$0\"", "The versions of Yarn."),
            ("bun", "\"$0\"", "The versions of Bun."),
            ("vscode", "\"$0\"", "The versions of Visual Studio Code, for extensions."),
            ("runtime", "{\n\t$0\n}", "The JavaScript runtimes, by name and version."),
        ],
    ),
    (
        Kind::Package,
        "devEngines",
        &[
            ("runtime", "{\n\t$0\n}", "The runtime to develop with."),
            ("packageManager", "{\n\t$0\n}", "The package manager to develop with."),
            ("cpu", "{\n\t$0\n}", "The processor to develop on."),
            ("os", "{\n\t$0\n}", "The operating system to develop on."),
            ("libc", "{\n\t$0\n}", "The C library to develop with."),
        ],
    ),
    (
        Kind::Package,
        "repository",
        &[
            ("type", "\"${0:git}\"", "The version control system."),
            ("url", "\"$0\"", "The address of the repository."),
            ("directory", "\"$0\"", "Where the package is in the repository."),
        ],
    ),
    (
        Kind::Package,
        "bugs",
        &[
            ("url", "\"$0\"", "The issue tracker."),
            ("email", "\"$0\"", "The address to report problems to."),
        ],
    ),
    (
        Kind::Package,
        "author",
        &[
            ("name", "\"$0\"", "The name."),
            ("email", "\"$0\"", "The email address."),
            ("url", "\"$0\"", "The website."),
        ],
    ),
    (
        Kind::Package,
        "funding",
        &[
            ("type", "\"$0\"", "The kind of funding, such as `github`."),
            ("url", "\"$0\"", "Where to support the package."),
        ],
    ),
    (
        Kind::Package,
        "directories",
        &[
            ("bin", "\"$0\"", "The directory with the commands."),
            ("man", "\"$0\"", "The directory with the manual pages."),
            ("lib", "\"$0\"", "The directory with the library."),
            ("doc", "\"$0\"", "The directory with the documentation."),
            ("example", "\"$0\"", "The directory with examples."),
            ("test", "\"$0\"", "The directory with the tests."),
        ],
    ),
    (
        Kind::Package,
        "publishConfig",
        &[
            (
                "access",
                "\"${0:public}\"",
                "Who can install a scoped package: `public` or `restricted`.",
            ),
            ("tag", "\"${0:latest}\"", "The tag the version is published with."),
            ("registry", "\"$0\"", "The registry to publish to."),
            ("provenance", "${0:true}", "Whether to publish where and how the package was built."),
            ("directory", "\"$0\"", "The directory that pnpm publishes."),
            (
                "linkDirectory",
                "${0:true}",
                "Whether pnpm links that directory in a workspace, too.",
            ),
            ("executableFiles", "[\"$0\"]", "Files that pnpm marks as executable."),
        ],
    ),
    (
        Kind::Project,
        "references",
        &[
            ("path", "\"$0\"", "The configuration file of the project, or its directory."),
            ("circular", "${0:true}", "Whether the projects can depend on each other."),
        ],
    ),
    (
        Kind::Project,
        "watchOptions",
        &[
            ("watchFile", "\"$0\"", "How single files are watched."),
            (
                "watchDirectory",
                "\"$0\"",
                "How directories are watched where the system cannot watch them with all that is in them.",
            ),
            (
                "fallbackPolling",
                "\"$0\"",
                "How files are polled if the system runs out of watchers.",
            ),
            (
                "synchronousWatchDirectory",
                "${0:true}",
                "Whether to handle changes of directories at once.",
            ),
            ("excludeDirectories", "[\"$0\"]", "Directories not to watch."),
            ("excludeFiles", "[\"$0\"]", "Files not to watch."),
        ],
    ),
    (
        Kind::Project,
        "typeAcquisition",
        &[
            ("enable", "${0:true}", "Whether to download types for JavaScript."),
            ("include", "[\"$0\"]", "Packages to download the types of."),
            ("exclude", "[\"$0\"]", "Packages not to download the types of."),
            (
                "disableFilenameBasedTypeAcquisition",
                "${0:true}",
                "Whether not to guess packages from the names of files.",
            ),
        ],
    ),
];

/// In `exports` and `imports` at any depth.
const CONDITIONS: &[(&str, &str, &str)] = &[
    (".", "\"$0\"", "What importing the package by its name loads."),
    ("types", "\"$0\"", "The types, for TypeScript. It goes first."),
    ("import", "\"$0\"", "The file for `import`."),
    ("require", "\"$0\"", "The file for `require`."),
    (
        "module-sync",
        "\"$0\"",
        "An ES module without top-level `await`, for `import` and `require`.",
    ),
    ("node", "\"$0\"", "The file for Node.js."),
    ("browser", "\"$0\"", "The file for browsers, for bundlers."),
    ("development", "\"$0\"", "The file while developing, for bundlers."),
    ("production", "\"$0\"", "The file for production, for bundlers."),
    ("default", "\"$0\"", "The file if no other condition matches. It goes last."),
];

/// In `devEngines` at the second level.
const ENGINE: &[(&str, &str, &str)] = &[
    ("name", "\"${0:node}\"", "The name of the runtime or package manager."),
    ("version", "\"$0\"", "The versions that are allowed."),
    (
        "onFail",
        "\"${0:error}\"",
        "What to do with another version: `ignore`, `warn`, `error` or `download`.",
    ),
];

/// The values of fields in `GROUPS`.
const GROUP_VALUES: &[(Kind, &str, &str, &[&str])] = &[
    (Kind::Package, "publishConfig", "access", &["public", "restricted"]),
    (Kind::Package, "publishConfig", "provenance", &["true", "false"]),
    (Kind::Package, "repository", "type", &["git"]),
    (
        Kind::Project,
        "watchOptions",
        "watchFile",
        &[
            "fixedPollingInterval",
            "priorityPollingInterval",
            "dynamicPriorityPolling",
            "fixedChunkSizePolling",
            "useFsEvents",
            "useFsEventsOnParentDirectory",
        ],
    ),
    (
        Kind::Project,
        "watchOptions",
        "watchDirectory",
        &["useFsEvents", "fixedPollingInterval", "dynamicPriorityPolling", "fixedChunkSizePolling"],
    ),
    (
        Kind::Project,
        "watchOptions",
        "fallbackPolling",
        &["fixedInterval", "priorityInterval", "dynamicPriority", "fixedChunkSize"],
    ),
    (Kind::Project, "watchOptions", "synchronousWatchDirectory", &["true", "false"]),
    (Kind::Project, "typeAcquisition", "enable", &["true", "false"]),
    (Kind::Project, "typeAcquisition", "disableFilenameBasedTypeAcquisition", &["true", "false"]),
];

/// The fields that an object at the path can have, if they are fixed.
fn fields_at(
    kind: Kind,
    path: &[String],
) -> Option<&'static [(&'static str, &'static str, &'static str)]> {
    let names: Vec<&str> =
        path.iter().map(String::as_str).filter(|name| !name.is_empty()).collect();
    match (kind, names.as_slice()) {
        (Kind::Package, []) => Some(FIELDS),
        (Kind::Project, []) => Some(PROJECT_FIELDS),
        (Kind::Package, ["exports" | "imports", ..]) => Some(CONDITIONS),
        (Kind::Package, ["devEngines", _] | ["engines", "runtime"]) => Some(ENGINE),
        (_, [name]) => GROUPS
            .iter()
            .find(|(own, key, _)| *own == kind && key == name)
            .map(|(.., fields)| *fields),
        _ => None,
    }
}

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
    if option.name == "strict" {
        text += "\n\nDefault: `false` before TypeScript 6, then `true`";
    } else if let Some(default) = default.filter(|default| !default.is_empty()) {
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
                _ => {
                    for (name, value, help) in fields_at(kind, &place.path)? {
                        add_key(name, value, Some((*help).to_string()));
                    }
                }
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
                        "BSD-2-Clause",
                        "BSD-3-Clause",
                        "BSL-1.0",
                        "MPL-2.0",
                        "MS-PL",
                        "CC0-1.0",
                        "CDDL-1.0",
                        "CDDL-1.1",
                        "EPL-1.0",
                        "EPL-2.0",
                        "AGPL-3.0-only",
                        "AGPL-3.0-or-later",
                        "GPL-2.0-only",
                        "GPL-2.0-or-later",
                        "GPL-3.0-only",
                        "GPL-3.0-or-later",
                        "LGPL-2.0-only",
                        "LGPL-2.1-only",
                        "LGPL-2.1-or-later",
                        "LGPL-3.0-only",
                        "LGPL-3.0-or-later",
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
            (_, [group]) => {
                let (.., values) = GROUP_VALUES
                    .iter()
                    .find(|(own, name, field, _)| *own == kind && name == group && field == key)?;
                values.iter().copied().for_each(&mut add_value);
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
        let (text, offset) = (&*document.text, document.offset(position) as usize);
        let mut place = place_at(text, offset)?;
        if !place.is_key && !place.is_quoted {
            // `true`
            let word = |c: char| c.is_alphanumeric();
            let end = text[offset..].find(|c| !word(c)).unwrap_or(text.len() - offset);
            place.span = Span::new(text[..offset].trim_end_matches(word).len(), offset + end);
        }
        let name = place.span.text(text);
        if place.span.is_empty() {
            return None;
        }
        // A value is explained as its key; an element of an array has the key of the array.
        let (field, path) = match (&place.key, place.path.as_slice()) {
            _ if place.is_key => (name, place.path.as_slice()),
            (Some(key), path) | (None, [path @ .., key]) => (key.as_str(), path),
            _ => return None,
        };
        let directory = tspath::get_directory_path(&document.path);
        let help = match kind {
            Kind::Project if matches!(path, [only] if only == "compilerOptions") => {
                options().find(|option| option.name == field).map(explain_option)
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
            _ => fields_at(kind, path)?
                .iter()
                .find(|(own, ..)| *own == field)
                .map(|(.., help)| (*help).to_string()),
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
        let exists = |path: String| self.has_file(&path).then_some(path);
        let find = |path: &str| {
            exists(path.to_string())
                .or_else(|| exists(format!("{path}.json")))
                .or_else(|| exists(tspath::combine_paths(path, &["tsconfig.json"])))
        };
        if name.contains(['*', ' ', ':']) || name.starts_with("//") {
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
