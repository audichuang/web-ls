use std::sync::Arc;

use tsrs_ls::lsconv::file_name_to_document_uri;
use tsrs_lsproto::{self as lsproto, DocumentUri};
use web_index::FileKind;
use web_syntax::angular::{self, Inline};
use web_syntax::css::{self, Dialect, Stylesheet};
use web_syntax::markup::Language;
use web_syntax::{LineIndex, PositionEncoding, Span, html};

use crate::Workspace;

/// One version of a file, with what converts its offsets.
pub struct Document {
    pub path: Arc<str>,
    pub kind: FileKind,
    pub text: Arc<str>,
    /// The language of the markup.
    pub language: Option<Language>,
    /// If the markup is in the decorator of an Angular component: its parts and the whole script.
    pub inline: Option<(Inline, Arc<str>)>,
    lines: LineIndex,
    encoding: PositionEncoding,
}

/// A stylesheet and where it starts in its document.
pub struct Style<'a> {
    pub sheet: Stylesheet,
    pub source: &'a str,
    pub start: u32,
    pub dialect: Dialect,
}

impl Workspace {
    pub(crate) fn document(&self, path: &str) -> Option<Document> {
        let text = self.index.text(path)?;
        self.document_with_text(path, text)
    }

    /// A document of no kind this crate indexes.
    pub(crate) fn other_document(&self, path: &str, text: Arc<str>) -> Document {
        Document {
            path: path.into(),
            kind: FileKind::Script,
            language: None,
            inline: None,
            lines: LineIndex::new(&text),
            text,
            encoding: self.encoding,
        }
    }

    /// The templates and styles in the Angular components of a script, as a document of markup with the same offsets.
    pub(crate) fn inline_document(&self, path: &str, text: Arc<str>) -> Option<Document> {
        let inline = angular::inline(&text);
        if inline.is_empty() {
            return None;
        }
        let markup: Arc<str> = inline.markup(&text).into();
        Some(Document {
            path: path.into(),
            kind: FileKind::Markup,
            language: Some(Language::Html),
            lines: LineIndex::new(&markup),
            text: markup,
            inline: Some((inline, text)),
            encoding: self.encoding,
        })
    }

    pub(crate) fn document_with_text(&self, path: &str, text: Arc<str>) -> Option<Document> {
        Some(Document {
            path: path.into(),
            kind: FileKind::from_path(path)?,
            language: Language::from_path(path),
            inline: None,
            lines: LineIndex::new(&text),
            text,
            encoding: self.encoding,
        })
    }
}

impl Document {
    pub fn uri(&self) -> DocumentUri {
        file_name_to_document_uri(&self.path)
    }

    pub fn offset(&self, position: lsproto::Position) -> u32 {
        self.lines.offset(&self.text, position.line, position.character, self.encoding)
    }

    pub fn range(&self, span: Span) -> lsproto::Range {
        let position = |offset| {
            let (line, character) = self.lines.position(&self.text, offset, self.encoding);
            lsproto::Position { line, character }
        };
        lsproto::Range { start: position(span.start), end: position(span.end) }
    }

    pub fn location(&self, span: Span) -> lsproto::Location {
        lsproto::Location { uri: self.uri(), range: self.range(span) }
    }

    /// The stylesheets in the document: itself, or its `<style>` elements.
    pub fn styles(&self) -> Vec<Style<'_>> {
        match self.kind {
            FileKind::Style(dialect) => vec![Style {
                sheet: css::parse(&self.text, dialect),
                source: &self.text,
                start: 0,
                dialect,
            }],
            FileKind::Markup => html::parse(&self.text)
                .styles
                .into_iter()
                .map(|style| {
                    let source = style.content.text(&self.text);
                    Style {
                        sheet: css::parse(source, style.dialect),
                        source,
                        start: style.content.start,
                        dialect: style.dialect,
                    }
                })
                .chain(self.inline_styles())
                .collect(),
            FileKind::Script => Vec::new(),
        }
    }

    fn inline_styles(&self) -> impl Iterator<Item = Style<'_>> {
        self.inline.iter().flat_map(|(inline, text)| {
            inline.styles.iter().map(|span| {
                let source = span.text(text);
                Style {
                    sheet: css::parse(source, Dialect::Scss),
                    source,
                    start: span.start,
                    dialect: Dialect::Scss,
                }
            })
        })
    }

    pub fn style_at(&self, offset: u32) -> Option<Style<'_>> {
        self.styles()
            .into_iter()
            .find(|style| Span::new(0, style.source.len()).shifted(style.start).touches(offset))
    }
}

/// Applies an incremental change. Later changes are relative to the text the earlier ones made.
pub fn apply(
    text: &str,
    changes: &[lsproto::TextDocumentContentChangePartialOrWholeDocument],
    encoding: PositionEncoding,
) -> String {
    let mut text = text.to_string();
    for change in changes {
        if let Some(whole) = &change.whole_document {
            text.clone_from(&whole.text);
        } else if let Some(partial) = &change.partial {
            let lines = LineIndex::new(&text);
            let offset = |position: lsproto::Position| {
                lines.offset(&text, position.line, position.character, encoding) as usize
            };
            let start = offset(partial.range.start);
            let end = offset(partial.range.end).max(start);
            text.replace_range(start..end, &partial.text);
        }
    }
    text
}
