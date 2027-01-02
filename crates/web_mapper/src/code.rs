//! Generated TypeScript with the source range each part came from.

use std::ops::Range;
use std::sync::LazyLock;

use crate::expression::quoted;
use memchr::memmem::Finder;
use rustc_hash::FxHashMap;
use tsrs_core::{P, ScriptKind};
use tsrs_spanmap::{Feature, Kind, Segment, SpanMap};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub start: u32,
    pub end: u32,
}

impl Span {
    pub fn new(start: usize, end: usize) -> Span {
        Span { start: start as u32, end: end as u32 }
    }

    pub fn text(self, source: &str) -> &str {
        &source[self.start as usize..self.end as usize]
    }

    /// The span without surrounding whitespace.
    #[must_use]
    pub fn trimmed(self, source: &str) -> Span {
        let text = self.text(source);
        let start = self.start as usize + (text.len() - text.trim_start().len());
        Span::new(start, start + text.trim().len())
    }
}

/// How a script with this `lang` is read on its own. JavaScript can have JSX.
pub fn script_kind(lang: Option<&str>) -> Option<ScriptKind> {
    match lang.unwrap_or("js") {
        "ts" | "typescript" => Some(ScriptKind::TS),
        "" | "js" | "javascript" | "jsx" | "tsx" => Some(ScriptKind::TSX),
        _ => None,
    }
}

/// Everything that finds a declaration or its uses.
pub const LINK: Feature = Feature::Definition
    .union(Feature::TypeDefinition)
    .union(Feature::Implementation)
    .union(Feature::References)
    .union(Feature::DocumentHighlights)
    .union(Feature::Rename)
    .union(Feature::CallHierarchy);

/// The names that generated code declares, wherever they are in the text.
fn names(text: &str) -> impl Iterator<Item = &str> {
    static PREFIX: LazyLock<Finder> = LazyLock::new(|| Finder::new("__VLS_"));
    PREFIX.find_iter(text.as_bytes()).map(|start| {
        let name = &text[start..];
        &name[..name.find(|c: char| !c.is_alphanumeric() && c != '_').unwrap_or(name.len())]
    })
}

/// A part of a replacement.
#[derive(Clone, Debug)]
pub enum Piece {
    Text(String),
    Source {
        text: String,
        span: Span,
        kind: Kind,
        features: Feature,
    },
    /// See `Code::argument`.
    Argument {
        text: String,
        at: u32,
    },
}

impl Piece {
    fn text(&self) -> &str {
        match self {
            Piece::Text(text) | Piece::Source { text, .. } | Piece::Argument { text, .. } => text,
        }
    }
}

/// Replaces a range of generated text.
#[derive(Clone, Debug)]
pub struct Edit {
    pub start: u32,
    pub end: u32,
    pub pieces: Vec<Piece>,
}

#[derive(Clone, Debug, Default)]
pub struct Code {
    pub text: String,
    pub segments: Vec<Segment>,
    /// The scripts of the component that can be formatted, in the source, and how each is read on its own.
    pub scripts: Vec<(Span, ScriptKind)>,
    /// Ranges of the text that only have to be right in their syntax.
    pub unchecked: Vec<Range<u32>>,
    /// Parts of the source that are translated, but are no code there: also their syntax does not have to be right.
    pub unfinished: Vec<Span>,
}

impl Code {
    pub fn len(&self) -> u32 {
        self.text.len() as u32
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Text with no counterpart in the source.
    pub fn push(&mut self, text: &str) {
        self.text.push_str(text);
    }

    /// Source text, copied.
    pub fn copy(&mut self, source: &str, span: Span, features: Feature) {
        self.mapped(span.text(source), span, Kind::VERBATIM, features);
    }

    /// A script of the component, copied. Without `kind` it is in another language.
    pub fn script(&mut self, source: &str, span: Span, kind: Option<ScriptKind>) {
        // One that is still being written goes on to the end of the file, over the markup.
        let rest = &source[span.end as usize..];
        let is_closed = rest.starts_with("---")
            || rest.strip_prefix("</script").is_some_and(|rest| rest.trim_start().starts_with('>'));
        if let Some(kind) = kind.filter(|_| is_closed) {
            self.scripts.push((span, kind));
        }
        self.copy(source, span, Feature::All);
    }

    /// Text that stands for the source range as a whole.
    pub fn mapped(&mut self, text: &str, span: Span, kind: Kind, features: Feature) {
        // The whitespace that TypeScript wants depends on what is around the text here, not in the source.
        let features = features.difference(Feature::Formatting);
        let start = self.len();
        self.text.push_str(text);
        self.segments.push(Segment {
            virtual_start: start,
            virtual_end: self.len(),
            original_start: span.start,
            original_end: span.end,
            kind,
            features,
        });
    }

    /// Writes a string that is `span` in the source.
    pub fn string(&mut self, text: &str, span: Span) {
        if text.contains(['"', '\\', '\n', '\r']) {
            self.mapped(&quoted(text), span, Kind::ATOM, Feature::None);
        } else {
            self.push("\"");
            self.mapped(text, span, Kind::VERBATIM, Feature::All);
            self.push("\"");
        }
    }

    fn piece(&mut self, piece: &Piece) {
        match piece {
            Piece::Text(text) => self.push(text),
            Piece::Source { text, span, kind, features } => {
                self.mapped(text, *span, *kind, *features);
            }
            Piece::Argument { text, at } => self.argument(text, *at),
        }
    }

    /// What opens an argument whose own problems are not shown, but the name of its parameter is.
    pub fn argument(&mut self, text: &str, at: u32) {
        let start = self.len();
        self.mapped(text, Span { start: at, end: at }, Kind::ATOM, Feature::InlayHints);
        // What comes next can open something, too.
        self.unchecked.push(start..self.len() - 1);
    }

    /// The source range of generated text inside one copied segment.
    pub fn source_of(&self, start: u32, end: u32) -> Option<(Span, Feature)> {
        let index = self.segments.partition_point(|segment| segment.virtual_end < end);
        let segment = self.segments.get(index)?;
        if segment.kind != Kind::VERBATIM || segment.virtual_start > start {
            return None;
        }
        let to_source = |position: u32| segment.original_start + (position - segment.virtual_start);
        Some((Span { start: to_source(start), end: to_source(end) }, segment.features))
    }

    /// Where `start..end`, which is at an edge of something that has a source, is in it.
    #[must_use]
    pub fn edge_of(&self, start: u32, end: u32) -> Option<Span> {
        if let Some((span, _)) = self.source_of(start, end) {
            return Some(span);
        }
        let index = self.segments.partition_point(|segment| segment.virtual_end < end);
        let segment = self.segments.get(index).filter(|segment| segment.virtual_start <= start)?;
        Some(Span { start: segment.original_start, end: segment.original_end })
    }

    /// Leaves out the declarations at the start, one on each line up to `end`, that nothing uses: the checker looks at
    /// all of them after every edit, and some go through the types of the whole DOM. Imports stay: if a file has the same
    /// ones after an edit, the checker replaces it and keeps the rest of the program.
    #[must_use]
    pub fn without_unused(mut self, end: usize) -> Code {
        let (declarations, code) = self.text.split_at(end);
        let lines: Vec<&str> = declarations.split_inclusive('\n').collect();
        let mut is_kept = vec![false; lines.len()];
        let mut unused: FxHashMap<&str, Vec<usize>> = FxHashMap::default();
        for (i, line) in lines.iter().enumerate() {
            match names(line).next().filter(|_| !line.starts_with("import ")) {
                Some(name) => unused.entry(name).or_default().push(i),
                None => is_kept[i] = true,
            }
        }
        // One that is kept can use others, before or after it.
        let mut users = vec![code];
        while let Some(user) = users.pop() {
            for i in names(user).filter_map(|name| unused.remove(name)).flatten() {
                is_kept[i] = true;
                users.push(lines[i]);
            }
        }
        let mut text = String::with_capacity(self.text.len());
        text.extend(
            lines.iter().zip(is_kept).filter(|(_, is_kept)| *is_kept).map(|(line, _)| *line),
        );
        let removed = (end - text.len()) as u32;
        text.push_str(code);
        self.text = text;
        for segment in &mut self.segments {
            segment.virtual_start -= removed;
            segment.virtual_end -= removed;
        }
        for range in &mut self.unchecked {
            *range = range.start - removed..range.end - removed;
        }
        self
    }

    /// Applies edits that do not overlap. A copied segment around an edit is split.
    #[must_use]
    pub fn edited(self, mut edits: Vec<Edit>) -> Code {
        // Stable: insertions at one place stay in the order they were made.
        edits.sort_by_key(|edit| (edit.start, edit.end));
        let mut result = Code {
            text: String::with_capacity(self.text.len() + edits.len() * 16),
            segments: Vec::with_capacity(self.segments.len() + edits.len() * 2),
            scripts: self.scripts,
            unchecked: Vec::new(),
            unfinished: self.unfinished,
        };
        let mut segments = self.segments.iter().copied().peekable();
        let mut position = 0;
        // Copies unchanged text up to `end`, with its segments.
        let mut copy_until = |result: &mut Code, position: &mut u32, end: u32, skip: bool| {
            while let Some(segment) = segments.peek_mut() {
                if segment.virtual_start >= end && segment.virtual_end > end {
                    break;
                }
                if !skip && segment.virtual_start > *position {
                    result.push(&self.text[*position as usize..segment.virtual_start as usize]);
                }
                *position = (*position).max(segment.virtual_start);
                let stop = segment.virtual_end.min(end);
                let is_whole = stop == segment.virtual_end;
                if !skip {
                    let text = &self.text[segment.virtual_start as usize..stop as usize];
                    let length = stop - segment.virtual_start;
                    let original_end = if segment.kind == Kind::VERBATIM {
                        segment.original_start + length
                    } else {
                        segment.original_end
                    };
                    let span = Span { start: segment.original_start, end: original_end };
                    result.mapped(text, span, segment.kind, segment.features);
                }
                *position = stop;
                if is_whole {
                    segments.next();
                } else {
                    // Only copied text can be split; the rest of the segment is left for later.
                    segment.original_start += stop - segment.virtual_start;
                    segment.virtual_start = stop;
                    break;
                }
            }
            if *position < end {
                if !skip {
                    result.push(&self.text[*position as usize..end as usize]);
                }
                *position = end;
            }
        };
        for edit in &edits {
            if edit.start < position {
                debug_assert!(false, "overlapping edits at {}", edit.start);
                continue;
            }
            copy_until(&mut result, &mut position, edit.start, false);
            for piece in &edit.pieces {
                result.piece(piece);
            }
            copy_until(&mut result, &mut position, edit.end, true);
        }
        let end = self.text.len() as u32;
        copy_until(&mut result, &mut position, end, false);
        // No edit is over the start or end of a range.
        let (mut added, mut removed) = (0, 0);
        let mut ends = Vec::with_capacity(edits.len());
        for edit in &edits {
            added += edit.pieces.iter().map(|piece| piece.text().len() as u32).sum::<u32>();
            removed += edit.end - edit.start;
            ends.push((edit.end, edit.end + added - removed));
        }
        let moved = |at: u32| {
            let count = ends.partition_point(|&(end, _)| end <= at);
            let (old, new) = count.checked_sub(1).map_or((0, 0), |last| ends[last]);
            at - old + new
        };
        let unchecked = self.unchecked.iter();
        result.unchecked.extend(unchecked.map(|range| moved(range.start)..moved(range.end)));
        result
    }

    pub fn span_map(&self) -> P<SpanMap> {
        tsrs_spanmap::new(&self.segments)
    }
}
