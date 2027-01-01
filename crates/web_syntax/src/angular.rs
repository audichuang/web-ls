//! The templates and styles that Angular components have in their decorator.

use crate::{Span, script};

/// The strings of `@Component({ template: "...", styles: ["..."] })`, without the quotes.
#[derive(Clone, Debug, Default)]
pub struct Inline {
    pub templates: Vec<Span>,
    pub styles: Vec<Span>,
}

const DECORATOR: &str = "@Component(";

pub fn inline(source: &str) -> Inline {
    let mut inline = Inline::default();
    let starts = script::find_in_code(source, DECORATOR);
    for (i, start) in starts.iter().enumerate() {
        // One that is still being written ends before the next one, or both would have what is in that.
        let end = starts.get(i + 1).copied().unwrap_or(source.len());
        decorator(&source[..end], start + DECORATOR.len(), &mut inline);
    }
    inline
}

fn decorator(source: &str, mut pos: usize, inline: &mut Inline) {
    let bytes = source.as_bytes();
    let mut depth = 0_u32;
    let mut property = "";
    while let Some(&byte) = bytes.get(pos) {
        if let Some(end) = script::skip(source, pos) {
            if matches!(byte, b'"' | b'\'' | b'`') {
                // Still being written.
                if end == pos + 1 || bytes[end - 1] != byte {
                    return;
                }
                let content = Span::new(pos + 1, end - 1);
                let text = content.text(source);
                // Written as it is read.
                let is_plain = !text.contains('\\') && (byte != b'`' || !text.contains("${"));
                match property {
                    "template" if depth == 1 && is_plain => inline.templates.push(content),
                    "styles" if depth <= 2 && is_plain => inline.styles.push(content),
                    _ => {}
                }
            }
            pos = end;
            continue;
        }
        match byte {
            b'{' | b'[' | b'(' => depth += 1,
            b'}' | b']' | b')' => {
                if depth == 0 {
                    return;
                }
                depth -= 1;
            }
            b',' if depth == 1 => property = "",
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
