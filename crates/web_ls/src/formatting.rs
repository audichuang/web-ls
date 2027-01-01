//! Formatting of stylesheets, HTML, the templates of Angular components, and the scripts of the other components.

use tsrs_ast::SourceFile;
use tsrs_core::context::Context;
use tsrs_core::{P, ScriptKind, TextRange};
use tsrs_ls::LanguageService;
use tsrs_lsp::extension::Formatting;
use tsrs_lsproto::{FormattingOptions, TextEdit, TextEditsOrNull};
use web_index::FileKind;
use web_syntax::Span;
use web_syntax::css::Dialect;
use web_syntax::template;

use crate::document::Document;

pub fn format(
    document: &Document,
    is_angular: bool,
    options: FormattingOptions,
) -> TextEditsOrNull {
    let text = &*document.text;
    let crlf = text.split_once('\n').is_some_and(|(first, _)| first.ends_with('\r'));
    let width = options.tab_size.clamp(1, 16) as usize;
    let formatted = match document.kind {
        FileKind::Style(dialect) => {
            let syntax = match dialect {
                Dialect::Css => malva::Syntax::Css,
                Dialect::Scss => malva::Syntax::Scss,
                Dialect::Less => malva::Syntax::Less,
            };
            let mut config = malva::config::FormatOptions::default();
            config.layout.indent_width = width;
            config.layout.use_tabs = !options.insert_spaces;
            if crlf {
                config.layout.line_break = malva::config::LineBreak::Crlf;
            }
            malva::format_text(text, syntax, &config).ok()
        }
        FileKind::Markup => {
            let mut config = markup_fmt::config::FormatOptions::default();
            config.layout.indent_width = width;
            config.layout.use_tabs = !options.insert_spaces;
            if crlf {
                config.layout.line_break = markup_fmt::config::LineBreak::Crlf;
            }
            let language =
                if is_angular { markup_fmt::Language::Angular } else { markup_fmt::Language::Html };
            let formatted =
                markup_fmt::format_text(text, language, &config, |code, _| Ok(code.into())).ok();
            if is_angular {
                formatted.and_then(|formatted| checked(text, formatted))
            } else {
                formatted
            }
        }
        FileKind::Script => None,
    };
    let text_edits = formatted.map(|new_text| {
        if new_text == text {
            return Vec::new();
        }
        vec![TextEdit { range: document.range(Span::new(0, text.len())), new_text }]
    });
    TextEditsOrNull { text_edits }
}

/// What the formatter made of a template, unless it means something else.
fn checked(text: &str, mut formatted: String) -> Option<String> {
    // A line break at the end is text next to what follows the component.
    if !text.ends_with('\n') {
        formatted.truncate(formatted.trim_ascii_end().len());
    }
    template::is_same(text, &formatted).then_some(formatted)
}

/// Formats each script of a component as a file of its own. What it is translated to has other code around it.
pub fn format_scripts(
    ctx: &Context,
    ls: &LanguageService,
    document: &Document,
    options: FormattingOptions,
    what: Formatting,
) -> Vec<TextEdit> {
    let Some(settings) = ls.format_settings(options) else {
        return Vec::new();
    };
    let Some(component) =
        web_mapper::generate(&document.path, &document.text, web_mapper::Options::default())
    else {
        return Vec::new();
    };
    let scripts = std::iter::once(&component)
        .chain(&component.scripts)
        .flat_map(|output| &output.code.scripts);
    let mut edits = Vec::new();
    for &(script, kind) in scripts {
        // What to format, in the script.
        let (start, end) = match what {
            Formatting::Document => (script.start, script.end),
            Formatting::Range(range) => (
                document.offset(range.start).max(script.start),
                document.offset(range.end).min(script.end),
            ),
            Formatting::Typed(position, _) => {
                let offset = document.offset(position);
                (offset.max(script.start), offset.min(script.end))
            }
        };
        let is_outside = match what {
            Formatting::Typed(..) => start != end,
            _ => start >= end,
        };
        if is_outside {
            continue;
        }
        let (start, end) = (start - script.start, end - script.start);
        let text = script.text(&document.text);
        let is_read_as =
            |kind| read(&document.path, text, kind, |file| file.diagnostics().is_empty());
        let has_jsx =
            kind == ScriptKind::TS && !is_read_as(ScriptKind::TS) && is_read_as(ScriptKind::TSX);
        let kind = if has_jsx { ScriptKind::TSX } else { kind };
        let changes = read(&document.path, text, kind, |file| {
            match what {
                Formatting::Document => {
                    LanguageService::get_formatting_edits_for_document(ctx, file, &settings)
                }
                Formatting::Range(_) => {
                    let range = TextRange::new(start, end);
                    let mut changes = LanguageService::get_formatting_edits_for_range(
                        ctx, file, &settings, range,
                    );
                    // It starts with the line.
                    changes.retain(|change| change.pos() >= start && change.end() <= end);
                    changes
                }
                Formatting::Typed(_, key) => LanguageService::get_formatting_edits_after_keystroke(
                    ctx, file, &settings, start, key,
                ),
            }
        });
        edits.extend(changes.into_iter().map(|change| {
            let span = Span { start: change.pos(), end: change.end() }.shifted(script.start);
            TextEdit { range: document.range(span), new_text: change.new_text }
        }));
    }
    edits
}

/// Parses a script as a file of its own.
fn read<T>(
    path: &str,
    script: &str,
    kind: ScriptKind,
    action: impl FnOnce(P<SourceFile>) -> T,
) -> T {
    let extension = if kind == ScriptKind::TSX { ".tsx" } else { ".ts" };
    web_mapper::with_syntax_tree(path, script, extension, kind, action)
}
