//! Reads the markup of Angular templates like Angular's own lexer (`packages/compiler/src/ml_parser`), with what matters
//! for the expressions in it.

use std::borrow::Cow;

use tsrs_spanmap::{Kind, Segment};

use crate::code::{Code, Span};

const VOID_ELEMENTS: [&str; 14] = [
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];

/// Whether an element of HTML never has content.
pub fn is_void(tag: &str) -> bool {
    VOID_ELEMENTS.iter().any(|name| name.eq_ignore_ascii_case(tag))
}

const BLOCKS: [&str; 15] = [
    "if",
    "else",
    "for",
    "empty",
    "switch",
    "case",
    "default",
    "default never",
    "defer",
    "placeholder",
    "loading",
    "error",
    "boundary",
    "content",
    "let",
];

/// Nesting beyond this is read as if it were flat.
pub const MAX_DEPTH: usize = 200;

pub struct Element {
    pub tag: Span,
    /// Names, and values without their quotes.
    pub attributes: Vec<(Span, Option<Span>)>,
    pub children: Vec<Node>,
    /// Whether what is in it is more than text: not with `ngNonBindable`.
    pub is_bound: bool,
}

impl Element {
    pub fn bound_children(&self) -> &[Node] {
        if self.is_bound { &self.children } else { &[] }
    }
}

pub enum Node {
    Element(Element),
    Interpolation(Span),
    /// Text other than blanks.
    Text(Span),
    /// `@name (parameters) { ... }`
    Block {
        name: &'static str,
        /// From the `@` to the `{`, or all of it if it has no content.
        head: Span,
        parameters: Option<Span>,
        children: Vec<Node>,
        end: u32,
    },
}

/// What is read from a template. The places in it are those in `text`.
pub struct Template<'a> {
    pub source: &'a str,
    /// The source, and after it the expressions that are not what is written: with entities, or lines in strings.
    pub text: Cow<'a, str>,
    pub nodes: Vec<Node>,
    /// The interpolations that nothing ends. For Angular they are text.
    pub unfinished: Vec<Span>,
    parts: Vec<Part>,
}

/// A part of the text after the source: a copy, or what an entity or a line break in a string is replaced with.
struct Part {
    start: u32,
    end: u32,
    source: Span,
    is_entity: bool,
}

/// Reads the template from `start` to the end of `source`.
pub fn parse(source: &str, start: usize) -> Template<'_> {
    let mut parser = Parser::new(source, start);
    let nodes = parser.parse();
    parser.finish(nodes)
}

/// Reads expressions that are strings of a script, with what the escapes in them stand for.
pub struct Strings<'a>(Parser<'a>);

impl<'a> Strings<'a> {
    pub fn new(source: &'a str) -> Self {
        Strings(Parser::new(source, 0))
    }

    /// The text of the string at `span`, which is without its quotes. None with escapes that expressions do not need, such
    /// as `\u0041`.
    pub fn read(&mut self, span: Span) -> Option<Span> {
        let parser = &mut self.0;
        let text = span.text(parser.source);
        // What is copied or replaced, and the text that this gives.
        let mut parts = Vec::new();
        let mut decoded = String::new();
        let mut from = 0;
        while let Some(at) = text[from..].find(['\\', '\r']).map(|at| from + at) {
            let is_escape = text[at..].starts_with('\\');
            let start = at + usize::from(is_escape);
            let escaped = if text[start..].starts_with("\r\n") {
                "\r\n"
            } else {
                &text[start..][..text[start..].chars().next().map_or(0, char::len_utf8)]
            };
            let replacement = match escaped {
                // Lines in a template literal end with this, however the file has it.
                _ if !is_escape => "\n",
                "t" => "\t",
                "n" => "\n",
                "r" => "\r",
                "\n" | "\r" | "\r\n" => "",
                "'" | "\"" | "`" | "\\" | "$" | "/" => escaped,
                _ => return None,
            };
            let end = start + escaped.len();
            parts.extend([(from..at, None), (at..end, Some(replacement))]);
            decoded.push_str(&text[from..at]);
            decoded.push_str(replacement);
            from = end;
        }
        parts.push((from..text.len(), None));
        decoded.push_str(&text[from..]);
        let mut lines = lines_in_strings(&decoded, true, false, &mut None).into_iter().peekable();
        if parts.len() == 1 && lines.peek().is_none() {
            return Some(span);
        }
        if decoded.is_empty() {
            return Some(Span { start: span.end, end: span.end });
        }
        parser.decoded.push('\n');
        let start = parser.source.len() + parser.decoded.len();
        let mut before = 0;
        for (range, replacement) in parts {
            let source =
                |start, end| Span::new(span.start as usize + start, span.start as usize + end);
            let after = before + replacement.map_or(range.len(), str::len);
            let mut from = range.start;
            while let Some((line, escaped)) = lines.next_if(|&(line, _)| line < after) {
                let (at, end) = match replacement {
                    Some(_) => (from, range.end),
                    None => (range.start + line - before, range.start + line - before + 1),
                };
                parser.add_part(source(from, at), None);
                parser.add_part(source(at, end), Some(escaped));
                from = end;
            }
            if from < range.end {
                parser.add_part(source(from, range.end), replacement);
            }
            before = after;
        }
        Some(Span::new(start, parser.source.len() + parser.decoded.len()))
    }

    pub fn finish(self) -> Template<'a> {
        self.0.finish(Vec::new())
    }
}

/// The value of an attribute that is only text, with what the entities in it stand for.
pub fn decoded(value: &str) -> Cow<'_, str> {
    if !value.contains('&') {
        return value.into();
    }
    let mut parser = Parser::new(value, 0);
    parser.decode_part(Span::new(0, value.len()), Entities::Text, false);
    parser.decoded.into()
}

impl Template<'_> {
    /// Where something is in the source.
    pub fn to_source(&self, span: Span) -> Span {
        if span.start as usize <= self.source.len() {
            return span;
        }
        let after = self.parts.partition_point(|part| part.end <= span.start);
        let first = match self.parts.get(after) {
            Some(part) if part.start <= span.start => part,
            // The end of an expression.
            _ => &self.parts[after - 1],
        };
        let start = if span.start >= first.end {
            first.source.end
        } else if first.is_entity {
            first.source.start
        } else {
            first.source.start + (span.start - first.start)
        };
        if span.start == span.end {
            return Span { start, end: start };
        }
        let last = &self.parts[self.parts.partition_point(|part| part.start < span.end) - 1];
        let end = if last.is_entity {
            last.source.end
        } else {
            last.source.start + (span.end - last.start)
        };
        Span { start, end }
    }

    /// The code written from the text, with the places in the source.
    pub fn in_source(&self, mut code: Code) -> Code {
        if self.parts.is_empty() {
            return code;
        }
        let mut segments = Vec::with_capacity(code.segments.len());
        for segment in code.segments {
            let span = Span { start: segment.original_start, end: segment.original_end };
            if segment.kind != Kind::VERBATIM
                || span.start == span.end
                || span.start as usize <= self.source.len()
            {
                let Span { start, end } = self.to_source(span);
                segments.push(Segment { original_start: start, original_end: end, ..segment });
                continue;
            }
            let first = self.parts.partition_point(|part| part.end <= span.start);
            for part in self.parts[first..].iter().take_while(|part| part.start < span.end) {
                let (from, to) = (part.start.max(span.start), part.end.min(span.end));
                let source = self.to_source(Span { start: from, end: to });
                segments.push(Segment {
                    virtual_start: segment.virtual_start + (from - span.start),
                    virtual_end: segment.virtual_start + (to - span.start),
                    original_start: source.start,
                    original_end: source.end,
                    kind: if part.is_entity { Kind::ATOM } else { Kind::VERBATIM },
                    features: segment.features,
                });
            }
        }
        code.segments = segments;
        code
    }
}

struct Parser<'a> {
    source: &'a str,
    pos: usize,
    /// The elements around the position, and `{` for blocks.
    open: Vec<&'a str>,
    /// Whether the position is in an ICU message, of which Angular only checks the interpolations.
    is_message: bool,
    /// Whether the tag at the position has ended an element. It ends no other.
    has_closed: bool,
    /// The first comma from the last `{` on, or an earlier one.
    comma: usize,
    /// What comes after the source in the text.
    decoded: String,
    parts: Vec<Part>,
    unfinished: Vec<Span>,
}

/// Where entities are looked for in an expression.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Entities {
    None,
    Text,
    /// From any `&` to the next `;`, so that there is none in `{{ a && '&amp;' }}`.
    Interpolation,
}

impl<'a> Parser<'a> {
    fn new(source: &'a str, pos: usize) -> Self {
        Parser {
            source,
            pos,
            open: Vec::new(),
            is_message: false,
            has_closed: false,
            comma: 0,
            decoded: String::new(),
            parts: Vec::new(),
            unfinished: Vec::new(),
        }
    }

    fn finish(self, nodes: Vec<Node>) -> Template<'a> {
        let Parser { source, decoded, parts, unfinished, .. } = self;
        let text = if decoded.is_empty() {
            Cow::Borrowed(source)
        } else {
            Cow::Owned([source, &decoded].concat())
        };
        Template { source, text, nodes, unfinished, parts }
    }

    fn parse(&mut self) -> Vec<Node> {
        let mut result = Vec::new();
        while self.pos < self.source.len() {
            self.nodes(&mut result);
            // What stopped it has nothing to close here.
            if self.pos < self.source.len() {
                self.pos += 1;
            }
        }
        result
    }

    fn rest(&self) -> &'a str {
        &self.source[self.pos..]
    }

    fn find(&self, needle: &str) -> usize {
        self.rest().find(needle).map_or(self.source.len(), |found| self.pos + found)
    }

    /// Goes to what is after the next `needle`.
    fn skip_past(&mut self, needle: &str) {
        self.pos = (self.find(needle) + needle.len()).min(self.source.len());
    }

    fn children(&mut self, name: &'a str) -> Vec<Node> {
        let mut result = Vec::new();
        if self.open.len() < MAX_DEPTH {
            self.open.push(name);
            self.nodes(&mut result);
            self.open.pop();
        }
        result
    }

    fn nodes(&mut self, result: &mut Vec<Node>) {
        // Whether an element without content is still open. It ends where anything but a message starts.
        let mut has_void = false;
        while self.pos < self.source.len() {
            let start = self.pos;
            self.pos =
                self.rest().find(['<', '{', '}', '@']).map_or(self.source.len(), |n| start + n);
            let blank = |text: &str| text.trim().is_empty();
            if !self.source[start..self.pos].split("&nbsp;").all(blank) {
                result.push(Node::Text(Span::new(start, self.pos)));
            }
            let rest = self.rest();
            let is_message = rest.starts_with('{') && !rest.starts_with("{{");
            let is_tag = rest.starts_with('<') && is_tag_start(rest.as_bytes(), 0);
            let was_void = std::mem::take(&mut has_void) && self.pos == start;
            if rest.starts_with("<!--") {
                self.skip_past("-->");
            } else if rest.starts_with("<![CDATA[") {
                let text = Span::new(self.pos, self.find("]]>"));
                self.text(text, result);
                self.pos = text.end as usize;
            } else if rest.starts_with("<!") || rest.starts_with("<?") {
                self.skip_past(">");
            } else if let Some(name) = self.closing_name() {
                if self.open.contains(&name) {
                    return;
                }
                self.skip_past(">");
            } else if rest.starts_with("{{") {
                let start = self.pos;
                let limit = self.source.len();
                let end = interpolation_end(self.source, start + 2, limit, true);
                let end = end.map_or_else(
                    || {
                        (start..limit)
                            .find(|&at| is_tag_start(self.source.as_bytes(), at))
                            .unwrap_or(limit)
                    },
                    |(_, next)| next,
                );
                // Decoded, it can end somewhere else.
                let text = self.decode(Span::new(start, end), Entities::Interpolation);
                self.text(text, result);
                self.pos = end;
            } else if is_message {
                has_void = was_void;
                self.expansion(result);
            } else if rest.starts_with('}') && self.open.contains(&"{") {
                return;
            } else if is_tag {
                let name = &rest[1..];
                let name = &name[..name.find(is_tag_end).unwrap_or(name.len())];
                let has_closed = std::mem::take(&mut self.has_closed);
                if !was_void
                    && !has_closed
                    && self.open.last().is_some_and(|open| is_closed_by(open, name))
                {
                    self.has_closed = true;
                    return;
                }
                self.pos += 1;
                has_void = self.element(result);
            } else if rest.starts_with('@') {
                self.pos += 1;
                self.block(result);
            } else if !rest.is_empty() {
                self.pos += 1;
            }
        }
    }

    /// The name in the closing tag at the position.
    fn closing_name(&self) -> Option<&'a str> {
        let name = self.rest().strip_prefix("</")?.trim_start();
        Some(&name[..name.find(is_tag_end).unwrap_or(name.len())])
    }

    /// Adds the interpolations in a text without tags.
    fn text(&mut self, text: Span, result: &mut Vec<Node>) {
        result.extend(self.expressions(text).into_iter().map(Node::Interpolation));
    }

    /// The interpolations in a text without tags, which can be decoded. The last one is unfinished if it has no `}}`.
    fn expressions(&mut self, text: Span) -> Vec<Span> {
        let base = self.source.len();
        let (source, offset) = if text.start as usize > base {
            (&*self.decoded, base as u32)
        } else {
            (self.source, 0)
        };
        let text = Span { start: text.start - offset, end: text.end - offset };
        let mut result = interpolations(source, text);
        let last = result
            .last()
            .filter(|last| !source[last.end as usize..text.end as usize].starts_with("}}"));
        let is_unfinished = last.is_some();
        for span in &mut result {
            *span = Span { start: span.start + offset, end: span.end + offset };
        }
        self.unfinished.extend(result.last().filter(|_| is_unfinished));
        result
    }

    /// Reads the text of an element that has nothing else, and its closing tag. In HTML that can have entities, and for
    /// Angular an interpolation is text if there is an `&` in it.
    fn raw_text(&mut self, name: &str, has_entities: bool, result: &mut Vec<Node>) {
        let is_end = |at: &usize| {
            let rest = self.source[at + 2..].trim_start();
            rest.get(..name.len()).is_some_and(|tag| tag.eq_ignore_ascii_case(name))
                && rest[name.len()..].trim_start().starts_with('>')
        };
        let end = self.rest().match_indices("</").map(|(at, _)| self.pos + at).find(is_end);
        let limit = end.unwrap_or(self.source.len());
        let mut start = self.pos;
        while !self.is_message && start < limit {
            let next = self.source[start..limit].find('&').filter(|_| has_entities);
            let mut expressions = Vec::new();
            let part = Span::new(start, next.map_or(limit, |length| start + length));
            self.text(part, &mut expressions);
            if next.is_some() && self.unfinished.last().is_some_and(|last| last.end == part.end) {
                self.unfinished.pop();
                expressions.pop();
            }
            result.append(&mut expressions);
            start = part.end as usize + 1;
        }
        self.pos = limit;
        if end.is_some() {
            self.skip_past(">");
        }
    }

    /// Adds an expression or the value of an attribute to the text as Angular reads it, if that is not what is written, and
    /// returns where it is.
    fn decode(&mut self, span: Span, entities: Entities) -> Span {
        // In messages Angular leaves entities as they are.
        let entities = if self.is_message { Entities::None } else { entities };
        let text = span.text(self.source);
        let has_line =
            text.contains(['\n', '\r']) && (text.contains(['"', '\'']) || text.contains("//"));
        if !has_line && (entities == Entities::None || !text.contains('&')) {
            return span;
        }
        let (length, count) = (self.decoded.len(), self.parts.len());
        self.decoded.push('\n');
        let start = self.source.len() + self.decoded.len();
        let expressions = match entities {
            Entities::Text => interpolations(self.source, span),
            _ => Vec::new(),
        };
        if expressions.is_empty() {
            self.decode_part(span, entities, true);
        } else {
            let mut from = span.start;
            for expression in expressions {
                self.decode_part(Span { start: from, end: expression.start }, entities, false);
                self.decode_part(expression, Entities::Interpolation, true);
                from = expression.end;
            }
            self.decode_part(Span { start: from, end: span.end }, entities, false);
        }
        if self.parts[count..].iter().any(|part| part.is_entity) {
            return Span::new(start, self.source.len() + self.decoded.len());
        }
        self.decoded.truncate(length);
        self.parts.truncate(count);
        span
    }

    fn decode_part(&mut self, span: Span, entities: Entities, is_expression: bool) {
        let limit = span.end as usize;
        // A `;` ends the parameter of a block, and with it a comment.
        let is_list = entities == Entities::None && !self.is_message;
        let mut quote = None;
        let mut copied = span.start as usize;
        let mut pos = copied;
        while entities != Entities::None
            && let Some(found) = self.source[pos..limit].find('&')
        {
            let at = pos + found;
            let rest = &self.source[at + 1..limit];
            let length = if entities == Entities::Interpolation {
                rest.find(';')
            } else {
                let is_end = |c: char| !c.is_ascii_alphanumeric() && c != '#';
                rest.find(is_end).filter(|&length| rest[length..].starts_with(';'))
            };
            match length {
                None if entities == Entities::Interpolation => break,
                None | Some(0) => pos = at + 1,
                Some(length) => {
                    pos = at + length + 2;
                    if let Some(c) = entity(&rest[..length]) {
                        self.add_source(Span::new(copied, at), is_expression, is_list, &mut quote);
                        let mut text = [0; 4];
                        let text = &*c.encode_utf8(&mut text);
                        let lines = lines_in_strings(text, is_expression, is_list, &mut quote);
                        let text = lines.first().map_or(text, |&(_, escaped)| escaped);
                        self.add_part(Span::new(at, pos), Some(text));
                        copied = pos;
                    }
                }
            }
        }
        self.add_source(Span::new(copied, limit), is_expression, is_list, &mut quote);
    }

    /// Adds a copy. A string or a comment of Angular can have lines, but one of TypeScript cannot.
    fn add_source(
        &mut self,
        span: Span,
        is_expression: bool,
        is_list: bool,
        quote: &mut Option<char>,
    ) {
        let mut from = span.start as usize;
        for (at, escaped) in lines_in_strings(span.text(self.source), is_expression, is_list, quote)
        {
            let at = span.start as usize + at;
            self.add_part(Span::new(from, at), None);
            self.add_part(Span::new(at, at + 1), Some(escaped));
            from = at + 1;
        }
        self.add_part(Span::new(from, span.end as usize), None);
    }

    /// Adds a copy, or what something is replaced with.
    fn add_part(&mut self, source: Span, replacement: Option<&str>) {
        let start = self.source.len() + self.decoded.len();
        self.decoded.push_str(replacement.unwrap_or(source.text(self.source)));
        let Span { start, end } = Span::new(start, self.source.len() + self.decoded.len());
        if start < end {
            self.parts.push(Part { start, end, source, is_entity: replacement.is_some() });
        }
    }

    fn skip_whitespace(&mut self) {
        self.pos += self.rest().len() - self.rest().trim_start().len();
    }

    /// `{expression, plural, =0 {...} other {...}}`. Only its expressions are checked, not the elements in it.
    fn expansion(&mut self, result: &mut Vec<Node>) {
        let start = self.pos + 1;
        self.pos = start;
        if self.comma < start {
            self.comma = self.find(",");
        }
        // Angular takes any text up to the comma, also braces and what looks like a tag.
        let end = self.comma;
        let Some(kind) = self.source.get(end + 1..).map(str::trim_start) else {
            return;
        };
        let is_kind = |name: &&str| {
            kind.strip_prefix(*name).is_some_and(|after| after.trim_start().starts_with(','))
        };
        if !["plural", "select", "selectordinal"].iter().any(is_kind) {
            return;
        }
        let expression = self.decode(Span::new(start, end), Entities::None);
        result.push(Node::Interpolation(expression));
        self.pos = end + 1;
        self.skip_past(",");
        let is_message = std::mem::replace(&mut self.is_message, true);
        // Each case, with a value before it.
        while let Some(length) = self.rest().find(['{', '}', '<', '@']) {
            self.pos += length;
            if !self.rest().starts_with('{') {
                break;
            }
            self.pos += 1;
            result.extend(self.children("{"));
            if !self.rest().starts_with('}') {
                break;
            }
            self.pos += 1;
        }
        if self.rest().starts_with('}') {
            self.pos += 1;
        }
        self.is_message = is_message;
    }

    fn block(&mut self, result: &mut Vec<Node>) {
        let start = self.pos;
        let rest = self.rest();
        let length = rest.find(|c: char| !c.is_alphanumeric()).unwrap_or(rest.len());
        let Some(mut name) = BLOCKS.into_iter().find(|name| *name == &rest[..length]) else {
            return;
        };
        self.pos += length;
        if name == "let" {
            // `@let name = expression;`
            let end = find_outside_strings(self.source, self.pos, |byte| byte == b';');
            let after = (end + 1).min(self.source.len());
            result.push(Node::Block {
                name,
                head: Span::new(start - 1, after),
                parameters: Some(self.decode(Span::new(self.pos, end), Entities::None)),
                children: Vec::new(),
                end: after as u32,
            });
            self.pos = after;
            return;
        }
        self.skip_whitespace();
        if name == "else"
            && self.pos > start + length
            && let Some(after) = self.rest().strip_prefix("if")
            && !after.starts_with(char::is_alphanumeric)
        {
            name = "else if";
            self.pos += 2;
            self.skip_whitespace();
        }
        if name == "default"
            && self.pos > start + length
            && let Some(after) = self.rest().strip_prefix("never")
            && !after.starts_with(char::is_alphanumeric)
        {
            name = "default never";
            self.pos += "never".len();
            self.skip_whitespace();
        }
        let is_of_boundary =
            matches!(result.last(), Some(Node::Block { name: "boundary" | "boundary error", .. }));
        if name == "error" && is_of_boundary {
            name = "boundary error";
        }
        let mut parameters = None;
        if self.rest().starts_with('(') {
            let from = self.pos + 1;
            let mut depth = 0_u32;
            let end = find_outside_strings(self.source, from, |byte| {
                match byte {
                    b'(' => depth += 1,
                    b')' if depth == 0 => return true,
                    b')' => depth -= 1,
                    _ => {}
                }
                false
            });
            parameters = Some(self.decode(Span::new(from, end), Entities::None));
            self.pos = (end + 1).min(self.source.len());
            self.skip_whitespace();
        }
        if !self.rest().starts_with('{') {
            // Text that looks like one, or one still being written.
            if parameters.is_none() && name != "default never" {
                self.pos = start;
                return;
            }
            if name == "default never" && self.rest().starts_with(';') {
                self.pos += 1;
            }
            let head = Span::new(start - 1, self.pos);
            result.push(Node::Block {
                name,
                head,
                parameters,
                children: Vec::new(),
                end: head.end,
            });
            return;
        }
        self.pos += 1;
        let head = Span::new(start - 1, self.pos);
        let children = self.children("{");
        if self.rest().starts_with('}') {
            self.pos += 1;
        }
        result.push(Node::Block { name, head, parameters, children, end: self.pos as u32 });
    }

    /// Whether what is at the position is in `<svg>` or `<math>`, where the names of HTML mean nothing.
    fn is_foreign(&self) -> bool {
        let around = self.open.iter().rev();
        around
            .copied()
            .find(|name| matches!(*name, "svg" | "math" | "foreignObject"))
            .is_some_and(|name| name != "foreignObject")
    }

    /// Reads an element from its name on, and adds it if Angular does not leave it out. Returns whether it is still open.
    fn element(&mut self, result: &mut Vec<Node>) -> bool {
        let start = self.pos;
        let length = self.rest().find(is_tag_end).unwrap_or(self.rest().len());
        let tag = Span::new(start, start + length);
        let name = tag.text(self.source);
        self.pos += length;
        let mut attributes = Vec::new();
        let is_closed = self.attributes(&mut attributes);
        let has_attribute = |name: &str| {
            attributes.iter().any(|(attribute, _): &(Span, _)| attribute.text(self.source) == name)
        };
        let is_bound = !has_attribute("ngNonBindable");
        if self.is_message {
            self.text(Span::new(start, self.pos), result);
        }
        // Closing tags are written like the opening one, but the rules of HTML hold for `<INPUT>`, too.
        let is = |other: &str| name.eq_ignore_ascii_case(other);
        let is_foreign = self.is_foreign();
        let is_left_out = is("script") || is("style") && !is_foreign;
        let is_void = !is_closed && is_void(name);
        let mut children = Vec::new();
        if is_closed || is_void {
        } else if is("script") || is("style") {
            self.raw_text(name, false, &mut children);
        } else if is("textarea") || is("title") {
            self.raw_text(name, true, &mut children);
        } else {
            children = self.children(name);
            // Another tag ends this element, too, and is left for the one it closes or starts.
            if self.closing_name() == Some(name) {
                self.skip_past(">");
            }
        }
        if self.is_message {
            result.append(&mut children);
            return is_void;
        }
        // Notes for translators are no bindings, and `<ng-content>` has only text.
        let is_content = is("ng-content");
        attributes.retain(|(attribute, value)| {
            let has_interpolation = value.is_some_and(|value| {
                // Decoded, it is after the source.
                value.end as usize > self.source.len() || value.text(self.source).contains("{{")
            });
            let attribute = attribute.text(self.source);
            attribute != "i18n"
                && !attribute.starts_with("i18n-")
                && (!is_content
                    || attribute.starts_with('*')
                    || !has_interpolation && !is_binding(attribute))
        });
        if !is_left_out {
            result.push(Node::Element(Element { tag, attributes, children, is_bound }));
        }
        is_void
    }

    fn attributes(&mut self, result: &mut Vec<(Span, Option<Span>)>) -> bool {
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
            if rest.starts_with("//") {
                self.pos += rest.find(['\n', '\r']).unwrap_or(rest.len());
                continue;
            }
            if rest.starts_with("/*") {
                self.skip_past("*/");
                continue;
            }
            // Between brackets anything can be in it: `[class.[&>p]:mt-2]`.
            let mut depth = 0_i32;
            let length = rest
                .find(|c: char| {
                    depth += i32::from(c == '[') - i32::from(c == ']');
                    if depth > 0 && rest.starts_with('[') {
                        return matches!(c, '\n' | '\r');
                    }
                    c.is_whitespace() || matches!(c, '=' | '>' | '<' | '/' | '"' | '\'')
                })
                .unwrap_or(rest.len());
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
            let is_text = !is_binding(name.text(self.source));
            let mut value = value;
            if !is_text || value.text(self.source).contains("{{") {
                value = self.decode(value, Entities::Text);
                if is_text && !self.is_message {
                    self.expressions(value);
                }
            }
            result.push((name, Some(value)));
        }
    }
}

/// Whether the value of an attribute of this name is an expression.
fn is_binding(name: &str) -> bool {
    ["[", "(", "*", "bind-", "on-", "bindon-"].iter().any(|prefix| name.starts_with(prefix))
}

fn is_tag_end(c: char) -> bool {
    c.is_whitespace() || matches!(c, '>' | '/' | '<')
}

/// Whether a tag, a comment or the like starts at the position. `a < b` is text.
fn is_tag_start(bytes: &[u8], pos: usize) -> bool {
    bytes[pos] == b'<'
        && bytes
            .get(pos + 1)
            .is_some_and(|byte| byte.is_ascii_alphabetic() || matches!(byte, b'/' | b'!' | b'?'))
}

/// Whether an element ends where a `child` starts in it: those whose closing tag HTML lets one leave out.
fn is_closed_by(element: &str, child: &str) -> bool {
    // No name of HTML is longer.
    if element.len() > "blockquote".len() || child.len() > "blockquote".len() {
        return false;
    }
    let (element, child) = (&*element.to_ascii_lowercase(), &*child.to_ascii_lowercase());
    match element {
        "p" => matches!(
            child,
            "address"
                | "article"
                | "aside"
                | "blockquote"
                | "div"
                | "dl"
                | "fieldset"
                | "footer"
                | "form"
                | "h1"
                | "h2"
                | "h3"
                | "h4"
                | "h5"
                | "h6"
                | "header"
                | "hgroup"
                | "hr"
                | "main"
                | "nav"
                | "ol"
                | "p"
                | "pre"
                | "section"
                | "table"
                | "ul"
        ),
        "thead" | "tbody" => matches!(child, "tbody" | "tfoot"),
        "tfoot" => child == "tbody",
        "tr" | "li" | "optgroup" => child == element,
        "td" | "th" => matches!(child, "td" | "th"),
        "dt" | "dd" => matches!(child, "dt" | "dd"),
        "option" => matches!(child, "option" | "optgroup"),
        "rb" | "rt" | "rp" => matches!(child, "rb" | "rt" | "rtc" | "rp"),
        "rtc" => matches!(child, "rb" | "rtc" | "rp"),
        _ => false,
    }
}

/// The first byte outside of strings for which `is_end` holds, or the end of the text.
fn find_outside_strings(source: &str, from: usize, mut is_end: impl FnMut(u8) -> bool) -> usize {
    let bytes = source.as_bytes();
    let mut pos = from;
    while pos < bytes.len() {
        let byte = bytes[pos];
        if is_end(byte) {
            return pos;
        }
        if matches!(byte, b'"' | b'\'' | b'`') {
            let mut end = pos + 1;
            // A quote without its pair on the line is an apostrophe or text still being written.
            while end < bytes.len() && bytes[end] != byte && (bytes[end] != b'\n' || byte == b'`') {
                end += if bytes[end] == b'\\' { 2 } else { 1 };
            }
            if bytes.get(end) == Some(&byte) {
                pos = end;
            }
        }
        pos += 1;
    }
    source.len()
}

/// The expressions of the interpolations in a text without tags. The last one can be unfinished.
pub fn interpolations(source: &str, text: Span) -> Vec<Span> {
    let limit = text.end as usize;
    let mut result = Vec::new();
    let mut pos = text.start as usize;
    while let Some(found) = source[pos..limit].find("{{") {
        let start = pos + found + 2;
        let (end, next) = interpolation_end(source, start, limit, false).unwrap_or((limit, limit));
        result.push(Span::new(start, end));
        pos = next;
    }
    result
}

/// Where the expression ends that starts at `start` after `{{`, and what is after it. A `}}` in a string is not the end,
/// and there is none after a tag, if there can be one.
fn interpolation_end(
    source: &str,
    start: usize,
    limit: usize,
    has_tags: bool,
) -> Option<(usize, usize)> {
    let bytes = &source.as_bytes()[..limit];
    let mut quote = None;
    let mut is_comment = false;
    let mut pos = start;
    while pos < limit && !(has_tags && is_tag_start(bytes, pos)) {
        let byte = bytes[pos];
        if quote.is_none() {
            if bytes[pos..].starts_with(b"}}") {
                return Some((pos, pos + 2));
            }
            is_comment |= bytes[pos..].starts_with(b"//");
        }
        if byte == b'\\' {
            pos += 1;
        } else if quote == Some(byte) {
            quote = None;
        } else if !is_comment && quote.is_none() && matches!(byte, b'"' | b'\'' | b'`') {
            quote = Some(byte);
        }
        pos += 1;
    }
    None
}

/// The line breaks in the strings of an expression and in its comment, which ends with it, with what stands for them in
/// TypeScript. `quote` is that of the string around the text, or `/` in the comment, first at its start and then at its end.
fn lines_in_strings(
    text: &str,
    is_expression: bool,
    is_list: bool,
    quote: &mut Option<char>,
) -> Vec<(usize, &'static str)> {
    let mut result = Vec::new();
    let mut chars = text.char_indices().filter(|_| is_expression);
    while let Some((at, c)) = chars.next() {
        match c {
            '\\' if *quote != Some('/') => drop(chars.next()),
            '\n' if matches!(quote, Some('"' | '\'' | '/')) => result.push((at, "\\n")),
            '\r' if matches!(quote, Some('"' | '\'' | '/')) => result.push((at, "\\r")),
            '/' if quote.is_none() && text[at..].starts_with("//") => *quote = Some('/'),
            ';' if is_list && *quote == Some('/') => *quote = None,
            _ if *quote == Some('/') => {}
            _ if *quote == Some(c) => *quote = None,
            '"' | '\'' | '`' if quote.is_none() => *quote = Some(c),
            _ => {}
        }
    }
    result
}

/// What `&name;` stands for.
///
/// shortcut: only the common names, others stay as they are. That matters where the type of a string is about its text.
fn entity(name: &str) -> Option<char> {
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        "copy" => '\u{a9}',
        "hellip" => '\u{2026}',
        "ndash" => '\u{2013}',
        "mdash" => '\u{2014}',
        _ => {
            let number = name.strip_prefix('#')?;
            let code = match number.strip_prefix(['x', 'X']) {
                Some(number) => u32::from_str_radix(number, 16),
                None => number.parse(),
            };
            char::from_u32(code.ok()?)?
        }
    })
}
