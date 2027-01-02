//! Where a template can name a pipe, also one that is still being written.

use web_syntax::script::{angular_pattern_end, is_after_value};

use super::{Parser, block_name, is_tag_end, is_word};

/// Whether the `|` at `bar` in a template is in an expression, so that the name of a pipe belongs after it.
///
/// That can be in a handler or in `track`, too, where Angular has no pipes and says so. The template is read by the rules
/// of Angular's lexer and only up to there: what follows an unfinished expression says nothing about it.
pub fn is_before_pipe_name(source: &str, bar: usize) -> bool {
    let mut scanner = Scanner { source, bar, pos: 0 };
    while scanner.pos <= bar {
        if scanner.text() {
            return true;
        }
    }
    false
}

/// What an expression ends with, other than the end of the text it is in.
#[derive(Clone, Copy, PartialEq)]
enum End {
    /// `}}`, whatever is open.
    Braces,
    /// The same outside of attributes, where a tag ends it, too.
    BracesOrTag,
    /// The comma after the value of a message.
    Comma,
    /// The end of a block's parameter or of `@let`, or markup after one that is not closed yet.
    Statement,
    Nothing,
}

/// Each method moves on past what it reads and returns whether the bar is in an expression there.
struct Scanner<'a> {
    source: &'a str,
    bar: usize,
    pos: usize,
}

impl<'a> Scanner<'a> {
    fn rest(&self) -> &'a str {
        &self.source[self.pos..]
    }

    fn skip_to(&mut self, needle: &str) {
        self.pos = self.rest().find(needle).map_or(self.source.len(), |n| self.pos + n);
    }

    fn skip_past(&mut self, needle: &str) {
        self.skip_to(needle);
        self.pos = (self.pos + needle.len()).min(self.source.len());
    }

    fn skip_while(&mut self, is_skipped: impl Fn(char) -> bool) {
        self.pos += self.rest().len() - self.rest().trim_start_matches(is_skipped).len();
    }

    /// Skips the text if it is the next one after whitespace.
    fn skip(&mut self, text: &str) -> bool {
        self.skip_while(char::is_whitespace);
        let is_next = self.rest().starts_with(text);
        self.pos += if is_next { text.len() } else { 0 };
        is_next
    }

    /// Skips the word if it is the next one.
    fn word(&mut self, word: &str) -> bool {
        self.skip_while(char::is_whitespace);
        let is_next = self.rest().strip_prefix(word).is_some_and(|rest| !rest.starts_with(is_word));
        is_next && self.skip(word)
    }

    /// Text up to the next markup, and that.
    fn text(&mut self) -> bool {
        self.skip_while(|c| !matches!(c, '<' | '{' | '@'));
        let rest = self.rest();
        if rest.starts_with("<!--") {
            self.skip_past("-->");
        } else if rest.starts_with("</") {
            self.skip_past(">");
        } else if rest.starts_with("{{") {
            return self.interpolation(self.source.len(), End::BracesOrTag);
        } else {
            let is_name = rest
                .get(1..)
                .is_some_and(|name| name.starts_with(|c: char| c.is_ascii_alphabetic()));
            self.pos += 1;
            match rest.as_bytes().first() {
                Some(b'<') if is_name => return self.element(),
                Some(b'@') => return self.block(),
                Some(b'{') => return self.message(),
                _ => {}
            }
        }
        false
    }

    fn interpolation(&mut self, end: usize, with: End) -> bool {
        self.pos += 2;
        self.expression(end, with)
    }

    fn element(&mut self) -> bool {
        let start = self.pos;
        self.skip_while(|c| !is_tag_end(c));
        let tag = &self.source[start..self.pos];
        let mut parser = Parser { source: self.source, pos: self.pos, open: Vec::new() };
        let mut attributes = Vec::new();
        let is_closed = parser.attributes(&mut attributes);
        for (name, value) in attributes {
            let Some(value) = value.filter(|value| self.bar < value.end as usize) else {
                continue;
            };
            let (name, end) = (name.text(self.source), value.end as usize);
            let name = name.strip_prefix("data-").unwrap_or(name);
            self.pos = value.start as usize;
            if name.starts_with(['[', '(', '*'])
                || name.starts_with("bind-")
                || name.starts_with("on-")
            {
                return self.expression(end, End::Nothing);
            }
            // `title="{{ name }}"`
            return self.interpolations(end);
        }
        self.pos = parser.pos;
        if !is_closed && matches!(tag, "script" | "style" | "textarea") {
            let start = self.pos;
            self.skip_to(&format!("</{tag}"));
            if tag == "textarea" {
                let end = std::mem::replace(&mut self.pos, start);
                return self.interpolations(end);
            }
        }
        false
    }

    /// Text up to `end` that has no markup but `{{ }}`.
    fn interpolations(&mut self, end: usize) -> bool {
        while self.pos <= self.bar {
            let Some(next) = self.source[self.pos..end].find("{{") else {
                break;
            };
            self.pos += next;
            if self.interpolation(end, End::Braces) {
                return true;
            }
        }
        self.pos = end;
        false
    }

    /// `@name (parameters) {` or `@let name = expression;`
    fn block(&mut self) -> bool {
        let Some(name) = block_name(self.rest()) else {
            return false;
        };
        self.pos += name.len();
        if name == "let" {
            self.skip_while(char::is_whitespace);
            self.skip_while(is_word);
            let is_value = self.skip("=");
            return self.expression(self.source.len(), End::Statement) && is_value;
        }
        if self.skip("(") {
            let mut is_first = true;
            loop {
                let is_value = match name {
                    "if" | "else if" | "switch" | "case" => is_first,
                    "for" if is_first => {
                        self.skip_while(char::is_whitespace);
                        self.skip_while(is_word);
                        self.word("of")
                    }
                    "for" => self.word("track"),
                    "defer" => {
                        let _ = self.word("prefetch") || self.word("hydrate");
                        self.word("when")
                    }
                    _ => false,
                };
                if self.expression(self.source.len(), End::Statement) {
                    return is_value;
                }
                if self.pos > self.bar {
                    return false;
                }
                is_first = false;
                if !self.skip(";") {
                    break;
                }
            }
            self.skip(")");
        }
        self.skip("{");
        false
    }

    /// The value of `{value, plural, =1 {one} other {more}}`, after the first brace.
    fn message(&mut self) -> bool {
        let (start, bar) = (self.pos, self.bar);
        // shortcut: no longer value is found, or text with many braces would be read to its end for each.
        let end = self.source.floor_char_boundary(start + 500);
        self.bar = usize::MAX;
        self.expression(end, End::Comma);
        self.bar = bar;
        let comma = self.pos;
        let is_message = self.skip(",")
            && ["plural", "select", "selectordinal"].into_iter().any(|kind| self.word(kind));
        self.pos = start;
        is_message && bar < comma && self.expression(comma, End::Nothing)
    }

    /// An expression that starts at the position, up to `end` or what it ends with.
    fn expression(&mut self, end: usize, with: End) -> bool {
        let code = &self.source[self.pos..end];
        let bytes = code.as_bytes();
        let (start, mut pos) = (self.pos, 0);
        // The brackets and template strings around the position.
        let mut open = Vec::new();
        // In a comment, or a regular expression without its end: up to the next line only the end counts.
        let mut is_ignored = false;
        while let Some(&byte) = bytes.get(pos).filter(|_| start + pos <= self.bar) {
            let next = bytes.get(pos + 1).copied();
            if open.last() == Some(&b'`') {
                match byte {
                    b'\\' => pos += 1,
                    b'$' if next == Some(b'{') => {
                        open.push(b'{');
                        pos += 1;
                    }
                    b'`' => {
                        open.pop();
                    }
                    _ => {}
                }
                pos += 1;
                continue;
            }
            let is_end = match with {
                End::Braces => byte == b'}' && next == Some(b'}'),
                End::BracesOrTag => byte == b'}' && next == Some(b'}') || is_tag(&bytes[pos..]),
                End::Comma => matches!(byte, b',' | b'{' | b'}') && open.is_empty(),
                End::Statement => match byte {
                    b';' | b')' | b'}' => open.is_empty(),
                    b'@' => true,
                    b'<' => is_after_unfinished(code, pos),
                    _ => false,
                },
                End::Nothing => false,
            };
            if is_end {
                break;
            }
            match byte {
                b'\n' => is_ignored = false,
                b'(' => open.push(byte),
                b')' => {
                    open.pop();
                }
                _ if is_ignored => {}
                b'"' | b'\'' => {
                    pos += 1;
                    while let Some(&own) = bytes.get(pos).filter(|own| **own != byte) {
                        if own == b'<'
                            && matches!(with, End::Statement | End::BracesOrTag)
                            && is_after_unfinished(code, pos)
                        {
                            break;
                        }
                        pos += if own == b'\\' { 2 } else { 1 };
                    }
                    if bytes.get(pos) == Some(&b'<') {
                        continue;
                    }
                }
                b'/' if next == Some(b'/') => is_ignored = true,
                b'/' => {
                    if let Some(end) = angular_pattern_end(code, pos) {
                        pos = end;
                        continue;
                    }
                    is_ignored = !is_after_value(&code[..pos], false);
                }
                b'[' | b'{' | b'`' => open.push(byte),
                b']' | b'}' => {
                    open.pop();
                }
                b'|' if next == Some(b'|') => pos += 1,
                b'|' if start + pos == self.bar => return true,
                _ => {}
            }
            pos += 1;
        }
        self.pos = (start + pos).min(end);
        false
    }
}

fn is_tag(text: &[u8]) -> bool {
    matches!(text, [b'<', b'a'..=b'z' | b'A'..=b'Z' | b'/' | b'!', ..])
}

/// Whether the `<` at `pos` is markup after something unfinished, and not a comparison: at the start of a line or a block.
fn is_after_unfinished(code: &str, pos: usize) -> bool {
    is_tag(&code.as_bytes()[pos..])
        && code[..pos].trim_end_matches([' ', '\t']).ends_with(['\n', '{'])
}
