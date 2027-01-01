//! What follows from the structure of the text alone: closing tags, tag pairs, folding, selection and links.

use tsrs_core::json::JsonMap;
use tsrs_ls::lsconv::file_name_to_document_uri;
use tsrs_lsproto::{self as lsproto, InsertTextFormat, Json, Value};
use web_syntax::Span;
use web_syntax::markup::{self, Element, Language, Place, Tree};

use crate::document::Document;
use crate::paths::use_of_attribute;
use crate::{Workspace, data, vocabulary};

fn tree_of(document: &Document) -> Option<Tree> {
    Some(markup::parse(&document.text, document.language?))
}

/// The element with its closing tag.
fn span_of(text: &str, element: &Element) -> Span {
    let end = element.close.map_or(element.open.end, |close| {
        let rest = &text[close.end as usize..];
        close.end + rest.find('>').map_or(0, |end| end as u32 + 1)
    });
    Span { start: element.open.start, end }
}

/// The content of the element.
fn content_of(element: &Element) -> Option<Span> {
    Some(Span { start: element.open.end, end: element.close?.start - 2 })
}

/// What to insert after `character` was typed.
pub fn auto_insert(
    document: &Document,
    position: lsproto::Position,
    character: &str,
) -> Option<lsproto::VSOnAutoInsertResponse> {
    let language = document.language?;
    let text = &*document.text;
    let offset = document.offset(position);
    let before = &text[..offset as usize];
    let insert = match character {
        ">" => format!("$0</{}>", tree_of(document)?.closing_tag_after(text, offset)?),
        "/" if before.ends_with("</") => {
            let tree = tree_of(document)?;
            let is_free = !text[offset as usize..].starts_with(|c: char| c.is_alphanumeric());
            let is_tag = matches!(tree.place(text, offset), Some(Place::ClosingTag(_)));
            format!("{}>$0", tree.open_tag_at(text, offset).filter(|_| is_tag && is_free)?)
        }
        "=" if matches!(language, Language::Html | Language::Vue) => {
            let tree = tree_of(document)?;
            let is_written = text[offset as usize..].starts_with(['"', '\'', '{']);
            let place = tree.place(text, offset - 1)?;
            let is_name = matches!(place, Place::Attribute { name, .. } if name.end == offset - 1);
            (is_name && !is_written && !tree.is_opaque(offset)).then(|| "\"$0\"".to_string())?
        }
        _ => return None,
    };
    Some(lsproto::VSOnAutoInsertResponse {
        vs_on_auto_insert_response_item: Some(lsproto::VSOnAutoInsertResponseItem {
            vs_text_edit_format: InsertTextFormat::SNIPPET,
            vs_text_edit: lsproto::TextEdit {
                range: document.range(Span { start: offset, end: offset }),
                new_text: insert,
            },
        }),
    })
}

/// The names of a tag pair, to edit both at once.
pub fn linked_ranges(
    document: &Document,
    position: lsproto::Position,
) -> Option<lsproto::LinkedEditingRangeResponse> {
    let pair = tree_of(document)?.tag_pair_at(&document.text, document.offset(position))?;
    Some(lsproto::LinkedEditingRangeResponse {
        linked_editing_ranges: Some(lsproto::LinkedEditingRanges {
            ranges: pair.iter().map(|name| document.range(*name)).collect(),
            word_pattern: Some("[A-Za-z][-\\w.:]*".to_string()),
        }),
    })
}

/// The names in the opening and the closing tag at the position, if a rename can change both: not those of components,
/// which are names of the script, nor of the parts of a component file.
pub fn renamed_tags(document: &Document, position: lsproto::Position) -> Option<[Span; 2]> {
    let text = &*document.text;
    let language = document.language?;
    let pair = tree_of(document)?.tag_pair_at(text, document.offset(position))?;
    let name = pair[0].text(text);
    let is_element = match language {
        Language::Html => true,
        _ => !name.contains([':', '-', '.']) && !name.starts_with(|c: char| c.is_ascii_uppercase()),
    };
    let is_part = matches!(name, "script" | "style" | "template");
    // `<card>` is the component `Card` in Vue.
    let is_component = language == Language::Vue
        && data::html().tag(name).is_none()
        && name.chars().next().is_some_and(|first| {
            let component = format!("{}{}", first.to_ascii_uppercase(), &name[1..]);
            text.split(|c: char| !c.is_alphanumeric()).any(|word| word == component)
                || vocabulary::elements(language, false)
                    .iter()
                    .any(|own| own.name == component || own.name == name)
        });
    (is_element && !is_part && !is_component).then_some(pair)
}

/// The names of the parts of the Svelte block with one at the offset: those of `{#if}`, `{:else}` and `{/if}`. Of
/// `{@html}` there is only one.
pub fn svelte_block(text: &str, offset: u32) -> Option<Vec<Span>> {
    let mut open: Vec<Vec<Span>> = Vec::new();
    for (at, _) in text.match_indices('{') {
        let rest = &text[at + 1..];
        let Some(mark @ ('#' | ':' | '/' | '@')) = rest.chars().next() else {
            continue;
        };
        let length = rest[1..].find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(rest.len() - 1);
        let name = Span::new(at + 2, at + 2 + length);
        if length == 0 {
            continue;
        }
        match mark {
            '#' => open.push(vec![name]),
            '@' if name.touches(offset) => return Some(vec![name]),
            ':' => open.last_mut()?.push(name),
            '/' => {
                let is_same = |parts: &Vec<Span>| parts[0].text(text) == name.text(text);
                let Some(depth) = open.iter().rposition(is_same) else {
                    continue;
                };
                let mut parts = open.swap_remove(depth);
                open.truncate(depth);
                parts.push(name);
                if parts.iter().any(|part| part.touches(offset)) {
                    return Some(parts);
                }
            }
            _ => {}
        }
    }
    open.into_iter().find(|parts| parts.iter().any(|part| part.touches(offset)))
}

/// The names of the tag pair or the block at the position.
pub fn tag_highlights(
    document: &Document,
    position: lsproto::Position,
) -> Option<lsproto::DocumentHighlightResponse> {
    let offset = document.offset(position);
    let tree = tree_of(document)?;
    let names = match tree.tag_pair_at(&document.text, offset) {
        Some(pair) => pair.to_vec(),
        None if document.language == Some(Language::Svelte) => {
            svelte_block(&document.text, offset)?
        }
        None => return None,
    };
    let highlights = names
        .iter()
        .map(|name| lsproto::DocumentHighlight {
            range: document.range(*name),
            ..Default::default()
        })
        .collect();
    Some(lsproto::DocumentHighlightResponse { document_highlights: Some(highlights) })
}

/// The folding ranges of the elements and comments; those of embedded styles are `Workspace::folding_ranges`'s.
pub fn markup_folding(document: &Document) -> Vec<lsproto::FoldingRange> {
    let Some(tree) = tree_of(document) else {
        return Vec::new();
    };
    let elements = tree.elements.iter().filter_map(|element| {
        let range = document.range(content_of(element)?);
        // The line of the closing tag stays visible.
        (range.end.line > range.start.line + 1).then(|| lsproto::FoldingRange {
            start_line: range.start.line,
            end_line: range.end.line - 1,
            ..Default::default()
        })
    });
    let comments = tree.comments.iter().filter_map(|comment| {
        let range = document.range(*comment);
        (range.end.line > range.start.line).then(|| lsproto::FoldingRange {
            start_line: range.start.line,
            end_line: range.end.line,
            kind: Some(lsproto::FoldingRangeKind::COMMENT),
            ..Default::default()
        })
    });
    elements.chain(comments).collect()
}

/// The larger and larger things around an offset.
fn enclosing(document: &Document, offset: u32) -> Vec<Span> {
    let text = &*document.text;
    let mut spans = vec![Span::new(0, text.len())];
    if let Some(tree) = tree_of(document) {
        for element in &tree.elements {
            spans.push(span_of(text, element));
            spans.extend(content_of(element));
            spans.extend([element.open, element.tag]);
            spans.extend(element.close);
            for attribute in &element.attributes {
                let end = attribute.value.map_or(attribute.name.end, |value| {
                    let is_quoted = text[value.end as usize..].starts_with(['"', '\'']);
                    value.end + u32::from(is_quoted)
                });
                spans.push(Span { start: attribute.name.start, end });
                spans.push(attribute.name);
                spans.extend(attribute.value);
            }
        }
        spans.extend(&tree.comments);
    }
    if let Some(style) = document.style_at(offset) {
        for node in &style.sheet.nodes {
            let own = [Some(node.range), Some(node.name), Some(node.value), node.body];
            spans.extend(own.into_iter().flatten().map(|span| span.shifted(style.start)));
        }
    }
    let is_word = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_');
    let start = text[..offset as usize].trim_end_matches(is_word).len();
    let rest = &text[offset as usize..];
    let length = rest.find(|c| !is_word(c)).unwrap_or(rest.len());
    spans.push(Span::new(start, offset as usize + length));
    spans.retain(|span| !span.is_empty() && span.touches(offset));
    spans.sort_by_key(|span| std::cmp::Reverse(span.end - span.start));
    spans.dedup();
    // A chain: each is in the one before.
    let mut chain: Vec<Span> = Vec::with_capacity(spans.len());
    for span in spans {
        if chain.last().is_none_or(|outer| outer.start <= span.start && span.end <= outer.end) {
            chain.push(span);
        }
    }
    chain
}

pub fn selection_ranges(
    document: &Document,
    positions: &[lsproto::Position],
) -> lsproto::SelectionRangeResponse {
    let ranges = positions
        .iter()
        .map(|position| {
            let offset = document.offset(*position);
            let mut result: Option<lsproto::SelectionRange> = None;
            for span in enclosing(document, offset) {
                let parent = result.take().map(Box::new);
                result = Some(lsproto::SelectionRange { range: document.range(span), parent });
            }
            result.unwrap_or_default()
        })
        .collect();
    lsproto::SelectionRangeResponse { selection_ranges: Some(ranges) }
}

/// Whether a position of a component file is one of markup or styles, and not of its script.
pub fn is_in_markup(document: &Document, positions: &[lsproto::Position]) -> bool {
    let Some(tree) = tree_of(document) else {
        return false;
    };
    positions.iter().all(|position| {
        let offset = document.offset(*position);
        document.style_at(offset).is_some()
            || !tree.is_opaque(offset) && !markup::is_in_expression(&document.text, offset as usize)
    })
}

/// The outline of the markup. Templates of Angular have their blocks and variables in it.
pub fn element_symbols(document: &Document, is_angular: bool) -> Vec<lsproto::DocumentSymbol> {
    let Some(tree) = tree_of(document) else {
        return Vec::new();
    };
    let text = &*document.text;
    let is_html = document.language == Some(Language::Html);
    let mut children: Vec<Vec<lsproto::DocumentSymbol>> = vec![Vec::new(); tree.elements.len()];
    let mut roots = Vec::new();
    // Children come after their parents.
    for (i, element) in tree.elements.iter().enumerate().rev() {
        let mut own = std::mem::take(&mut children[i]);
        own.reverse();
        let mut name = element.tag.text(text).to_string();
        // Of the script and the styles of a component, the contents are in the outline.
        if !is_html && element.parent.is_none() && matches!(&*name, "script" | "style") {
            continue;
        }
        for attribute in &element.attributes {
            let Some(value) = attribute.value.map(|value| value.text(text)) else {
                continue;
            };
            match attribute.name.text(text) {
                "id" => name.insert_str(element.tag.text(text).len(), &format!("#{value}")),
                "class" => {
                    for class in value.split_ascii_whitespace().take(3) {
                        name.push('.');
                        name.push_str(class);
                    }
                }
                _ => {}
            }
        }
        let symbol = lsproto::DocumentSymbol {
            name,
            kind: lsproto::SymbolKind::FIELD,
            range: document.range(span_of(text, element)),
            selection_range: document.range(element.tag),
            children: (!own.is_empty()).then_some(own),
            ..Default::default()
        };
        match element.parent {
            Some(parent) => children[parent as usize].push(symbol),
            None => roots.push(symbol),
        }
    }
    roots.reverse();
    if is_angular {
        let mut all: Vec<lsproto::DocumentSymbol> = Vec::new();
        flatten(roots, &mut all);
        control_flow(document, &tree, &mut all);
        return nested(all);
    }
    roots
}

fn flatten(symbols: Vec<lsproto::DocumentSymbol>, all: &mut Vec<lsproto::DocumentSymbol>) {
    for mut symbol in symbols {
        let children = symbol.children.take();
        all.push(symbol);
        flatten(children.unwrap_or_default(), all);
    }
}

/// Puts the symbols into those around them.
fn nested(mut all: Vec<lsproto::DocumentSymbol>) -> Vec<lsproto::DocumentSymbol> {
    let start =
        |symbol: &lsproto::DocumentSymbol| (symbol.range.start.line, symbol.range.start.character);
    let end =
        |symbol: &lsproto::DocumentSymbol| (symbol.range.end.line, symbol.range.end.character);
    all.sort_by(|a, b| start(a).cmp(&start(b)).then(end(b).cmp(&end(a))));
    let mut open: Vec<lsproto::DocumentSymbol> = Vec::new();
    let mut roots = Vec::new();
    let mut close = |open: &mut Vec<lsproto::DocumentSymbol>| {
        let Some(symbol) = open.pop() else {
            return;
        };
        match open.last_mut() {
            Some(parent) => parent.children.get_or_insert_default().push(symbol),
            None => roots.push(symbol),
        }
    };
    for symbol in all {
        while open.last().is_some_and(|last| end(last) <= start(&symbol)) {
            close(&mut open);
        }
        open.push(symbol);
    }
    while !open.is_empty() {
        close(&mut open);
    }
    roots
}

/// The end of what the bracket at the offset opens.
fn closing(text: &str, open: usize) -> usize {
    let bytes = text.as_bytes();
    let (start, end) = if bytes[open] == b'(' { (b'(', b')') } else { (b'{', b'}') };
    let mut depth = 0;
    for (at, &byte) in bytes.iter().enumerate().skip(open) {
        if byte == start {
            depth += 1;
        } else if byte == end {
            depth -= 1;
            if depth == 0 {
                return at;
            }
        }
    }
    text.len()
}

/// The blocks, `@let` and `#name` of a template of Angular.
fn control_flow(document: &Document, tree: &Tree, symbols: &mut Vec<lsproto::DocumentSymbol>) {
    let text = &*document.text;
    let mut add = |name: String, kind: lsproto::SymbolKind, range: Span, selection: Span| {
        symbols.push(lsproto::DocumentSymbol {
            name,
            kind,
            range: document.range(range),
            selection_range: document.range(selection),
            ..Default::default()
        });
    };
    for attribute in tree.elements.iter().flat_map(|element| &element.attributes) {
        if attribute.name.text(text).starts_with('#') {
            let name = attribute.name;
            add(name.text(text).to_string(), lsproto::SymbolKind::VARIABLE, name, name);
        }
    }
    let is_word = |c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '$';
    for (start, _) in text.match_indices('@') {
        let offset = start as u32;
        if tree.elements.iter().any(|own| own.open.start < offset && offset < own.open.end)
            || tree.comments.iter().any(|own| own.start < offset && offset < own.end)
        {
            continue;
        }
        let word = start + 1;
        let word_end = word + text[word..].find(is_word).unwrap_or(text.len() - word);
        let mut name = &text[start..word_end];
        if name == "@let" {
            let from = word_end + (text[word_end..].len() - text[word_end..].trim_start().len());
            let to = from + text[from..].find(is_word).unwrap_or(text.len() - from);
            let end = to + text[to..].find(';').map_or(text.len() - to, |at| at + 1);
            let own = Span::new(from, to);
            let label = format!("@let {}", own.text(text));
            add(label, lsproto::SymbolKind::VARIABLE, Span::new(start, end), own);
            continue;
        }
        if !vocabulary::ANGULAR_BLOCKS.iter().any(|own| own.name == name) {
            continue;
        }
        let mut at = word_end;
        // `@else if`
        if name == "@else" && text[at..].trim_start().starts_with("if") {
            at += text[at..].find("if").unwrap_or_default() + 2;
            name = &text[start..at];
        }
        let head = at;
        let next = |at: usize| text.len() - text[at..].trim_start().len();
        let mut label = name.to_string();
        let mut parameters = None;
        if text[next(at)..].starts_with('(') {
            let open = next(at);
            let close = closing(text, open);
            let content = &text[open + 1..close];
            let shown: Vec<&str> = content
                .split(';')
                .map(str::trim)
                .filter(|part| !part.starts_with("track"))
                .collect();
            label = format!("{name} ({})", shown.join("; "));
            parameters = Some((open + 1, content));
            at = (close + 1).min(text.len());
        }
        let body = next(at);
        let end = if text[body..].starts_with('{') {
            (closing(text, body) + 1).min(text.len())
        } else {
            at
        };
        add(label, lsproto::SymbolKind::STRUCT, Span::new(start, end), Span::new(start, head));
        // `user of users`, `; let i = $index, last = $last`, `; as own`
        let Some((from, content)) = parameters else {
            continue;
        };
        let mut part_start = from;
        for (i, part) in content.split(';').enumerate() {
            let trimmed = part_start + (part.len() - part.trim_start().len());
            let part_text = part.trim();
            let mut variable = |at: usize, label: &str| {
                let end = at + text[at..].find(is_word).unwrap_or(text.len() - at);
                if end > at {
                    let own = Span::new(at, end);
                    let label = format!("{label} {}", own.text(text));
                    add(label, lsproto::SymbolKind::VARIABLE, own, own);
                }
            };
            if i == 0 && name == "@for" {
                variable(trimmed, "let");
            } else if part_text.starts_with("as ") {
                variable(trimmed + 3, "as");
            } else if let Some(list) = part_text.strip_prefix("let ") {
                let mut at = trimmed + 4;
                for entry in list.split(',') {
                    variable(at + (entry.len() - entry.trim_start().len()), "let");
                    at += entry.len() + 1;
                }
            }
            part_start += part.len() + 1;
        }
    }
}

impl Workspace {
    /// The paths in the document, with the files they lead to.
    pub(crate) fn paths(&self, document: &Document) -> Vec<(Span, String)> {
        let text = &*document.text;
        let mut found: Vec<(Span, String)> = Vec::new();
        if let Some(tree) = tree_of(document) {
            for element in &tree.elements {
                let tag = element.tag.text(text);
                for attribute in &element.attributes {
                    if let Some(value) = attribute.value
                        && use_of_attribute(tag, attribute.name.text(text)).is_some()
                        && let Some(file) = self.file_at(document, value.text(text))
                    {
                        found.push((value, file));
                    }
                }
            }
        }
        for style in document.styles() {
            for import in &style.sheet.imports {
                if let Some(file) = self.index.resolve(&document.path, &import.specifier) {
                    found.push((import.span.shifted(style.start), file.to_string()));
                }
            }
            for (at, _) in style.source.match_indices("url(") {
                let rest = &style.source[at + 4..];
                let inner = rest.split(')').next().unwrap_or_default();
                let path = inner.trim().trim_matches(['"', '\'']);
                let start = at + 4 + inner.find(path).unwrap_or(0);
                if let Some(file) = self.file_at(document, path) {
                    let span = Span::new(start, start + path.len());
                    found.push((span.shifted(style.start), file));
                }
            }
        }
        found
    }

    /// The files that the document names, as links.
    pub(crate) fn links(&self, document: &Document) -> Value {
        let links = self.paths(document).into_iter().map(|(span, file)| {
            let mut link = JsonMap::default();
            link.insert("range".to_string(), document.range(span).to_json());
            link.insert("target".to_string(), Value::String(file_name_to_document_uri(&file).0));
            Value::Object(link)
        });
        Value::Array(links.collect())
    }
}
