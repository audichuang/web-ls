//! What is wrong in a stylesheet: missing punctuation, and the words that only a list of all names can judge.

use super::{Dialect, NodeKind, Parser, Stylesheet, SyntaxError, Token, TokenKind};
use crate::Span;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WordKind {
    /// The name of a declaration in a rule.
    Property,
    /// With the `@`.
    AtRule,
    /// Without the colons.
    PseudoClass,
    PseudoElement,
    /// The letters after a number.
    Unit,
    /// `#` and what follows it in a value.
    Color,
    /// The only word of a value; `property` names what it is for.
    Keyword {
        property: Span,
    },
    /// The selector of a rule without anything in it.
    EmptyRule,
}

#[derive(Clone, Copy, Debug)]
pub struct Word {
    pub kind: WordKind,
    pub span: Span,
}

#[derive(Debug)]
pub struct Checked {
    pub errors: Vec<SyntaxError>,
    pub words: Vec<Word>,
}

/// Checks a stylesheet, or the declarations of a `style` attribute.
pub fn check(source: &str, dialect: Dialect, is_attribute: bool) -> Checked {
    let mut parser = Parser::new(source, dialect);
    parser.words = Some(Vec::new());
    parser.run();
    let mut words = parser.words.unwrap_or_default();
    let Stylesheet { nodes, errors, .. } = parser.sheet;
    for (i, node) in nodes.iter().enumerate() {
        let name = node.name.text(source);
        match node.kind {
            NodeKind::Declaration => {
                let is_property = match node.parent {
                    None => is_attribute,
                    Some(parent) => {
                        let parent = &nodes[parent as usize];
                        parent.kind == NodeKind::Rule && has_properties(parent.name.text(source))
                    }
                };
                if is_property
                    && source[node.name.end as usize..].trim_start().starts_with(':')
                    && name.starts_with(|c: char| c.is_ascii_alphabetic())
                    && name.bytes().all(|b| b.is_ascii_alphabetic() || b == b'-')
                {
                    words.push(Word { kind: WordKind::Property, span: node.name });
                }
            }
            NodeKind::Rule => {
                // Children follow their parent. A comment says why there is nothing.
                let is_step = node.parent.is_some_and(|parent| {
                    nodes[parent as usize].name.text(source).ends_with("keyframes")
                });
                let is_empty = !is_step
                    && nodes.get(i + 1).is_none_or(|next| next.parent != Some(i as u32))
                    && node.body.is_some_and(|body| body.text(source).trim().is_empty());
                if is_empty && !name.is_empty() && has_properties(name) {
                    words.push(Word { kind: WordKind::EmptyRule, span: node.name });
                }
            }
            NodeKind::AtRule => {}
        }
    }
    Checked { errors, words }
}

/// Whether the names in the rule are properties of CSS. `font: { family: x }`, the maps of Less, and `:export {}` of
/// CSS Modules have names of their own.
fn has_properties(selector: &str) -> bool {
    !selector.contains(": ")
        && !selector.ends_with(':')
        && !matches!(selector, ":export" | ":import")
        && !selector.starts_with(":import(")
}

impl Parser<'_> {
    fn error(&mut self, span: Span, message: &'static str) {
        self.sheet.errors.push(SyntaxError { span, message });
    }

    fn word(&mut self, kind: WordKind, span: Span) {
        if let Some(words) = &mut self.words {
            words.push(Word { kind, span });
        }
    }

    fn text(&self, i: usize) -> &str {
        self.tokens[i].span.text(self.source)
    }

    fn breaks_line(&self, i: usize) -> bool {
        let between = Span { start: self.tokens[i - 1].span.end, end: self.tokens[i].span.start };
        between.text(self.source).contains(['\n', '\r'])
    }

    pub(super) fn check_statement(&mut self, start: usize, end: usize, opens: bool) {
        if start == end {
            self.error(self.tokens[start].span, "Selector expected.");
            return;
        }
        let first = self.tokens[start];
        let second = self.tokens[..end].get(start + 1).copied();
        if self.dialect == Dialect::Css
            && first.is(b'/')
            && second.is_some_and(|token| token.is(b'/') && token.follows(first))
        {
            let span = Span { start: first.span.start, end: first.span.end + 1 };
            self.error(span, "CSS has no '//' comments. Use '/* */'.");
            return;
        }
        let is_less_variable =
            self.dialect == Dialect::Less && second.is_some_and(|token| token.is(b':'));
        if first.kind == TokenKind::At {
            if !is_less_variable {
                self.check_at_rule(start, end, opens);
            }
            return;
        }
        if opens {
            let is_nested_property =
                first.kind == TokenKind::Ident && end > start + 1 && self.tokens[end - 1].is(b':');
            if self.open.last().is_some_and(|block| block.keyframes) {
                for i in start..end {
                    if self.tokens[i].kind == TokenKind::Number && !self.text(i).ends_with('%') {
                        self.error(self.tokens[i].span, "Percentage expected.");
                    }
                }
            } else if !is_nested_property && !is_less_variable && !self.lacks_semicolon(start, end)
            {
                self.check_selector(start, end);
            }
            return;
        }
        if let Some(colon) = (start..end).find(|&i| self.tokens[i].is(b':')) {
            self.check_declaration(start, colon, end);
        }
    }

    /// Finds a declaration without a semicolon before a nested rule: it reads as a part of the selector.
    fn lacks_semicolon(&mut self, start: usize, end: usize) -> bool {
        // No space follows the colon of a pseudo-class.
        if self.open.is_empty()
            || end < start + 4
            || self.tokens[start].kind != TokenKind::Ident
            || !self.tokens[start + 1].is(b':')
            || self.tokens[start + 2].follows(self.tokens[start + 1])
        {
            return false;
        }
        let next = (start + 3..end).find(|&i| self.breaks_line(i));
        if let Some(i) = next
            && !self.tokens[i - 1].is(b',')
            && !self.tokens[start..i].iter().any(|token| token.is(b'('))
        {
            self.error(self.tokens[i - 1].span, "';' expected.");
            return true;
        }
        false
    }

    /// Reports brackets that are not closed, or that close nothing.
    fn check_brackets(&mut self, start: usize, end: usize) {
        // Less passes blocks as arguments, which end the statement for this parser.
        if self.dialect == Dialect::Less {
            return;
        }
        let mut open: Vec<Token> = Vec::new();
        for i in start..end {
            let token = self.tokens[i];
            match token.kind {
                TokenKind::Delim(b'(' | b'[') => open.push(token),
                TokenKind::Delim(b')' | b']') if open.pop().is_none() => {
                    let message =
                        if token.is(b')') { "Unexpected ')'." } else { "Unexpected ']'." };
                    self.error(token.span, message);
                }
                _ => {}
            }
        }
        if let Some(open) = open.first() {
            let message = if open.is(b'(') { "')' expected." } else { "']' expected." };
            self.error(open.span, message);
        }
    }

    fn check_selector(&mut self, start: usize, end: usize) {
        self.check_brackets(start, end);
        let mut brackets = 0_u32;
        for i in start..end {
            let token = self.tokens[i];
            let next = self.tokens[..end].get(i + 1).copied();
            match token.kind {
                TokenKind::Delim(b'[') => brackets += 1,
                TokenKind::Delim(b']') => brackets = brackets.saturating_sub(1),
                _ if brackets > 0 => {}
                TokenKind::Delim(b',') if self.dialect == Dialect::Css => {
                    if i == start || next.is_none_or(|next| next.is(b',')) {
                        self.error(token.span, "Selector expected.");
                    }
                }
                TokenKind::Delim(b'.' | b'#')
                    if next.is_none_or(|next| {
                        !next.follows(token)
                            || !matches!(next.kind, TokenKind::Ident | TokenKind::Interpolation)
                    }) =>
                {
                    self.error(token.span, "Name expected.");
                }
                TokenKind::Delim(b':') => {
                    let Some(next) = next.filter(|next| next.follows(token)) else {
                        continue;
                    };
                    let is_second = i > start
                        && self.tokens[i - 1].is(b':')
                        && token.follows(self.tokens[i - 1]);
                    if next.kind == TokenKind::Ident && !self.is_partial(i + 1, end) {
                        let kind =
                            if is_second { WordKind::PseudoElement } else { WordKind::PseudoClass };
                        self.word(kind, next.span);
                    }
                }
                _ => {}
            }
        }
    }

    /// Finds what is missing in `name: value`.
    fn check_declaration(&mut self, start: usize, colon: usize, end: usize) {
        let first = self.tokens[start];
        if start == colon {
            self.error(first.span, "Property expected.");
            return;
        }
        // Custom properties take any value. What starts with a sign is a mixin call of Less or a hack.
        if !matches!(first.kind, TokenKind::Ident | TokenKind::Variable) {
            return;
        }
        let property = self.span_of(start, colon);
        let name = property.text(self.source);
        if name.starts_with("--") {
            return;
        }
        // `U+0025-00FF`
        let takes_code_points = (colon + 1..end - 1)
            .any(|i| self.text(i).eq_ignore_ascii_case("u") && self.tokens[i + 1].is(b'+'));
        if self.tokens[start + 1].kind == TokenKind::Ident && !self.tokens[start + 1].follows(first)
        {
            self.error(first.span, "':' expected.");
            return;
        }
        if colon + 1 == end || self.tokens[colon + 1].is(b':') {
            self.error(self.span_of(start, colon + 1), "Value expected.");
            return;
        }
        self.check_brackets(colon + 1, end);
        let mut depth = 0_u32;
        for i in colon + 1..end {
            let token = self.tokens[i];
            let previous = self.tokens[i - 1];
            let next = self.tokens[..end].get(i + 1).copied();
            match token.kind {
                TokenKind::Delim(b'(' | b'[') => depth += 1,
                TokenKind::Delim(b')' | b']') => depth = depth.saturating_sub(1),
                TokenKind::Delim(b'!') => {
                    let is_known = next.is_some_and(|next| {
                        let flag = next.span.text(self.source);
                        ["important", "default", "global", "ie"]
                            .iter()
                            .any(|known| flag.eq_ignore_ascii_case(known))
                            || next.kind != TokenKind::Ident
                    });
                    if !is_known {
                        self.error(next.unwrap_or(token).span, "'important' expected.");
                    }
                }
                // A second `name:`. Old filters have `progid:` in their values.
                TokenKind::Ident | TokenKind::Variable
                    if depth == 0
                        && i > colon + 1
                        && !token.follows(previous)
                        && next.is_some_and(|next| next.is(b':'))
                        && !self.text(i).eq_ignore_ascii_case("progid") =>
                {
                    self.error(previous.span, "';' expected.");
                }
                TokenKind::Number if !takes_code_points && !previous.is(b'.') => {
                    self.check_number(i, end);
                }
                TokenKind::Hash => {
                    let is_reference = depth > 0
                        && previous.is(b'(')
                        && i > 1
                        && self.text(i - 2).eq_ignore_ascii_case("url");
                    // `#namespace.mixin()` of Less
                    let is_lookup =
                        next.is_some_and(|next| next.is(b'.') || next.is(b'(') || next.is(b'['));
                    if !is_reference && !is_lookup && !self.is_partial(i, end) {
                        self.word(WordKind::Color, token.span);
                    }
                }
                _ => {}
            }
        }
        let only = self.tokens[colon + 1];
        let is_important = |i: usize| self.tokens[i].is(b'!');
        if only.kind == TokenKind::Ident && (end == colon + 2 || is_important(colon + 2)) {
            self.word(WordKind::Keyword { property }, only.span);
        }
    }

    fn check_number(&mut self, i: usize, end: usize) {
        let token = self.tokens[i];
        let previous = self.tokens[i - 1];
        // `a#{$b}2x`, `\32x`
        let is_part = token.follows(previous) && !matches!(previous.kind, TokenKind::Delim(_));
        if is_part || self.is_partial(i, end) {
            return;
        }
        let text = self.text(i);
        let digits = text.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.');
        if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_alphabetic()) {
            let start = token.span.end - digits.len() as u32;
            self.word(WordKind::Unit, Span { start, end: token.span.end });
        }
    }

    fn check_at_rule(&mut self, start: usize, end: usize, opens: bool) {
        let name = self.tokens[start].span;
        let keyword = name.text(self.source).to_ascii_lowercase();
        let has_prelude = end > start + 1;
        // The variables of Less look the same: `@detached();`
        if (self.dialect != Dialect::Less || opens) && !self.is_partial(start, end) {
            self.word(WordKind::AtRule, name);
        }
        self.check_brackets(start + 1, end);
        let missing = match keyword.as_str() {
            "@media" | "@supports" | "@if" | "@while" => "Condition expected.",
            "@import" | "@use" | "@forward" => "Path expected.",
            "@keyframes" | "@mixin" | "@function" | "@include" | "@property" | "@counter-style" => {
                "Name expected."
            }
            "@extend" => "Selector expected.",
            "@return" => "Value expected.",
            "@each" | "@for" => "Variable expected.",
            _ => "",
        };
        if !has_prelude {
            if !missing.is_empty() {
                self.error(name, missing);
            }
            return;
        }
        let has = |words: &[&str]| (start + 1..end).any(|i| words.contains(&self.text(i)));
        match keyword.as_str() {
            "@each" if !has(&["in"]) => self.error(name, "'in' expected."),
            "@for" if !has(&["from"]) => self.error(name, "'from' expected."),
            "@for" if !has(&["to", "through"]) => self.error(name, "'to' or 'through' expected."),
            "@function" if self.dialect == Dialect::Scss && !has(&["("]) => {
                self.error(self.tokens[end - 1].span, "'(' expected.");
            }
            "@import" | "@use" | "@forward" | "@charset" | "@namespace" if opens => {
                let last = (start + 2..end).find(|&i| self.breaks_line(i)).unwrap_or(start + 2) - 1;
                self.error(self.tokens[last].span, "';' expected.");
            }
            "@include" | "@extend" | "@apply" => {
                let mut depth = 0_u32;
                for i in start + 1..end {
                    match self.tokens[i].kind {
                        TokenKind::Delim(b'(') => depth += 1,
                        TokenKind::Delim(b')') => depth = depth.saturating_sub(1),
                        TokenKind::Ident
                            if depth == 0
                                && i > start + 1
                                && self.breaks_line(i)
                                && self.tokens[..end].get(i + 1).is_some_and(|t| t.is(b':')) =>
                        {
                            self.error(self.tokens[i - 1].span, "';' expected.");
                            return;
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
}
