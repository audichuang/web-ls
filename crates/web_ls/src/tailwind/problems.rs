//! What is wrong with the classes of a document and with the rules for Tailwind in its styles.

use rustc_hash::FxHashMap;
use tsrs_lsproto::DiagnosticSeverity;
use web_syntax::Span;

use super::canonical::canonical;
use super::design::Design;
use super::{SOURCE, class, lists, rules};
use crate::Workspace;
use crate::check::Problem;
use crate::document::Document;

/// How many classes with the same properties are looked at in one list.
const MAX_CONFLICTS: usize = 50;

/// `'a', 'b' and 'c'`
fn join(names: &[&str]) -> String {
    let quoted: Vec<String> = names.iter().map(|name| format!("'{name}'")).collect();
    match quoted.split_last() {
        Some((last, [])) => last.clone(),
        Some((last, others)) => format!("{} and {last}", others.join(", ")),
        None => String::new(),
    }
}

/// The edits that take classes out of a list, each with the space before it, or after it if no class is left there.
fn without(text: &str, list: Span, removed: &[Span]) -> Vec<(Span, String)> {
    let mut edits = Vec::new();
    let (mut from, mut is_start) = (list.start as usize, true);
    for span in removed {
        let (start, end) = (span.start as usize, span.end as usize);
        let before = text[from..start].trim_end();
        is_start &= before.is_empty();
        let (start, end) = if is_start {
            let after = &text[end..list.end as usize];
            (start, end + after.len() - after.trim_start().len())
        } else {
            (from + before.len(), end)
        };
        edits.push((Span::new(start, end), String::new()));
        from = end;
    }
    edits
}

/// Classes of one list that set the same properties, of which only one counts.
fn conflicts(text: &str, list: Span, design: &Design, found: &mut Vec<Problem>) {
    let mut classes = Vec::new();
    for (span, name) in lists::words(text, list) {
        let Some(parts) = class::parse(name, design) else {
            continue;
        };
        if let Some(generated) = class::generate(parts.base, design)
            && !generated.sets.is_empty()
            && !design.blocked.contains(name)
            && class::has_variants(&parts, design)
        {
            classes.push((span, name, parts.lead, generated.sets));
        }
    }
    let mut groups: FxHashMap<(&str, &str), Vec<(Span, &str)>> = FxHashMap::default();
    for (span, name, lead, sets) in &classes {
        let group = groups.entry((lead, sets)).or_default();
        // Each is said of each.
        if group.len() < MAX_CONFLICTS {
            group.push((*span, name));
        }
    }
    for (span, name, lead, sets) in &classes {
        let group = &groups[&(*lead, &**sets)];
        let others = group.iter().filter(|other| other.0 != *span);
        let (places, names): (Vec<Span>, Vec<&str>) = others.copied().unzip();
        if names.is_empty() || !group.iter().any(|other| other.0 == *span) {
            continue;
        }
        let names_text = join(&names);
        found.push(Problem {
            code: Some("cssConflict"),
            related: names
                .iter()
                .map(|name| (*name).to_string())
                .zip(places.iter().copied())
                .collect(),
            fixes: vec![(format!("Delete {names_text}"), without(text, list, &places))],
            ..Problem::new(
                *span,
                DiagnosticSeverity::WARNING,
                format!("'{name}' applies the same CSS properties as {names_text}."),
                SOURCE,
            )
        });
    }
}

/// Classes that have a better name.
fn canonical_names(text: &str, list: Span, design: &Design, found: &mut Vec<Problem>) {
    for (span, name) in lists::words(text, list) {
        if let Some(better) = canonical(name, design) {
            found.push(Problem {
                code: Some("suggestCanonicalClasses"),
                fixes: vec![(format!("Replace with '{better}'"), vec![(span, better.to_string())])],
                ..Problem::new(
                    span,
                    DiagnosticSeverity::WARNING,
                    format!("The class `{name}` can be written as `{better}`"),
                    SOURCE,
                )
            });
        }
    }
}

/// Classes that the project has turned off.
fn blocked(text: &str, list: Span, design: &Design, found: &mut Vec<Problem>) {
    for (span, name) in lists::words(text, list) {
        if !design.blocked.contains(name) {
            continue;
        }
        let message =
            format!("The class \"{name}\" will not be generated as it has been blocklisted");
        found.push(Problem {
            code: Some("usedBlocklistedClass"),
            ..Problem::new(span, DiagnosticSeverity::WARNING, message, SOURCE)
        });
    }
}

impl Workspace {
    pub(crate) fn utility_problems(&self, document: &Document) -> Vec<Problem> {
        let Some(design) = self.certain_design(&document.path) else {
            return Vec::new();
        };
        let mut found = Vec::new();
        for list in lists::all(document) {
            if lists::is_unquoted(&document.text, list) {
                continue;
            }
            conflicts(&document.text, list, &design, &mut found);
            if design.is_current {
                canonical_names(&document.text, list, &design, &mut found);
            }
            blocked(&document.text, list, &design, &mut found);
        }
        for (offset, style) in lists::styles(document) {
            rules::check(&style, offset, &design, &mut found);
        }
        found
    }
}
