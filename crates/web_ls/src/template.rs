//! Which problems of Angular templates are shown.

use tsrs_ls::LanguageService;
use tsrs_lsproto::{self as lsproto, DocumentUri};
use web_mapper::{Span, is_of_context, is_pipe, uses_of_context};

use crate::document::Document;
use crate::rename::{in_inline_template, offsets};

/// `noPropertyAccessFromIndexSignature`, which templates have no other way to satisfy.
const INDEX_SIGNATURE: i32 = 4111;

/// A value that does not have the type of the input it is for.
const NOT_ASSIGNABLE: [i32; 7] = [2322, 2345, 2353, 2559, 2739, 2740, 2741];

/// A call with too few arguments, or that no overload takes.
const NOT_CALLED: [i32; 3] = [2554, 2555, 2769];

/// An assignment to a variable of the template. It is a mistake with any type, like those in the syntax (1000 to 1999).
const READ_ONLY: i32 = 2588;

/// What `[input]=""` is for the generated code, but not for Angular.
const IDENTIFIER_EXPECTED: i32 = 1003;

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
    if diagnostics.is_empty() || !is_file && extension != Some("ts") {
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
    let mut uses = None;
    diagnostics.retain(|diagnostic| {
        let code = code(diagnostic);
        let is_input = NOT_ASSIGNABLE.contains(&code);
        let is_call = NOT_CALLED.contains(&code);
        // The variables of structural directives have no types without `strictTemplates`, and a pipe returns `any`,
        // whatever its arguments. That a call has no parameter for what it returns is a problem of the call.
        let mut is_optional = || {
            let (start, end) = offsets(&document, diagnostic.range);
            let uses = uses.get_or_insert_with(|| uses_of_context(file, &document.text));
            is_input
                && (in_binding(&document, diagnostic.range)
                    || is_empty_binding(&document, diagnostic.range))
                || (is_input || is_call)
                    && !has_too_many_arguments(diagnostic)
                    && is_pipe(&document.text[start..end])
                || !(1000..2000).contains(&code)
                    && code != READ_ONLY
                    && is_of_context(
                        uses,
                        &document.text,
                        Span::new(start, end),
                        is_input || is_call,
                    )
        };
        let is_hidden = code == INDEX_SIGNATURE
            || code == IDENTIFIER_EXPECTED && is_empty_binding(&document, diagnostic.range)
            || !*is_strict.get_or_insert_with(|| has_strict_templates(ls)) && is_optional();
        // Last, as it reads the file up to the problem.
        !is_hidden || !is_file && !in_inline_template(&document, diagnostic.range)
    });
}

/// Whether the problem is "Expected 1-2 arguments, but got 3." The code is the same for too few.
fn has_too_many_arguments(diagnostic: &lsproto::Diagnostic) -> bool {
    let message = diagnostic.message.string.as_deref().unwrap_or_default();
    let numbers = message.split(|c: char| !c.is_ascii_digit());
    let mut numbers = numbers.filter_map(|number| number.parse::<u32>().ok()).rev();
    code(diagnostic) == 2554 && numbers.next() > numbers.next()
}

/// Whether the range is where the value of `[name]=""` would be.
fn is_empty_binding(document: &Document, range: lsproto::Range) -> bool {
    let (before, after) = document.text.split_at(offsets(document, range).0);
    let after = after.trim_start();
    ['"', '\''].iter().any(|&quote| {
        let name =
            before.trim_end().strip_suffix(quote).and_then(|b| b.trim_end().strip_suffix('='));
        after.starts_with(quote)
            && name
                .map(str::trim_end)
                .is_some_and(|name| name.ends_with(']') && !name.ends_with(")]"))
    })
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
