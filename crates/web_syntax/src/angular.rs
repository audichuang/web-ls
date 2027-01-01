//! The templates and styles that Angular components have in their decorator.

use crate::Span;

/// The strings of `@Component({ template: "...", styles: ["..."] })`, without the quotes.
#[derive(Clone, Debug, Default)]
pub struct Inline {
    pub templates: Vec<Span>,
    pub styles: Vec<Span>,
}

const DECORATOR: &str = "@Component(";

pub fn inline(source: &str) -> Inline {
    let mut inline = Inline::default();
    for start in memchr::memmem::find_iter(source.as_bytes(), DECORATOR) {
        decorator(source, start + DECORATOR.len(), &mut inline);
    }
    // One that is written in a template is text there.
    inline.templates.sort_by_key(|own| own.start);
    inline.templates.dedup_by(|own, before| own.start < before.end);
    inline
}

/// The end of the string that starts after the quote at `open`, and whether it is written as it is read.
fn string_end(bytes: &[u8], open: usize) -> Option<(usize, bool)> {
    let quote = bytes[open];
    let mut is_plain = true;
    let mut pos = open + 1;
    loop {
        match *bytes.get(pos)? {
            b if b == quote => return Some((pos, is_plain)),
            b'\\' => {
                is_plain = false;
                pos += 1;
            }
            b'$' if quote == b'`' && bytes.get(pos + 1) == Some(&b'{') => is_plain = false,
            b'\n' if quote != b'`' => return None,
            _ => {}
        }
        pos += 1;
    }
}

fn decorator(source: &str, mut pos: usize, inline: &mut Inline) {
    let bytes = source.as_bytes();
    let mut depth = 0_u32;
    let mut property = "";
    while let Some(&byte) = bytes.get(pos) {
        match byte {
            b'"' | b'\'' | b'`' => {
                let Some((end, is_plain)) = string_end(bytes, pos) else {
                    return;
                };
                let content = Span::new(pos + 1, end);
                match property {
                    "template" if depth == 1 && is_plain => inline.templates.push(content),
                    "styles" if depth <= 2 && is_plain => inline.styles.push(content),
                    _ => {}
                }
                pos = end;
            }
            b'{' | b'[' | b'(' => depth += 1,
            b'}' | b']' | b')' => {
                if depth == 0 {
                    return;
                }
                depth -= 1;
            }
            b',' if depth == 1 => property = "",
            b'/' if matches!(bytes.get(pos + 1), Some(b'/' | b'*')) => {
                let end = if bytes[pos + 1] == b'/' { "\n" } else { "*/" };
                let Some(length) = source[pos + 2..].find(end) else {
                    return;
                };
                pos += 1 + length + end.len();
            }
            b if b.is_ascii_alphabetic() => {
                let rest = &source[pos..];
                let length = rest
                    .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                    .unwrap_or(rest.len());
                if depth == 1 && property.is_empty() {
                    property = &rest[..length];
                }
                pos += length - 1;
            }
            _ => {}
        }
        pos += 1;
    }
}

impl Inline {
    pub fn is_empty(&self) -> bool {
        self.templates.is_empty() && self.styles.is_empty()
    }

    /// The template or the styles at the offset.
    pub fn at(&self, offset: u32) -> Option<Span> {
        self.templates.iter().chain(&self.styles).copied().find(|part| part.touches(offset))
    }

    /// The source with spaces for what is not in a template: markup with the same offsets, lines and columns.
    pub fn markup(&self, source: &str) -> String {
        let mut result = String::with_capacity(source.len());
        let mut end = 0;
        let blank = |text: &str, result: &mut String| {
            // Other characters stay: spaces for them would move the columns.
            result.extend(text.chars().map(|c| match c {
                '\n' | '\r' => c,
                _ if c.is_ascii() => ' ',
                _ => c,
            }));
        };
        for template in &self.templates {
            blank(&source[end..template.start as usize], &mut result);
            result.push_str(template.text(source));
            end = template.end as usize;
        }
        blank(&source[end..], &mut result);
        result
    }
}
