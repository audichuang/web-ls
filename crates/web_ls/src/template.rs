//! Which problems of Angular templates are shown.

use std::sync::Arc;

use tsrs_ast::SourceFile;
use tsrs_core::P;
use tsrs_ls::LanguageService;
use tsrs_lsproto::{self as lsproto, DocumentUri};
use web_mapper::{Options, Span};
use web_syntax::markup::{self, Language, Place};

use crate::document::Document;
use crate::rename::offsets;

/// Of the problems that the type checker does not find.
pub const SOURCE: &str = "angular";

/// `noPropertyAccessFromIndexSignature`, which templates have no other way to satisfy.
const INDEX_SIGNATURE: i32 = 4111;

/// A parameter without a type, which the arrow functions of templates cannot have.
const PARAMETER: i32 = 7006;

/// A property that is `private`, which templates can use since Angular 22.2 if it is one of their component.
const PRIVATE: i32 = 2341;

/// A problem that Angular reports itself, by its `NG` code.
pub fn diagnostic(
    document: &Document,
    span: Span,
    code: i32,
    message: String,
) -> lsproto::Diagnostic {
    lsproto::Diagnostic {
        range: document.range(web_syntax::Span { start: span.start, end: span.end }),
        severity: Some(lsproto::DiagnosticSeverity::ERROR),
        code: Some(lsproto::IntegerOrString { integer: Some(code), ..Default::default() }),
        source: Some(SOURCE.to_string()),
        message: lsproto::StringOrMarkupContent { string: Some(message), ..Default::default() },
        ..Default::default()
    }
}

/// The mistakes in the blocks and variables of the templates in a file, which is one or a module.
pub fn block_problems(
    file: P<SourceFile>,
    document: &Document,
) -> impl Iterator<Item = lsproto::Diagnostic> {
    let problems = web_mapper::problems(file, &document.text).into_iter();
    problems.map(|problem| diagnostic(document, problem.span, problem.code, problem.message))
}

/// Leaves out problems by their codes, like Angular does with `PRIVATE`. What else it checks is a matter of the code that
/// is generated (`web_mapper::Options`).
pub fn filter(
    ls: &LanguageService,
    uri: &DocumentUri,
    document: impl FnOnce(&str) -> Option<Arc<Document>>,
    diagnostics: &mut Vec<lsproto::Diagnostic>,
) {
    let code = |diagnostic: &lsproto::Diagnostic| {
        diagnostic.code.as_ref().and_then(|code| code.integer).unwrap_or_default()
    };
    let extension = uri.0.rsplit_once('.').map(|(_, extension)| extension);
    let is_file = extension == Some("html");
    if !is_file && extension != Some("ts") {
        return;
    }
    // `strictInputAccessModifiers` has the name of an input twice, and so a hint about that.
    diagnostics.dedup_by(|a, b| a.range == b.range && a.code == b.code && a.message == b.message);
    let (_, file) = ls.get_program_and_file(uri);
    let unfinished = web_mapper::unfinished(file);
    if unfinished.is_empty()
        && !diagnostics.iter().any(|d| matches!(code(d), INDEX_SIGNATURE | PARAMETER | PRIVATE))
    {
        return;
    }
    let Some(document) = document(file.original_text()) else {
        return;
    };
    let templates = if is_file { Vec::new() } else { web_mapper::inline_templates(file) };
    let mut texts: Vec<_> = templates.into_iter().map(|(.., text)| text).collect();
    let hosts = if is_file { Vec::new() } else { web_mapper::host_expressions(file) };
    let hosts: Vec<_> =
        hosts.into_iter().map(|span| span.start as usize..span.end as usize).collect();
    texts.extend(hosts.iter().cloned());
    let options = Options(file.parse_options().mapper_options);
    diagnostics.retain(|diagnostic| {
        let (start, end) = offsets(&document, diagnostic.range);
        let around = texts.iter().find(|text| text.start <= start && end <= text.end);
        if !is_file && around.is_none() {
            return true;
        }
        if unfinished.iter().any(|text| text.start <= start && start <= text.end) {
            return false;
        }
        match code(diagnostic) {
            INDEX_SIGNATURE | PARAMETER => false,
            PRIVATE if !options.has(Options::PRIVATE) => {
                let mut before =
                    document.text[around.map_or(0, |text| text.start)..start].to_string();
                if !is_file {
                    // The strings of a script can have these for spaces.
                    for space in ["\\t", "\\n", "\\r"] {
                        before = before.replace(space, " ");
                    }
                }
                let before = before.trim_end_matches(|c: char| c.is_whitespace() || c == '\\');
                // After `...` it is a member of the component, too.
                let object = before.strip_suffix('.').filter(|object| !object.ends_with('.'));
                let object = object.map(|object| object.trim_end_matches('?').trim_end());
                let is_of_other = object.is_some_and(|object| {
                    object.strip_suffix("this").is_none_or(|rest| {
                        let rest = rest.strip_suffix("...").unwrap_or(rest);
                        rest.ends_with(|c: char| {
                            c.is_alphanumeric() || matches!(c, '_' | '$' | '.')
                        })
                    })
                });
                // The name of an input, which `strictInputAccessModifiers` is about.
                let is_input = || {
                    let (from, to) =
                        around.map_or((0, document.text.len()), |text| (text.start, text.end));
                    let text = &document.text[from..to];
                    let place =
                        markup::parse(text, Language::Html).place(text, (start - from) as u32);
                    matches!(place, Some(Place::Attribute { .. }))
                };
                let is_in_host = around.is_some_and(|text| hosts.contains(text));
                is_of_other || !is_in_host && options.has(Options::ACCESS) && is_input()
            }
            _ => true,
        }
    });
}
