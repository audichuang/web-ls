//! What is wrong with the rules for Tailwind in the styles of a document: `@source`, `@tailwind`, `@screen`,
//! `@variant` and `theme()`.

use std::fmt::Write as _;

use tsrs_lsproto::DiagnosticSeverity;
use web_syntax::Span;

use super::SOURCE;
use super::design::Design;
use super::theme_path::{has_path, path_of};
use crate::check::Problem;

/// How much of a rule is read before its end, in characters.
const MAX_PRELUDE: usize = 2000;

/// How far the name of a variable can be from the one that was meant.
const MAX_DISTANCE: f64 = 5.0;

fn problem(span: Span, code: &'static str, message: String, instead: Option<&str>) -> Problem {
    let fixes =
        instead.map(|text| (format!("Replace with '{text}'"), vec![(span, text.to_string())]));
    Problem {
        code: Some(code),
        fixes: fixes.into_iter().collect(),
        ..Problem::new(span, DiagnosticSeverity::ERROR, message, SOURCE)
    }
}

/// Where a part of a style is in the document.
fn place(style: &str, offset: usize, part: &str) -> Span {
    let start = offset + (part.as_ptr().addr() - style.as_ptr().addr());
    Span::new(start, start + part.len())
}

/// The path after `@source` or `source(`, from its start: in quotes, or a word that can have arguments.
fn source_text(text: &str) -> &str {
    let end = if let Some(quote) = text.chars().next().filter(|c| matches!(c, '"' | '\'')) {
        text[1..].find(quote).map_or(text.len(), |n| n + 2)
    } else {
        let end = text.find(|c: char| !c.is_ascii_lowercase()).unwrap_or(text.len());
        let arguments = text[end..].strip_prefix('(').and_then(|rest| rest.find(')'));
        end + arguments.map_or(0, |n| n + 2)
    };
    &text[..end]
}

/// What is wrong with the path of `@source …` or, in other rules, `source(…)`.
fn source_problem(written: &str, is_rule: bool) -> Option<String> {
    let is_quoted = written.starts_with(['"', '\'']);
    let source = written.trim_matches(['"', '\'']).trim();
    let has_drive = matches!(source.as_bytes(), [drive, b':', ..] if drive.is_ascii_uppercase());
    if source.is_empty() {
        return Some("The source directive requires a path to a directory.".to_string());
    }
    if source.contains('\\') || has_drive {
        let source = source.replace("\\\\", "\\");
        return Some(format!(
            "POSIX-style paths are required with `source(…)` but `{source}` is a Windows-style path."
        ));
    }
    match (is_rule, source) {
        (true, "none") => Some(
            "`@source none;` is not valid. Did you mean to use `source(none)` on an `@import`?"
                .to_string(),
        ),
        (false, "none") => None,
        _ if is_quoted || is_rule && source.starts_with("inline(") => None,
        (true, _) => Some(format!("`@source {written};` is invalid.")),
        (false, _) => Some(format!("`source({source})` is invalid. Did you mean `source(none)`?")),
    }
}

/// What is wrong with what follows `@tailwind`.
fn layer_problem(layer: &str) -> Option<String> {
    let instead = match layer {
        "base" | "preflight" => "@import \"tailwindcss/preflight\"",
        "components" | "screens" | "variants" => "@tailwind utilities",
        _ => {
            let rest = layer.strip_prefix("utilities").map(str::trim_start);
            let is_valid = rest.is_some_and(|rest| rest.is_empty() || rest.starts_with("source("));
            return (!is_valid).then(|| format!("'{layer}' is not a valid value."));
        }
    };
    Some(format!("'@tailwind {layer}' is no longer available in v4. Use '{instead}' instead."))
}

fn directives(style: &str, offset: usize, found: &mut Vec<Problem>) {
    let place = |part: &str| place(style, offset, part);
    for (at, _) in style.match_indices('@') {
        if at > 0 && !style.as_bytes()[at - 1].is_ascii_whitespace() {
            continue;
        }
        let rest = &style[at + 1..];
        let end = rest.find(|c: char| !c.is_ascii_alphanumeric() && c != '-');
        let (name, rest) = rest.split_at(end.unwrap_or(rest.len()));
        let rest = rest.trim_start();
        let mut ends = rest.char_indices().enumerate();
        let end = ends.find(|(i, (_, c))| *i == MAX_PRELUDE || matches!(c, ';' | '{' | '}'));
        let prelude = rest[..end.map_or(rest.len(), |(_, (at, _))| at)].trim_end();
        match name {
            "source" => {
                let path = source_text(rest.strip_prefix("not").map_or(rest, str::trim_start));
                if let Some(message) = source_problem(path, true) {
                    found.push(problem(place(path), "invalidSourceDirective", message, None));
                }
            }
            "import" | "reference" | "tailwind" => {
                // The file that is imported can have the word in its name.
                let quote = prelude.chars().next().filter(|c| matches!(c, '"' | '\''));
                let options = match quote {
                    Some(quote) => prelude[1..].split_once(quote).map(|(_, rest)| rest),
                    None if name == "tailwind" => {
                        prelude.split_once(char::is_whitespace).map(|(_, rest)| rest)
                    }
                    None => None,
                };
                // Only a layer can be before it. Elsewhere it is of a condition.
                let options = options.unwrap_or_default().trim_start();
                let options = match options.strip_prefix("layer(") {
                    Some(rest) => rest.split_once(')').map_or("", |(_, rest)| rest.trim_start()),
                    None => options,
                };
                let path = options.strip_prefix("source(").map(source_text);
                if let Some(path) = path
                    && let Some(message) = source_problem(path, false)
                {
                    found.push(problem(place(path), "invalidSourceDirective", message, None));
                }
                if name == "tailwind"
                    && let Some(message) = layer_problem(prelude)
                {
                    let instead = Some("utilities").filter(|name| message.contains(name));
                    found.push(problem(
                        place(prelude),
                        "invalidTailwindDirective",
                        message,
                        instead,
                    ));
                }
            }
            "screen" => {
                let screen = prelude.split_ascii_whitespace().next().unwrap_or_default();
                // Version 4 does not have the rule, whatever the screen.
                if !screen.is_empty() {
                    let message =
                        format!("The screen '{screen}' does not exist in your theme config.");
                    found.push(problem(place(screen), "invalidScreen", message, None));
                }
            }
            // With a selector and without a block it defines one.
            "variant" if prelude.ends_with(')') && prelude.contains(" (") => {
                let name = place(&style[at..=at + name.len()]);
                let message = "`@variant` is deprecated for defining custom variants. Use `@custom-variant` instead.";
                found.push(Problem {
                    severity: DiagnosticSeverity::WARNING,
                    ..problem(
                        name,
                        "deprecatedAtRule",
                        message.to_string(),
                        Some("@custom-variant"),
                    )
                });
            }
            _ => {}
        }
    }
}

/// How different two names are, as sift3 counts it.
fn distance(a: &str, b: &str) -> f64 {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let (mut i, mut in_a, mut in_b, mut same) = (0, 0, 0, 0.0);
    while i + in_a < a.len() && i + in_b < b.len() {
        if a[i + in_a] == b[i + in_b] {
            same += 1.0;
        } else {
            let is_same =
                |n: usize, m: usize| a.get(i + n).is_some_and(|byte| b.get(i + m) == Some(byte));
            let mut offsets = (0..5).flat_map(|n| [(n, 0), (0, n)]);
            (in_a, in_b) = offsets.find(|(n, m)| is_same(*n, *m)).unwrap_or_default();
        }
        i += 1;
    }
    f64::midpoint(a.len() as f64, b.len() as f64) - same
}

/// The variable of the theme that was meant: one that starts as the written one, or any.
fn closest<'d>(name: &str, design: &'d Design) -> Option<&'d str> {
    let starting =
        |start: &str| design.theme.variables().filter(|known| known.starts_with(start)).collect();
    let mut starts =
        name.rmatch_indices('-').map(|(i, _)| &name[..i]).filter(|start| start.len() > 2);
    let known: Vec<&str> = starts
        .find_map(|start| Some(starting(start)).filter(|known: &Vec<&str>| !known.is_empty()))
        .unwrap_or_else(|| starting(""));
    known
        .into_iter()
        .map(|known| (distance(name, known), known))
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .filter(|(distance, _)| *distance <= MAX_DISTANCE)
        .map(|(_, known)| known)
}

fn theme_paths(style: &str, offset: usize, design: &Design, found: &mut Vec<Problem>) {
    let is_part = |c: char| c.is_alphanumeric() || matches!(c, '_' | '-' | '$' | '%' | '#' | '.');
    for (at, _) in style.match_indices('(') {
        let before = &style[..at];
        let Some(before) =
            ["--theme", "theme", "config"].iter().find_map(|name| before.strip_suffix(name))
        else {
            continue;
        };
        let line = &before[before.rfind(['\n', ';', '(', ')']).map_or(0, |n| n + 1)..];
        if before.ends_with(is_part) || line.contains("@import") {
            continue;
        }
        let Some(path) = path_of(&style[at + 1..]) else {
            continue;
        };
        let is_variable = path.starts_with("--");
        if if is_variable { design.theme.value(path).is_some() } else { has_path(path, design) } {
            continue;
        }
        let kind = if is_variable { "theme" } else { "theme config" };
        let mut message = format!("'{path}' does not exist in your {kind}.");
        let span = place(style, offset, path);
        let meant = is_variable.then(|| closest(path, design)).flatten();
        if let Some(name) = meant {
            let _ = write!(message, " Did you mean '{name}'?");
        }
        found.push(problem(span, "invalidConfigPath", message, meant));
    }
}

pub fn check(style: &str, offset: usize, design: &Design, found: &mut Vec<Problem>) {
    directives(style, offset, found);
    if !design.has_scripts {
        theme_paths(style, offset, design, found);
    }
}
