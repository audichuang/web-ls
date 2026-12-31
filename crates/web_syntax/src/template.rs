//! Whether two texts are the same Angular template.
//!
//! A formatter that knows less of the syntax than Angular can lose or join words. What it wrote is compared with the
//! source: only whitespace can differ, and only where it has no effect on the page.

use std::borrow::Cow;

use crate::html::{Attribute, find, find_closing_tag, parse_attributes};
use crate::markup::is_void;

/// Elements that start on a line of their own, or show nothing: whitespace on either side of their tags is not shown.
const BLOCKS: &str = " address article aside base blockquote body caption center col colgroup dd details dialog dir div \
    dl dt fieldset figcaption figure footer form h1 h2 h3 h4 h5 h6 head header hgroup hr html legend li link listing \
    main menu meta nav ol optgroup option p plaintext pre script search section style summary table tbody td tfoot th \
    thead title tr ul xmp ";
/// Elements in the line whose content is a block.
const INLINE_BLOCKS: &str = " audio button meter progress select svg video ";
/// SVG elements with text. The others show no whitespace.
const SVG_TEXT: &str = " a desc foreignObject text textPath title tspan ";

fn is_in(list: &str, name: &str) -> bool {
    list.split_ascii_whitespace().any(|known| known == name)
}

/// Whether whitespace next to a token is shown.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Inline,
    Block,
}

enum Token<'a> {
    /// Whitespace between others.
    Space,
    /// Whitespace that counts as it is written.
    Exact(&'a str),
    Other {
        text: Cow<'a, str>,
        before: Side,
        after: Side,
    },
}

enum Open<'a> {
    Element {
        name: &'a str,
        is_exact: bool,
        /// Outside and inside of its tags.
        sides: (Side, Side),
    },
    /// `@name (parameters) {`
    Block,
    /// A message with cases: `{count, plural, =1 {one}}`.
    Cases,
    /// The text of one.
    Case,
}

struct Scanner<'a> {
    source: &'a str,
    pos: usize,
    tokens: Vec<Token<'a>>,
    open: Vec<Open<'a>>,
    /// In `<!-- i18n -->`.
    is_message: bool,
}

/// Whether formatting `before` as `after` keeps its meaning.
pub fn is_same(before: &str, after: &str) -> bool {
    // Nothing that the scanner skips can be lost. Formatters add quotes and the slash of `<br />`, and leave out the
    // last semicolon of an expression.
    let characters = |text: &'_ str| {
        text.chars()
            .filter(|c| !c.is_ascii_whitespace() && !matches!(c, '"' | '\'' | '/' | ';'))
            .collect::<String>()
    };
    characters(before) == characters(after) && meaning(before) == meaning(after)
}

fn meaning(source: &str) -> Vec<Cow<'_, str>> {
    let mut scanner =
        Scanner { source, pos: 0, tokens: Vec::new(), open: Vec::new(), is_message: false };
    scanner.scan();
    let tokens = scanner.tokens;
    let side = |token: Option<&Token>, is_before: bool| match token {
        Some(Token::Other { before, after, .. }) => {
            if is_before {
                *before
            } else {
                *after
            }
        }
        _ => Side::Inline,
    };
    let mut result = Vec::with_capacity(tokens.len());
    for (i, token) in tokens.iter().enumerate() {
        match token {
            Token::Other { text, .. } => result.push(text.clone()),
            Token::Exact(text) => result.push(Cow::Borrowed(*text)),
            Token::Space => {
                let previous = i.checked_sub(1).and_then(|i| tokens.get(i));
                let is_shown = side(previous, false) == Side::Inline
                    && side(tokens.get(i + 1), true) == Side::Inline;
                if is_shown {
                    result.push(Cow::Borrowed(" "));
                }
            }
        }
    }
    result
}

impl<'a> Scanner<'a> {
    fn rest(&self) -> &'a str {
        &self.source[self.pos..]
    }

    fn inline(&mut self, text: impl Into<Cow<'a, str>>) {
        self.tokens.push(Token::Other {
            text: text.into(),
            before: Side::Inline,
            after: Side::Inline,
        });
    }

    /// The text up to `end`, which is then the position.
    fn take(&mut self, end: usize) -> &'a str {
        let text = &self.source[self.pos..end];
        self.pos = end;
        text
    }

    /// Whether whitespace is a part of what is shown, or of a message that translations are found by.
    fn is_exact(&self) -> bool {
        self.is_message
            || self.open.iter().any(|open| {
                // The text of a case is in a message, wherever the cases are.
                matches!(open, Open::Case | Open::Element { is_exact: true, .. })
            })
    }

    fn scan(&mut self) {
        while self.pos < self.source.len() {
            let rest = self.rest();
            let length = rest.len() - rest.trim_ascii_start().len();
            if length > 0 {
                let is_exact = self.is_exact();
                let text = self.take(self.pos + length);
                self.tokens.push(if is_exact { Token::Exact(text) } else { Token::Space });
            } else if rest.starts_with("<!--") {
                let end =
                    find(self.source, self.pos + 4, "-->").map_or(self.source.len(), |n| n + 3);
                let text = self.take(end);
                let content = text[4..].trim_ascii_start();
                self.is_message =
                    content.starts_with("i18n") || self.is_message && !content.starts_with("/i18n");
                self.inline(text);
            } else if rest.starts_with("</") {
                self.closing_tag();
            } else if rest.starts_with('<')
                && rest[1..].starts_with(|c: char| c.is_ascii_alphabetic())
            {
                self.opening_tag();
            } else if rest.starts_with('{') && matches!(self.open.last(), Some(Open::Cases)) {
                // Before interpolations: `=1 {{{ count }} users}`.
                self.open.push(Open::Case);
                let text = self.take(self.pos + 1);
                self.inline(text);
            } else if rest.starts_with("{{") {
                self.interpolation();
            } else if rest.starts_with('@')
                && rest[1..].starts_with(|c: char| c.is_ascii_alphabetic())
            {
                self.block();
            } else if rest.starts_with('{') {
                self.open.push(Open::Cases);
                let text = self.take(self.pos + 1);
                self.inline(text);
            } else if rest.starts_with('}') {
                let opened =
                    self.open.iter().rposition(|open| !matches!(open, Open::Element { .. }));
                if let Some(depth) = opened {
                    self.open.truncate(depth);
                }
                let text = self.take(self.pos + 1);
                self.inline(text);
            } else {
                let first = rest.chars().next().map_or(1, char::len_utf8);
                let length = rest[first..]
                    .find(|c: char| c.is_ascii_whitespace() || matches!(c, '<' | '{' | '}' | '@'))
                    .map_or(rest.len(), |n| n + first);
                let text = self.take(self.pos + length);
                self.inline(text);
            }
        }
    }

    fn interpolation(&mut self) {
        let start = self.pos + 2;
        let end = expression_end(self.source, start, |rest| rest.starts_with("}}"));
        let is_exact = self.is_exact();
        let text = self.take((end + 2).min(self.source.len()));
        if is_exact {
            self.inline(text);
        } else {
            self.inline(format!("{{{{{}}}}}", expression(&self.source[start..end])));
        }
    }

    /// `@name (parameters) {` or `@let name = expression;`
    fn block(&mut self) {
        let rest = self.rest();
        let length = rest[1..]
            .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .map_or(rest.len(), |n| n + 1);
        let name = self.take(self.pos + length);
        let start = self.pos;
        let mut depth = 0_i32;
        // Up to the brace, or the end of one that has none.
        let end = expression_end(self.source, start, |rest| {
            match rest.as_bytes()[0] {
                b'(' => depth += 1,
                b')' => depth -= 1,
                b';' => return depth <= 0,
                b'{' | b'}' | b'<' | b'@' if name != "@let" => return depth <= 0,
                _ => {}
            }
            false
        });
        let is_block = self.source[end..].starts_with('{');
        if !is_block && !self.source[end..].starts_with(';') {
            // Text, or a block that is still being written.
            self.inline(name);
            return;
        }
        if is_block {
            self.open.push(Open::Block);
        }
        let text = self.take(end + 1);
        self.inline(format!("{name} {}", expression(text)));
    }

    /// What whitespace is outside and inside of the element's tags.
    fn sides(&self, name: &str) -> (Side, Side) {
        let svg = self.open.iter().rev().find_map(|open| match open {
            Open::Element { name: "foreignObject", .. } => Some(false),
            Open::Element { name: "svg", .. } => Some(true),
            _ => None,
        });
        if svg == Some(true) {
            let side = if is_in(SVG_TEXT, name) { Side::Inline } else { Side::Block };
            return (side, side);
        }
        if is_in(BLOCKS, name) {
            (Side::Block, Side::Block)
        } else if is_in(INLINE_BLOCKS, name) {
            (Side::Inline, Side::Block)
        } else {
            (Side::Inline, Side::Inline)
        }
    }

    fn opening_tag(&mut self) {
        let source = self.source;
        let start = self.pos + 1;
        let length = source[start..]
            .find(|c: char| c.is_ascii_whitespace() || matches!(c, '>' | '/' | '<'))
            .unwrap_or(source.len() - start);
        let name = &source[start..start + length];
        let (attributes, end, is_self_closing) = parse_attributes(source, start + length);
        self.pos = end;
        let is_empty = is_void(name);
        let mut text = format!("<{name}");
        for attribute in &attributes {
            text.push('\n');
            text.push_str(attribute.name.text(source));
            if let Some(value) = attribute_value(source, attribute) {
                text.push('=');
                text.push_str(&value);
            }
        }
        text.push_str(if is_self_closing && !is_empty { "/>" } else { ">" });
        let shown = Shown::of(source, &attributes);
        let sides = if shown.is_inline { (Side::Inline, Side::Inline) } else { self.sides(name) };
        self.tokens.push(Token::Other { text: text.into(), before: sides.0, after: sides.1 });
        if is_self_closing || is_empty {
            return;
        }
        if matches!(name, "script" | "style" | "textarea") {
            let close = find_closing_tag(source, end, name);
            let content = self.take(close);
            if name == "textarea" {
                self.inline(content);
            } else {
                self.inline(expression(content));
            }
        }
        let has = |wanted: &str| attributes.iter().any(|own| own.name.text(source) == wanted);
        let is_exact = matches!(name, "pre" | "listing")
            || ["i18n", "ngNonBindable", "ngPreserveWhitespaces"].into_iter().any(has)
            || shown.is_exact;
        self.open.push(Open::Element { name, is_exact, sides });
    }

    fn closing_tag(&mut self) {
        let end = find(self.source, self.pos, ">").map_or(self.source.len(), |n| n + 1);
        let text = self.take(end);
        let name = text[2..].trim_end_matches('>').trim_ascii();
        let opened = self
            .open
            .iter()
            .rposition(|open| matches!(open, Open::Element { name: own, .. } if *own == name));
        let own = opened.and_then(|depth| match self.open[depth] {
            Open::Element { sides, .. } => Some(sides),
            _ => None,
        });
        if let Some(depth) = opened {
            self.open.truncate(depth);
        }
        let (outside, inside) = own.unwrap_or_else(|| self.sides(name));
        let text = format!("</{name}>").into();
        self.tokens.push(Token::Other { text, before: inside, after: outside });
    }
}

/// What a template says itself about how an element is shown. What its stylesheet says is not known.
#[derive(Default)]
struct Shown {
    is_inline: bool,
    is_exact: bool,
}

impl Shown {
    fn of(source: &str, attributes: &[Attribute]) -> Shown {
        let mut result = Shown::default();
        for attribute in attributes {
            let name = attribute.name.text(source).trim_matches(['[', ']']);
            let value = attribute.value.map_or("", |value| value.text(source));
            if matches!(name, "class" | "className" | "ngClass") {
                let is_separator = |c: char| {
                    c.is_ascii_whitespace() || matches!(c, '"' | '\'' | '`' | '{' | '}' | ',')
                };
                value.split(is_separator).for_each(|class| result.class(class));
            } else if let Some(class) = name.strip_prefix("class.") {
                result.class(class);
            } else if matches!(name, "style" | "ngStyle") {
                let value = value.trim_ascii().trim_matches(['{', '}']);
                for declaration in value.split([';', ',']) {
                    if let Some((property, value)) = declaration.split_once(':') {
                        result.style(property, value);
                    }
                }
            } else if let Some(property) = name.strip_prefix("style.") {
                result.style(property, value);
            }
        }
        result
    }

    /// `d-inline`, `d-md-inline-block`, `md:inline-flex`, `whitespace-pre-line`, `[white-space:pre]`
    fn class(&mut self, class: &str) {
        let (variants, name) = class.rsplit_once(':').unwrap_or(("", class));
        if let Some(property) = variants.rsplit(':').next().and_then(|own| own.strip_prefix('[')) {
            self.style(property, name.trim_end_matches(']'));
            return;
        }
        self.is_inline |= name.starts_with("inline")
            || matches!(name, "contents" | "d-contents")
            || name.starts_with("d-") && name.contains("inline");
        self.is_exact |= name.starts_with("whitespace-pre") || name == "whitespace-break-spaces";
    }

    /// The value can be an expression, which can be anything.
    fn style(&mut self, property: &str, value: &str) {
        let is_quote = |c: char| c.is_ascii_whitespace() || matches!(c, '"' | '\'' | '`');
        let value = value.trim_matches(is_quote).trim_end_matches("!important").trim_ascii_end();
        match property.trim_matches(is_quote) {
            "display" => {
                self.is_inline |=
                    !matches!(value, "block" | "flex" | "grid" | "none" | "table" | "flow-root");
            }
            "white-space" | "whiteSpace" => self.is_exact |= !matches!(value, "normal" | "nowrap"),
            _ => {}
        }
    }
}

fn attribute_value<'a>(source: &'a str, attribute: &Attribute) -> Option<Cow<'a, str>> {
    let value = attribute.value.or(attribute.braces)?.text(source);
    let name = attribute.name.text(source);
    let is_expression = name.starts_with(['[', '(', '*'])
        || ["bind-", "on-", "bindon-"].iter().any(|prefix| name.starts_with(prefix));
    Some(if is_expression || name == "style" {
        expression(value).into()
    } else if name == "class" && !value.contains("{{") {
        value.split_ascii_whitespace().collect::<Vec<_>>().join(" ").into()
    } else {
        value.into()
    })
}

/// Where the first text that `is_end` accepts starts, outside of strings.
fn expression_end(source: &str, start: usize, mut is_end: impl FnMut(&str) -> bool) -> usize {
    let mut pos = start;
    while let Some(c) = source[pos..].chars().next() {
        if is_end(&source[pos..]) {
            return pos;
        }
        pos = if matches!(c, '"' | '\'' | '`') {
            string_end(source, pos)
        } else {
            pos + c.len_utf8()
        };
    }
    source.len()
}

/// The offset after the string that starts at `pos`.
fn string_end(source: &str, pos: usize) -> usize {
    let bytes = source.as_bytes();
    let mut end = pos + 1;
    while let Some(&b) = bytes.get(end) {
        if b == bytes[pos] {
            return end + 1;
        }
        end += if b == b'\\' { 2 } else { 1 };
    }
    source.len()
}

/// The expression without the whitespace that separates nothing. Strings are kept as they are.
fn expression(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut pos = 0;
    let is_word = |c: char| c.is_alphanumeric() || matches!(c, '_' | '$' | '"' | '\'' | '`');
    let is_bracket = |c: char| matches!(c, '(' | ')' | '[' | ']' | '{' | '}' | ',' | ';' | ':');
    while let Some(c) = text[pos..].chars().next() {
        if c.is_ascii_whitespace() {
            let rest = text[pos..].trim_ascii_start();
            pos = text.len() - rest.len();
            // Between two words, or two operators.
            let is_needed =
                |a: char, b: char| !is_bracket(a) && !is_bracket(b) && is_word(a) == is_word(b);
            if let (Some(a), Some(b)) = (result.chars().next_back(), rest.chars().next())
                && is_needed(a, b)
            {
                result.push(' ');
            }
            continue;
        }
        // One at the end separates nothing.
        if c == ';'
            && matches!(text[pos + 1..].trim_ascii_start().as_bytes().first(), None | Some(b')'))
        {
            pos += 1;
            continue;
        }
        let end =
            if matches!(c, '"' | '\'' | '`') { string_end(text, pos) } else { pos + c.len_utf8() };
        result.push_str(&text[pos..end.min(text.len())]);
        pos = end.min(text.len());
    }
    result
}
