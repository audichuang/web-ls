//! The problems that the project's own ESLint configuration asks for, found by oxlint's rules and the type-aware ones.
//!
//! The project's ESLint says which rules are on for a file, which runs code of the project: only if the user asked for it.
//! No rule of ESLint runs there. Rules that are only in JavaScript stay with ESLint.

use std::ffi::OsStr;
use std::io::{self, BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use oxc_allocator::Allocator;
use oxc_linter::rules::RULES;
use oxc_linter::{
    ConfigStore, ConfigStoreBuilder, ExternalPluginStore, LintOptions, LintRunner,
    LintRunnerBuilder, LintServiceOptions, Linter, Oxlintrc, RuntimeFileSystem,
};
use oxc_parser::Source;
use oxc_span::SourceType;
use rustc_hash::FxHashMap;
use serde_json::{Map, Value, json};
use tsrs_core::context::Context;
use tsrs_core::tspath;
use tsrs_ls::LanguageService;
use tsrs_lsproto::{self as lsproto, DocumentUri};
use web_syntax::Span;

use crate::{Workspace, lint, path_of};

const SOURCE: &str = "eslint";
/// Answers each path with the configuration of the file, and ends with its input.
const SCRIPT: &str = include_str!("eslint.cjs");
/// How long the problems of TypeScript wait for the configuration of a file that is new.
const PATIENCE: Duration = Duration::from_millis(20);

const CONFIG_FILES: [&str; 12] = [
    "eslint.config.js",
    "eslint.config.mjs",
    "eslint.config.cjs",
    "eslint.config.ts",
    "eslint.config.mts",
    "eslint.config.cts",
    ".eslintrc.js",
    ".eslintrc.cjs",
    ".eslintrc.yaml",
    ".eslintrc.yml",
    ".eslintrc.json",
    ".eslintrc",
];

/// A file's rules. Most files of a project share them.
struct Rules {
    runner: LintRunner,
    /// The plugin and the name that oxlint has for a rule, and the name in the configuration.
    names: Vec<(&'static str, &'static str, String)>,
    typed: lint::Rules,
}

#[derive(Default)]
struct Project {
    /// The rules of each file that was asked about; none if ESLint ignores it or failed.
    files: FxHashMap<String, Option<Arc<Rules>>>,
    /// The worker that talks to the project's ESLint.
    questions: Option<mpsc::Sender<(String, mpsc::Sender<()>)>>,
}

#[derive(Default)]
pub struct Eslint {
    /// By the directory of the configuration.
    projects: Mutex<FxHashMap<String, Arc<Mutex<Project>>>>,
}

impl Eslint {
    /// Forgets what ESLint said, if a file that it depends on changed.
    pub fn changed(&self, path: &str) {
        let name = tspath::get_base_file_name(path);
        if CONFIG_FILES.contains(&name.as_str()) || name == "package.json" {
            self.projects.lock().unwrap().clear();
        }
    }

    fn rules(&self, workspace: &Workspace, path: &str) -> Option<Arc<Rules>> {
        let directory = config_directory(workspace, path)?;
        let project =
            Arc::clone(self.projects.lock().unwrap().entry(directory.clone()).or_default());
        let (done, answered) = mpsc::channel();
        {
            let mut own = project.lock().unwrap();
            if let Some(rules) = own.files.get(path) {
                return rules.clone();
            }
            let questions = own.questions.get_or_insert_with(|| {
                let (sender, questions) = mpsc::channel::<(String, mpsc::Sender<()>)>();
                let weak = Arc::downgrade(&project);
                std::thread::spawn(move || {
                    let mut asked = None;
                    let mut known = FxHashMap::default();
                    for (path, done) in questions {
                        let answer = ask(&mut asked, &directory, &path)
                            .or_else(|| ask(&mut asked, &directory, &path));
                        let rules = answer.flatten().and_then(|answer| {
                            let make = || rules_of(&answer, &directory).map(Arc::new);
                            known.entry(answer.clone()).or_insert_with(make).clone()
                        });
                        let Some(project) = weak.upgrade() else { break };
                        project.lock().unwrap().files.insert(path, rules);
                        let _ = done.send(());
                    }
                });
                sender
            });
            questions.send((path.to_string(), done)).ok()?;
        }
        // shortcut: a file whose answer comes later shows its problems with the next request, until the extension can ask
        // the client to refresh.
        let _ = answered.recv_timeout(PATIENCE);
        project.lock().unwrap().files.get(path)?.clone()
    }

    pub fn diagnostics(
        &self,
        ctx: &Context,
        ls: &LanguageService,
        workspace: &Workspace,
        uri: &DocumentUri,
        result: &mut Vec<lsproto::Diagnostic>,
    ) -> Option<()> {
        let path = path_of(uri)?;
        let rules = self.rules(workspace, &path)?;
        let (_, file) = ls.get_program_and_file(uri);
        let text = file.original_text();
        let document = workspace.other_document(&path, text.into());
        let files = [Arc::from(OsStr::new(&path))];
        let found = rules.runner.run_source(&files, &OneFile { path: Path::new(&path), text });
        for message in found.unwrap_or_default() {
            let Some(rule) = rules.name_of(&message.error) else { continue };
            let severity = match message.error.severity {
                oxc_diagnostics::Severity::Error => lsproto::DiagnosticSeverity::ERROR,
                _ => lsproto::DiagnosticSeverity::WARNING,
            };
            let span = Span { start: message.span.start, end: message.span.end };
            let message = message.error.message.to_string();
            result.push(diagnostic(document.range(span), severity, rule, message));
        }
        let disabled = rules.runner.directives_coordinator().take(Path::new(&path));
        let mut typed = Vec::new();
        lint::diagnostics_of(ctx, ls, file, &rules.typed, &mut typed);
        result.extend(typed.into_iter().filter_map(|found| {
            let rule = found.code?.string?;
            let span = oxc_span::Span::new(
                document.offset(found.range.start),
                document.offset(found.range.end),
            );
            let is_disabled = disabled.as_ref().is_some_and(|own| own.contains(&rule, span));
            let name = format!("@typescript-eslint/{rule}");
            let message = found.message.string.unwrap_or_default();
            let severity = found.severity.unwrap_or(lsproto::DiagnosticSeverity::WARNING);
            (!is_disabled).then(|| diagnostic(found.range, severity, &name, message))
        }));
        Some(())
    }
}

fn diagnostic(
    range: lsproto::Range,
    severity: lsproto::DiagnosticSeverity,
    rule: &str,
    message: String,
) -> lsproto::Diagnostic {
    lsproto::Diagnostic {
        range,
        severity: Some(severity),
        code: Some(lsproto::IntegerOrString {
            string: Some(rule.to_string()),
            ..Default::default()
        }),
        source: Some(SOURCE.to_string()),
        message: lsproto::StringOrMarkupContent { string: Some(message), ..Default::default() },
        ..Default::default()
    }
}

impl Rules {
    /// What the configuration calls the rule of a problem. Errors of the parser have none: TypeScript reports them.
    fn name_of(&self, error: &oxc_diagnostics::OxcDiagnostic) -> Option<&str> {
        let (scope, rule) = (error.code.scope.as_ref()?, error.code.number.as_ref()?);
        let scope = scope.replace('-', "_");
        let mut named = self.names.iter().filter(|(_, name, _)| *name == rule.as_ref());
        let first = named.clone().next()?;
        let own = named.find(|(plugin, ..)| scope.contains(plugin)).unwrap_or(first);
        Some(&own.2)
    }
}

/// The directory to run ESLint in for a file: the outermost of the repository with a configuration, where its scripts run
/// it too. ESLint itself finds the nearer ones, if its version looks for them.
fn config_directory(workspace: &Workspace, path: &str) -> Option<String> {
    let mut directory = tspath::get_directory_path(path);
    let mut found = None;
    loop {
        let entries = workspace.index.entries(&directory);
        if entries.files.iter().any(|file| CONFIG_FILES.contains(&file.as_str())) {
            found = Some(directory.clone());
        }
        let parent = tspath::get_directory_path(&directory);
        if parent == directory || entries.directories.iter().any(|name| name == ".git") {
            return found;
        }
        directory = parent;
    }
}

struct Asked {
    child: Child,
    answers: BufReader<std::process::ChildStdout>,
}

impl Drop for Asked {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The configuration of a file, as JSON, from the project's ESLint: none inside if the file is ignored, and none at all if
/// there is no answer, as from a process that was idle and ended.
fn ask(asked: &mut Option<Asked>, directory: &str, path: &str) -> Option<Option<String>> {
    if asked.is_none() {
        let mut child = Command::new("node")
            .args(["-e", SCRIPT])
            .current_dir(directory)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let answers = BufReader::new(child.stdout.take()?);
        *asked = Some(Asked { child, answers });
    }
    let own = asked.as_mut()?;
    let mut answer = String::new();
    let is_answered = writeln!(own.child.stdin.as_mut()?, "{path}").is_ok()
        && own.answers.read_line(&mut answer).is_ok_and(|length| length > 0);
    if !is_answered {
        *asked = None;
        return None;
    }
    Some((answer.trim() != "null").then_some(answer))
}

/// What oxlint calls a plugin of ESLint.
fn plugin_of(scope: &str) -> &str {
    match scope {
        "" => "eslint",
        "@typescript-eslint" | "ts" => "typescript",
        "import-x" => "import",
        "react-hooks" | "react-refresh" => "react",
        "jsx-a11y" => "jsx_a11y",
        "n" => "node",
        "@vitest" | "test" => "vitest",
        "@next/next" => "nextjs",
        other => other,
    }
}

fn config_store(config: &Value) -> Option<ConfigStore> {
    let config: Oxlintrc = serde_json::from_value(config.clone()).ok()?;
    let mut plugins = ExternalPluginStore::default();
    let builder = ConfigStoreBuilder::from_oxlintrc(true, config, None, &mut plugins, None).ok()?;
    let config = builder.build(&mut plugins).ok()?;
    Some(ConfigStore::new(config, FxHashMap::default(), plugins))
}

fn rules_of(answer: &str, directory: &str) -> Option<Rules> {
    let mut answered: Value = serde_json::from_str(answer).ok()?;
    let config = |rules: &Map<String, Value>, more: &Value| {
        let off =
            ["correctness", "suspicious", "pedantic", "perf", "style", "restriction", "nursery"];
        let categories: Map<String, Value> =
            off.map(|name| (name.to_string(), json!("off"))).into_iter().collect();
        let plugins = json!([
            "typescript",
            "import",
            "unicorn",
            "promise",
            "jsdoc",
            "vitest",
            "jest",
            "node",
            "react",
            "jsx-a11y",
            "vue",
            "nextjs"
        ]);
        let mut config = json!({ "plugins": plugins, "categories": categories, "rules": rules });
        for (key, value) in more.as_object().into_iter().flatten() {
            config[key] = value.clone();
        }
        config
    };
    let (mut rules, mut names) = (Map::new(), Vec::new());
    for (name, value) in answered["rules"].as_object()? {
        let (scope, rule) = name.rsplit_once('/').unwrap_or(("", name));
        let plugin = plugin_of(scope);
        let find = |plugin: &str| {
            RULES.iter().find(|own| own.name() == rule && own.plugin_name() == plugin)
        };
        let own = find(plugin).or_else(|| (plugin == "typescript").then(|| find("eslint"))?);
        let Some(own) = own.filter(|own| !own.is_tsgolint_rule()) else { continue };
        // A rule that does not know the options would report something else than ESLint.
        let key = format!("{}/{rule}", own.plugin_name().replace('_', "-"));
        let only: Map<String, Value> = [(key.clone(), value.clone())].into_iter().collect();
        if config_store(&config(&only, &Value::Null)).is_some() {
            rules.extend(only);
            names.push((own.plugin_name(), own.name(), name.clone()));
        }
    }
    let more =
        json!({ "globals": answered["globals"].take(), "settings": answered["settings"].take() });
    let store = config_store(&config(&rules, &more))
        .or_else(|| config_store(&config(&rules, &json!({ "globals": more["globals"] }))))
        .or_else(|| config_store(&config(&rules, &Value::Null)))?;
    let linter = Linter::new(LintOptions::default(), store, None);
    // Some rules for imports look into the files that are imported.
    let follows_imports = names.iter().any(|(plugin, ..)| *plugin == "import");
    let options = LintServiceOptions::new(Path::new(directory)).with_cross_module(follows_imports);
    let runner = LintRunnerBuilder::new(options, linter).build().ok()?;
    Some(Rules { runner, names, typed: lint::configured_rules(answer) })
}

/// The text in the editor, which can differ from the file on disk.
struct OneFile<'s> {
    path: &'s Path,
    text: &'s str,
}

impl RuntimeFileSystem for OneFile<'_> {
    fn read_source<'a>(
        &self,
        path: &Path,
        source_type: SourceType,
        allocator: &'a Allocator,
    ) -> io::Result<Source<'a>> {
        if path == self.path {
            Ok(Source::from_str(self.text, source_type, allocator))
        } else {
            Source::read_from_file_with_source_type(path, source_type, allocator)
        }
    }

    fn write_file(&self, _path: &Path, _content: &str) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
}
