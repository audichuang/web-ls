//! Diagnostics, navigation, rename and outline.

use std::fmt::Write as _;
use std::sync::Arc;

use rustc_hash::FxHashMap;
use tsrs_core::collections::OrderedMap;
use tsrs_ls::lsconv::file_name_to_document_uri;
use tsrs_lsproto::{self as lsproto, Error, ErrorCode};
use web_index::{FileKind, Occurrences, definition_source};
use web_syntax::css::{Dialect, NodeKind};
use web_syntax::markup::{self, Language, Place};
use web_syntax::{Fact, NameKind, Role, Span};

use crate::Workspace;
use crate::component::is_in_script;
use crate::data;
use crate::document::{Document, Style};
use crate::{items, structure, vocabulary};

/// Definitions shown when hovering a name that has many.
const MAX_HOVER_DEFINITIONS: usize = 3;

/// The most names of stylesheets in a search of the workspace.
const MAX_SYMBOLS: usize = 256;

pub fn failed(message: impl Into<String>) -> Error {
    Error::wrap_code(ErrorCode::REQUEST_FAILED, Error::new(message))
}

pub fn markdown_hover(value: String, range: lsproto::Range) -> lsproto::Hover {
    lsproto::Hover {
        contents: lsproto::MarkupContentOrStringOrMarkedStringWithLanguageOrMarkedStrings {
            markup_content: Some(lsproto::MarkupContent {
                kind: lsproto::MarkupKind::MARKDOWN,
                value,
            }),
            ..Default::default()
        },
        range: Some(range),
        ..Default::default()
    }
}

impl Workspace {
    /// The places a name at `position` is written, in files with a name of that scope.
    fn occurrences_at(
        &self,
        document: &Document,
        position: lsproto::Position,
    ) -> Option<(Fact, Vec<Occurrences>)> {
        let (name, fact) = self.index.name_at(&document.path, document.offset(position))?;
        self.index.wait_until_scanned();
        Some((fact, self.index.occurrences(&name)))
    }

    fn locations(
        &self,
        occurrences: &[Occurrences],
        accept: impl Fn(&Fact) -> bool,
    ) -> Vec<lsproto::Location> {
        let mut locations = Vec::new();
        for file in occurrences {
            if !file.facts.iter().any(&accept) {
                continue;
            }
            if let Some(document) = self.document_with_text(&file.path, Arc::clone(&file.text)) {
                locations.extend(
                    file.facts
                        .iter()
                        .filter(|fact| accept(fact))
                        .map(|fact| document.location(fact.span)),
                );
            }
        }
        locations
    }

    pub(crate) fn definition(
        &self,
        document: &Document,
        position: lsproto::Position,
    ) -> lsproto::DefinitionResponse {
        let offset = document.offset(position);
        let angular = || {
            self.pipe_definition(document, offset)
                .or_else(|| self.library_definition(document, offset))
        };
        if let Some(pipe) = angular() {
            let locations = Some(vec![pipe]);
            return lsproto::DefinitionResponse { locations, ..Default::default() };
        }
        let named = self.paths(document).into_iter().find(|(span, _)| span.touches(offset));
        let locations = if let Some((_, path)) = named {
            vec![lsproto::Location {
                uri: file_name_to_document_uri(&path),
                range: lsproto::Range::default(),
            }]
        } else {
            self.occurrences_at(document, position).map_or_else(Vec::new, |(_, found)| {
                self.locations(&found, |fact| fact.role == Role::Definition)
            })
        };
        lsproto::DefinitionResponse { locations: Some(locations), ..Default::default() }
    }

    /// The rules and elements for a name in `querySelector(".card")` and the like.
    pub(crate) fn selector_definition(
        &self,
        document: &Document,
        position: lsproto::Position,
    ) -> Option<lsproto::DefinitionResponse> {
        let text = &*document.text;
        let offset = document.offset(position) as usize;
        let is_word = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_');
        let start = text[..offset].trim_end_matches(is_word).len();
        let end = offset + text[offset..].find(|c| !is_word(c)).unwrap_or(text.len() - offset);
        let line = &text[text[..start].rfind('\n').map_or(0, |at| at + 1)..start];
        let quote = line.rfind(['"', '\'', '`'])?;
        // The function whose argument the string is: `classList.add("a", "b")`.
        let call = line[..quote].rfind('(')?;
        let function = line[..call].trim_end();
        let takes = |names: &[&str]| names.iter().any(|name| function.ends_with(name));
        let selector = ["querySelector", "querySelectorAll", "closest", "matches"];
        let classes = [
            "getElementsByClassName",
            "classList.add",
            "classList.remove",
            "classList.toggle",
            "classList.contains",
            "classList.replace",
        ];
        let kind = if takes(&selector) {
            match line[quote + 1..].chars().next_back()? {
                '.' => NameKind::Class,
                '#' => NameKind::Id,
                _ => return None,
            }
        } else if takes(&classes) {
            NameKind::Class
        } else if takes(&["getElementById"]) {
            NameKind::Id
        } else {
            return None;
        };
        let name = web_index::Name {
            kind,
            text: text[start..end].into(),
            scope: web_index::Scope::Workspace,
        };
        let found = self.index.occurrences(&name);
        let mut locations = self.locations(&found, |fact| fact.role == Role::Definition);
        if kind == NameKind::Id {
            // The element with the `id`.
            locations.extend(self.locations(&found, |fact| fact.role == Role::Use));
        }
        (!locations.is_empty()).then(|| lsproto::DefinitionResponse {
            locations: Some(locations),
            ..Default::default()
        })
    }

    /// The names of stylesheets that contain the query: `card`, `.card`, `#main`, `--gap`.
    pub(crate) fn style_symbols(&self, query: &str) -> Vec<lsproto::SymbolInformation> {
        let sigil = query.chars().next().filter(|c| matches!(c, '.' | '#' | '%'));
        let part = query.trim_start_matches(['.', '#', '%']).to_lowercase();
        if part.is_empty() {
            return Vec::new();
        }
        let mut documents: FxHashMap<Arc<str>, Option<Document>> = FxHashMap::default();
        let mut symbols = Vec::new();
        for (path, fact) in self.index.definitions_like(&part, MAX_SYMBOLS) {
            let (own, kind) = match fact.kind {
                NameKind::Class => (Some('.'), lsproto::SymbolKind::CLASS),
                NameKind::Id => (Some('#'), lsproto::SymbolKind::CLASS),
                NameKind::Placeholder => (Some('%'), lsproto::SymbolKind::CLASS),
                NameKind::Mixin | NameKind::Function => (None, lsproto::SymbolKind::FUNCTION),
                NameKind::Keyframes => (None, lsproto::SymbolKind::EVENT),
                NameKind::Variable | NameKind::CustomProperty => {
                    (None, lsproto::SymbolKind::VARIABLE)
                }
            };
            if sigil.is_some() && sigil != own {
                continue;
            }
            let document =
                documents.entry(Arc::clone(&path)).or_insert_with(|| self.document(&path));
            if let Some(document) = document
                && document.text.len() >= fact.span.end as usize
            {
                let name = own.map_or_else(String::new, String::from) + &fact.name;
                symbols.push(lsproto::SymbolInformation {
                    name,
                    kind,
                    location: document.location(fact.span),
                    container_name: path.rsplit('/').next().map(String::from),
                    ..Default::default()
                });
            }
        }
        symbols
    }

    pub(crate) fn references(
        &self,
        document: &Document,
        position: lsproto::Position,
        include_definitions: bool,
    ) -> lsproto::ReferencesResponse {
        let locations =
            self.occurrences_at(document, position).map_or_else(Vec::new, |(_, found)| {
                self.locations(&found, |fact| include_definitions || fact.role == Role::Use)
            });
        lsproto::ReferencesResponse { locations: Some(locations) }
    }

    pub(crate) fn highlights(
        &self,
        document: &Document,
        position: lsproto::Position,
    ) -> lsproto::DocumentHighlightResponse {
        if let Some(tags) = structure::tag_highlights(document, position) {
            return tags;
        }
        let highlights = self
            .index
            .name_at(&document.path, document.offset(position))
            .map_or_else(Vec::new, |(name, _)| self.index.occurrences(&name))
            .iter()
            .filter(|file| file.path == document.path)
            .flat_map(|file| &file.facts)
            .map(|fact| lsproto::DocumentHighlight {
                range: document.range(fact.span),
                ..Default::default()
            })
            .collect();
        lsproto::DocumentHighlightResponse { document_highlights: Some(highlights) }
    }

    pub(crate) fn hover(
        &self,
        document: &Document,
        position: lsproto::Position,
    ) -> Option<lsproto::Hover> {
        let Some((fact, occurrences)) = self.occurrences_at(document, position) else {
            return self.language_hover(document, position);
        };
        let mut value = String::new();
        let definitions = occurrences.iter().flat_map(|file| {
            file.facts
                .iter()
                .filter(|fact| fact.role == Role::Definition)
                .map(move |fact| (file, fact))
        });
        for (file, definition) in definitions.take(MAX_HOVER_DEFINITIONS) {
            let kind = FileKind::from_path(&file.path)?;
            let Some(source) = definition_source(&file.text, kind, definition.span) else {
                continue;
            };
            let name = file.path.rsplit('/').next().unwrap_or_default();
            let _ = write!(value, "{name}\n```scss\n{source}\n```\n");
        }
        if value.is_empty() {
            return self.language_hover(document, position);
        }
        Some(markdown_hover(value, document.range(fact.span)))
    }

    /// What a name of CSS, HTML or the framework means, or the CSS of a utility class.
    fn language_hover(
        &self,
        document: &Document,
        position: lsproto::Position,
    ) -> Option<lsproto::Hover> {
        let offset = document.offset(position);
        let (span, value) = match document.style_at(offset) {
            Some(style) => {
                let at = offset - style.start;
                let (span, key) = style_key(&style, at);
                (span.shifted(style.start), items::explain(&key))
            }
            None => self.markup_help(document, offset).unwrap_or_default(),
        };
        match value {
            Some(value) => Some(markdown_hover(value, document.range(span))),
            None => self.utility_hover(document, position),
        }
    }

    fn markup_help(&self, document: &Document, offset: u32) -> Option<(Span, Option<String>)> {
        let language = document.language?;
        let text = &*document.text;
        let tree = markup::parse(text, language);
        let is_angular = language == Language::Html && self.is_angular(document);
        if language == Language::Svelte
            && let Some(parts) = structure::svelte_block(text, offset)
            && let Some(part) = parts.iter().find(|part| part.touches(offset))
            // The script can have an object that looks like one.
            && !is_in_script(document, language, offset)
        {
            return Some((*part, vocabulary::explain_svelte_block(part.text(text))));
        }
        if is_angular && let Some(block) = angular_block(text, offset) {
            return Some((block, vocabulary::explain(block.text(text))));
        }
        Some(match tree.place(text, offset)? {
            Place::Tag(name) | Place::ClosingTag(name) => {
                let tag = name.text(text);
                let own = vocabulary::elements(language, is_angular)
                    .iter()
                    .find(|word| word.name == tag)
                    .map(vocabulary::Word::documentation);
                (name, own.or_else(|| items::explain(&format!("tag:{tag}"))))
            }
            Place::Attribute { element, name, .. } if !name.is_empty() => {
                let tag = tree.elements[element as usize].tag.text(text);
                let own = name.text(text);
                let block = vocabulary::block_attributes(language, tag)
                    .iter()
                    .find(|word| word.name == own)
                    .map(vocabulary::Word::documentation);
                let is_native = data::html().tag(tag).is_some();
                let event = own.strip_prefix('(').map(|own| own.trim_end_matches(')'));
                let event = event.map(|own| format!("on{}", own.split('.').next().unwrap_or(own)));
                let plain = match &event {
                    Some(event) => event,
                    None => own.trim_start_matches([':', '[']).trim_end_matches(']'),
                };
                let help = block
                    .or_else(|| {
                        is_native.then(|| items::explain(&format!("attribute:{tag}:{plain}")))?
                    })
                    // The properties and events of a component are TypeScript's to explain.
                    .or_else(|| {
                        let is_bound = own.starts_with([':', '@']);
                        let is_known = language != Language::Html || is_angular;
                        (is_known && (is_native || !is_bound))
                            .then(|| items::explain(&format!("directive:{own}")))?
                    });
                (name, help)
            }
            _ => return None,
        })
    }

    /// The CSS of a Tailwind class.
    fn utility_hover(
        &self,
        document: &Document,
        position: lsproto::Position,
    ) -> Option<lsproto::Hover> {
        let offset = document.offset(position) as usize;
        let is_end = |c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '`' | ';' | '{' | '}');
        let start = document.text[..offset].trim_end_matches(|c| !is_end(c)).len();
        let end = document.text[offset..].find(is_end).map_or(document.text.len(), |n| offset + n);
        let span = Span::new(start, end);
        // A class attribute, a string of a script, or `@apply`.
        let is_class = match document.kind {
            FileKind::Script => self
                .index
                .name_at(&document.path, offset as u32)
                .is_some_and(|(name, _)| name.kind == NameKind::Class),
            FileKind::Markup | FileKind::Style(_) => match document.style_at(offset as u32) {
                Some(style) => {
                    // A word that starts before the style is the tag.
                    let before = start
                        .checked_sub(style.start as usize)
                        .map_or("", |start| &style.source[..start]);
                    let statement =
                        before.rfind(['{', '}', ';']).map_or(before, |i| &before[i + 1..]);
                    statement.trim_start().starts_with("@apply")
                }
                None => web_syntax::html::parse(&document.text)
                    .class_values
                    .iter()
                    .any(|value| value.touches(offset as u32)),
            },
        };
        if !is_class || !self.uses_tailwind(&document.path) {
            return None;
        }
        let theme = self.index.defined_names(NameKind::CustomProperty, &document.path);
        let css = crate::tailwind::css_of(span.text(&document.text), &theme)?;
        Some(markdown_hover(format!("```css\n{css}```\n"), document.range(span)))
    }

    pub(crate) fn prepare_rename(
        &self,
        document: &Document,
        position: lsproto::Position,
    ) -> lsproto::PrepareRenameResponse {
        let offset = document.offset(position);
        if let Some(pair) = structure::renamed_tags(document, position)
            && let Some(name) = pair.into_iter().find(|name| name.touches(offset))
        {
            return lsproto::PrepareRenameResponse {
                prepare_rename_placeholder: Some(lsproto::PrepareRenamePlaceholder {
                    range: document.range(name),
                    placeholder: name.text(&document.text).to_string(),
                }),
                ..Default::default()
            };
        }
        let placeholder =
            self.index.name_at(&document.path, offset).filter(|(_, fact)| fact.exact).map(
                |(_, fact)| lsproto::PrepareRenamePlaceholder {
                    range: document.range(fact.span),
                    placeholder: fact.name.into(),
                },
            );
        lsproto::PrepareRenameResponse {
            prepare_rename_placeholder: placeholder,
            ..Default::default()
        }
    }

    pub(crate) fn rename(
        &self,
        document: &Document,
        position: lsproto::Position,
        new_name: &str,
    ) -> Result<lsproto::RenameResponse, Error> {
        if let Some(pair) = structure::renamed_tags(document, position) {
            let new_name = new_name.trim();
            let is_name = new_name.starts_with(|c: char| c.is_ascii_alphabetic())
                && new_name
                    .chars()
                    .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | ':'));
            if !is_name {
                return Err(failed(format!("'{new_name}' is not a valid name.")));
            }
            let edits = pair.map(|name| lsproto::TextEdit {
                range: document.range(name),
                new_text: new_name.to_string(),
            });
            let mut changes = OrderedMap::default();
            changes.insert(document.uri(), edits.to_vec());
            return Ok(lsproto::RenameResponse {
                workspace_edit: Some(lsproto::WorkspaceEdit {
                    changes: Some(changes),
                    ..Default::default()
                }),
            });
        }
        let Some((fact, occurrences)) = self.occurrences_at(document, position) else {
            return Err(failed("You cannot rename this element."));
        };
        let new_name = normalize_name(fact.kind, &fact.name, new_name)
            .ok_or_else(|| failed(format!("'{new_name}' is not a valid name.")))?;
        if let Some(file) = occurrences.iter().find(|file| file.facts.iter().any(|f| !f.exact)) {
            return Err(failed(format!(
                "'{}' is put together from parts in {} and cannot be renamed.",
                fact.name, file.path
            )));
        }
        let mut changes = OrderedMap::default();
        for file in &occurrences {
            let Some(target) = self.document_with_text(&file.path, Arc::clone(&file.text)) else {
                continue;
            };
            let edits = file
                .facts
                .iter()
                .map(|fact| {
                    let (span, text) = replacement(&target, fact, &new_name);
                    lsproto::TextEdit { range: target.range(span), new_text: text }
                })
                .collect();
            changes.insert(target.uri(), edits);
        }
        Ok(lsproto::RenameResponse {
            workspace_edit: Some(lsproto::WorkspaceEdit {
                changes: Some(changes),
                ..Default::default()
            }),
        })
    }

    pub(crate) fn symbols(&self, document: &Document) -> lsproto::DocumentSymbolResponse {
        let mut symbols = structure::element_symbols(document, self.is_angular(document));
        symbols.extend(document.styles().iter().flat_map(|style| outline(document, style)));
        lsproto::DocumentSymbolResponse { document_symbols: Some(symbols), ..Default::default() }
    }

    /// Whether the document rather than its script says what the name at the position is: it is a class or another name
    /// of the styles, or the name of an element.
    pub(crate) fn is_own_name(&self, document: &Document, position: lsproto::Position) -> bool {
        let offset = document.offset(position);
        let Some(language) = document.language else {
            return false;
        };
        !is_in_script(document, language, offset)
            && self.index.name_at(&document.path, offset).is_some_and(|(_, fact)| fact.exact)
    }

    #[expect(clippy::unused_self, reason = "Every feature is a method of the workspace.")]
    pub(crate) fn folding_ranges(&self, document: &Document) -> Vec<lsproto::FoldingRange> {
        let styles = document.styles();
        let styles = styles.iter().flat_map(|style| {
            style.sheet.nodes.iter().filter_map(|node| {
                let range = document.range(node.body?.shifted(style.start));
                // The line of the closing brace stays visible.
                (range.end.line > range.start.line + 1).then(|| lsproto::FoldingRange {
                    start_line: range.start.line,
                    end_line: range.end.line - 1,
                    ..Default::default()
                })
            })
        });
        structure::markup_folding(document).into_iter().chain(styles).collect()
    }
}

pub fn language_id(dialect: Dialect) -> &'static str {
    match dialect {
        Dialect::Css => "css",
        Dialect::Scss => "scss",
        Dialect::Less => "less",
    }
}

/// The name at an offset of the style, with the key of its description.
fn style_key(style: &Style, offset: u32) -> (Span, String) {
    let source = style.source;
    let is_word = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_');
    let start = source[..offset as usize].trim_end_matches(is_word).len();
    let rest = &source[offset as usize..];
    let end = offset as usize + rest.find(|c| !is_word(c)).unwrap_or(rest.len());
    let word = Span::new(start, end);
    let name = word.text(source);
    let before = &source[..start];
    let node = style.sheet.nodes.iter().rev().find(|node| {
        node.name.touches(offset)
            || node.kind == NodeKind::Declaration && node.value.touches(offset)
    });
    let key = match node {
        Some(node) if node.kind == NodeKind::Declaration => {
            let property = node.name.text(source);
            if node.name.touches(offset) {
                return (node.name, format!("property:{property}"));
            }
            let call = if source[end..].starts_with('(') { "()" } else { "" };
            format!("value:{property}:{name}{call}")
        }
        _ if before.ends_with('@') => {
            return (Span::new(start - 1, end), format!("at:{name}"));
        }
        _ if before.ends_with("::") => format!("element:{name}"),
        _ if before.ends_with(':') => {
            let call = if source[end..].starts_with('(') { "()" } else { "" };
            format!("class:{name}{call}")
        }
        Some(node) if node.kind == NodeKind::Rule && !before.ends_with(['.', '#', '$', '%']) => {
            format!("tag:{name}")
        }
        _ => String::from(":"),
    };
    (word, key)
}

/// The name of the control flow block at the offset, with its mark: `@if`.
fn angular_block(text: &str, offset: u32) -> Option<Span> {
    let is_letter = |c: char| c.is_ascii_lowercase();
    let before = &text[..offset as usize];
    let start = before.trim_end_matches(is_letter).strip_suffix('@')?.len();
    let rest = &text[offset as usize..];
    let end = offset as usize + rest.find(|c| !is_letter(c)).unwrap_or(rest.len());
    let block = Span::new(start, end);
    vocabulary::ANGULAR_BLOCKS.iter().any(|word| word.name == block.text(text)).then_some(block)
}

/// Rules, at-rules and definitions; ordinary declarations would drown them.
fn outline(document: &Document, style: &Style) -> Vec<lsproto::DocumentSymbol> {
    let nodes = &style.sheet.nodes;
    let mut children: Vec<Vec<lsproto::DocumentSymbol>> = vec![Vec::new(); nodes.len()];
    let mut roots = Vec::new();
    // Children come after their parents.
    for (i, node) in nodes.iter().enumerate().rev() {
        let mut own = std::mem::take(&mut children[i]);
        own.reverse();
        let name = node.name.text(style.source);
        let (name, kind) = match node.kind {
            NodeKind::Rule => (single_line(name), lsproto::SymbolKind::CLASS),
            NodeKind::AtRule if node.body.is_some() => (
                single_line(&format!("{name} {}", node.value.text(style.source))),
                match name {
                    "@mixin" | "@function" => lsproto::SymbolKind::FUNCTION,
                    _ => lsproto::SymbolKind::NAMESPACE,
                },
            ),
            NodeKind::Declaration
                if name.starts_with(['-', '$', '@']) && !node.value.is_empty() =>
            {
                (name.to_string(), lsproto::SymbolKind::VARIABLE)
            }
            _ => continue,
        };
        // Clients reject a symbol without a name.
        if name.is_empty() {
            continue;
        }
        let symbol = lsproto::DocumentSymbol {
            name,
            kind,
            range: document.range(node.range.shifted(style.start)),
            selection_range: document.range(node.name.shifted(style.start)),
            children: (!own.is_empty()).then_some(own),
            ..Default::default()
        };
        match node.parent {
            Some(parent) => children[parent as usize].push(symbol),
            None => roots.push(symbol),
        }
    }
    roots.reverse();
    roots
}

fn single_line(text: &str) -> String {
    text.split_ascii_whitespace().collect::<Vec<_>>().join(" ")
}

/// The new name in the form the index stores: with the sigil of a variable, without that of a class. None if it is
/// not a name.
fn normalize_name(kind: NameKind, old_name: &str, new_name: &str) -> Option<String> {
    let new_name = new_name.trim();
    let (prefix, name) = match kind {
        NameKind::Class => ("", new_name.strip_prefix('.').unwrap_or(new_name)),
        NameKind::Id => ("", new_name.strip_prefix('#').unwrap_or(new_name)),
        NameKind::Placeholder => ("", new_name.strip_prefix('%').unwrap_or(new_name)),
        NameKind::CustomProperty => ("--", new_name.strip_prefix("--").unwrap_or(new_name)),
        NameKind::Variable => {
            let sigil = &old_name[..1];
            (sigil, new_name.strip_prefix(sigil).unwrap_or(new_name))
        }
        NameKind::Mixin | NameKind::Function | NameKind::Keyframes => ("", new_name),
    };
    let valid = !name.is_empty()
        && !name.starts_with(|c: char| c.is_ascii_digit())
        && name.chars().all(|c| c.is_alphanumeric() || matches!(c, '-' | '_') || !c.is_ascii());
    valid.then(|| format!("{prefix}{name}"))
}

/// The edit that renames one occurrence. A name with a dash is not a JavaScript identifier, so a script that uses the
/// name as one gets a string: `styles.a` -> `styles["a-b"]`.
fn replacement(document: &Document, fact: &Fact, new_name: &str) -> (Span, String) {
    let text = &document.text;
    let is_key = |fact: &Fact| {
        text[..fact.span.start as usize].trim_end().ends_with(['{', ','])
            && text[fact.span.end as usize..].trim_start().starts_with(':')
    };
    // `:class="{ active: isActive }"`
    if document.kind == FileKind::Markup && new_name.contains('-') && is_key(fact) {
        return (fact.span, format!("'{new_name}'"));
    }
    if document.kind != FileKind::Script || !new_name.contains('-') {
        return (fact.span, new_name.to_string());
    }
    let before = text[..fact.span.start as usize].trim_end();
    if fact.import.is_some() && before.ends_with('.') {
        let dot = before.len() - 1;
        // `styles?.a` -> `styles?.["a-b"]`
        let start = if before.ends_with("?.") { before.len() } else { dot };
        return (Span::new(start, fact.span.end as usize), format!("[\"{new_name}\"]"));
    }
    if is_key(fact) {
        return (fact.span, format!("\"{new_name}\""));
    }
    (fact.span, new_name.to_string())
}
