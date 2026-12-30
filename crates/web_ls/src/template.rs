//! Which problems of Angular templates are shown.

use tsrs_ls::LanguageService;
use tsrs_lsproto::{self as lsproto, DocumentUri};
use web_mapper::is_pipe;

use crate::document::Document;
use crate::rename::{in_inline_template, offsets};

/// `noPropertyAccessFromIndexSignature`, which templates have no other way to satisfy.
const INDEX_SIGNATURE: i32 = 4111;

/// A value that does not have the type of the input it is for.
const NOT_ASSIGNABLE: [i32; 7] = [2322, 2345, 2353, 2559, 2739, 2740, 2741];

/// A call with too few arguments, or that no overload takes.
const NOT_CALLED: [i32; 3] = [2554, 2555, 2769];

fn code(diagnostic: &lsproto::Diagnostic) -> i32 {
    diagnostic.code.as_ref().and_then(|code| code.integer).unwrap_or_default()
}

pub fn filter(
    ls: &LanguageService,
    uri: &DocumentUri,
    document: impl FnOnce(&str) -> Option<Document>,
    diagnostics: &mut Vec<lsproto::Diagnostic>,
) {
    let extension = uri.0.rsplit_once('.').map(|(_, extension)| extension);
    let is_file = extension == Some("html");
    if !is_file && extension != Some("ts")
        || !diagnostics.iter().map(code).any(|code| {
            code == INDEX_SIGNATURE || NOT_ASSIGNABLE.contains(&code) || NOT_CALLED.contains(&code)
        })
    {
        return;
    }
    let (_, file) = ls.get_program_and_file(uri);
    let text = file.original_text();
    if !is_file && !text.contains("@Component") {
        return;
    }
    let Some(document) = document(text) else {
        return;
    };
    let mut is_strict = None;
    diagnostics.retain(|diagnostic| {
        let code = code(diagnostic);
        let is_input = NOT_ASSIGNABLE.contains(&code);
        let is_call = NOT_CALLED.contains(&code);
        if code != INDEX_SIGNATURE && !is_input && !is_call
            || !is_file && !in_inline_template(&document, diagnostic.range)
        {
            return true;
        }
        // Without `strictTemplates` a pipe returns `any`, whatever its arguments. That a call has no parameter for what
        // it returns is a problem of the call.
        let (start, end) = offsets(&document, diagnostic.range);
        let is_optional = is_input && in_binding(&document, diagnostic.range)
            || (is_input || is_call)
                && !has_too_many_arguments(diagnostic)
                && is_pipe(&document.text[start..end]);
        code != INDEX_SIGNATURE
            && (!is_optional || *is_strict.get_or_insert_with(|| has_strict_templates(ls)))
    });
}

/// Whether the problem is "Expected 1-2 arguments, but got 3." The code is the same for too few.
fn has_too_many_arguments(diagnostic: &lsproto::Diagnostic) -> bool {
    let message = diagnostic.message.string.as_deref().unwrap_or_default();
    let numbers = message.split(|c: char| !c.is_ascii_digit());
    let mut numbers = numbers.filter_map(|number| number.parse::<u32>().ok()).rev();
    code(diagnostic) == 2554 && numbers.next() > numbers.next()
}

/// Whether the range is in the value of `[name]="..."` or `name="..."`.
fn in_binding(document: &Document, range: lsproto::Range) -> bool {
    let before = &document.text[..offsets(document, range).0];
    [("=\"", '"'), ("='", '\'')].iter().any(|&(opening, quote)| {
        before.rfind(opening).is_some_and(|at| {
            let name = before[..at].rsplit(char::is_whitespace).next().unwrap_or_default();
            !name.starts_with('(') && !before[at + opening.len()..].contains(quote)
        })
    })
}

/// Angular checks the types of inputs with `strictTemplates` only. The option is Angular's own, and the nearest
/// configuration file that has it decides.
fn has_strict_templates(ls: &LanguageService) -> bool {
    let config = ls.get_program().command_line();
    std::iter::once(config.config_name().to_string())
        .chain(config.extended_source_files())
        .filter_map(|file| ls.read_file(&file))
        .find_map(|text| {
            let rest = text.lines().find_map(|line| {
                let line = line.split("//").next().unwrap_or_default();
                line.split_once("\"strictTemplates\"").map(|(_, rest)| rest.to_string())
            })?;
            Some(rest.trim_start_matches([' ', ':']).starts_with("true"))
        })
        .unwrap_or(false)
}
