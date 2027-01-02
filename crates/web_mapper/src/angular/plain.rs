//! The names and raw values of a tag, for what looks at a template that is still being written.

use crate::code::Span;

const BLOCKS: [&str; 13] = [
    "if",
    "else if",
    "else",
    "for",
    "empty",
    "switch",
    "case",
    "default",
    "defer",
    "placeholder",
    "loading",
    "error",
    "let",
];

pub struct Parser<'a> {
    pub source: &'a str,
    pub pos: usize,
}

impl<'a> Parser<'a> {
    fn rest(&self) -> &'a str {
        &self.source[self.pos..]
    }

    fn skip_whitespace(&mut self) {
        self.pos += self.rest().len() - self.rest().trim_start().len();
    }

    pub fn attributes(&mut self, result: &mut Vec<(Span, Option<Span>)>) -> bool {
        loop {
            self.skip_whitespace();
            let rest = self.rest();
            if rest.starts_with("/>") {
                self.pos += 2;
                return true;
            }
            if rest.starts_with('>') {
                self.pos += 1;
                return false;
            }
            if rest.is_empty() || rest.starts_with('<') {
                return false;
            }
            let length = rest
                .find(|c: char| c.is_whitespace() || matches!(c, '=' | '>' | '<'))
                .unwrap_or(rest.len());
            let is_closing = rest[..length].ends_with('/') && rest[length..].starts_with('>');
            let length = length - usize::from(is_closing);
            if length == 0 {
                self.pos += 1;
                continue;
            }
            let name = Span::new(self.pos, self.pos + length);
            self.pos += length;
            let after_name = self.pos;
            self.skip_whitespace();
            if !self.rest().starts_with('=') {
                self.pos = after_name;
                result.push((name, None));
                continue;
            }
            self.pos += 1;
            self.skip_whitespace();
            let rest = self.rest();
            let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\''));
            let value = if let Some(quote) = quote {
                let start = self.pos + 1;
                let end = rest[1..].find(quote).map_or(self.source.len(), |n| start + n);
                self.pos = (end + 1).min(self.source.len());
                Span::new(start, end)
            } else {
                let length =
                    rest.find(|c: char| c.is_whitespace() || c == '>').unwrap_or(rest.len());
                let is_closing = rest[..length].ends_with('/') && rest[length..].starts_with('>');
                let length = length - usize::from(is_closing);
                let start = self.pos;
                self.pos += length;
                Span::new(start, self.pos)
            };
            result.push((name, Some(value)));
        }
    }
}

/// The name of the block that the text after `@` starts.
pub fn block_name(text: &str) -> Option<&'static str> {
    // Longer names first: `else if` starts with `else`.
    BLOCKS.iter().copied().find(|name| {
        text.strip_prefix(name).is_some_and(|rest| !rest.starts_with(|c: char| c.is_alphanumeric()))
    })
}

pub fn is_tag_end(c: char) -> bool {
    c.is_whitespace() || matches!(c, '>' | '/' | '<')
}
