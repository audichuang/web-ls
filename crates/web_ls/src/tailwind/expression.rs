//! The value of a declaration in its parts, to tell whether two values are the same. The steps are those of Tailwind:
//! with others a class would be called the same as one that Tailwind does not.

use super::design::Design;
use super::value::is_length_unit;

#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Word(String),
    Separator(String),
    Call(String, Vec<Node>),
}

impl Node {
    fn word(&self) -> Option<&str> {
        if let Node::Word(text) = self { Some(text) } else { None }
    }

    fn text(&self) -> &str {
        let (Node::Word(text) | Node::Separator(text) | Node::Call(text, _)) = self;
        text
    }

    fn is_symbol(&self) -> bool {
        matches!(self.text(), "~" | ">" | "+" | "-" | "*" | "/")
    }

    fn dimension(&self) -> Option<(f64, &str)> {
        dimension(self.word()?)
    }
}

pub fn parse(text: &str) -> Vec<Node> {
    let bytes = text.as_bytes();
    let is_separator =
        |b: &u8| matches!(b, b':' | b',' | b'=' | b'>' | b'<' | b'\n' | b' ' | b'\t');
    let mut open: Vec<(String, Vec<Node>)> = Vec::new();
    let mut nodes = Vec::new();
    let mut start = 0;
    let mut i = 0;
    let flush = |nodes: &mut Vec<Node>, start: usize, end: usize| {
        if start < end {
            nodes.push(Node::Word(text[start..end].to_string()));
        }
    };
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 1,
            b'/' => {
                flush(&mut nodes, start, i);
                nodes.push(Node::Word("/".to_string()));
                start = i + 1;
            }
            b if is_separator(&b) => {
                flush(&mut nodes, start, i);
                let end =
                    bytes[i..].iter().position(|b| !is_separator(b)).map_or(bytes.len(), |n| i + n);
                nodes.push(Node::Separator(text[i..end].to_string()));
                start = end;
                i = end;
                continue;
            }
            quote @ (b'"' | b'\'') => {
                i += 1;
                while i < bytes.len() && bytes[i] != quote {
                    i += 1 + usize::from(bytes[i] == b'\\');
                }
            }
            b'(' => {
                open.push((text[start..i].to_string(), std::mem::take(&mut nodes)));
                start = i + 1;
            }
            b')' => {
                flush(&mut nodes, start, i);
                start = i + 1;
                if let Some((name, outer)) = open.pop() {
                    let inner = std::mem::replace(&mut nodes, outer);
                    nodes.push(Node::Call(name, inner));
                }
            }
            _ => {}
        }
        i += 1;
    }
    flush(&mut nodes, start, bytes.len());
    while let Some((name, outer)) = open.pop() {
        let inner = std::mem::replace(&mut nodes, outer);
        nodes.push(Node::Call(name, inner));
    }
    nodes
}

pub fn print(nodes: &[Node]) -> String {
    let mut result = String::new();
    for node in nodes {
        result.push_str(node.text());
        if let Node::Call(_, inner) = node {
            result.push('(');
            result.push_str(&print(inner));
            result.push(')');
        }
    }
    result
}

/// `64rem` as a number and its unit, which is empty without one.
pub fn dimension(text: &str) -> Option<(f64, &str)> {
    let digits = text.strip_prefix(['-', '+']).unwrap_or(text);
    let length = digits.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(digits.len());
    let (number, unit) = text.split_at(text.len() - digits.len() + length);
    let is_unit = unit == "%" || unit.bytes().all(|b| b.is_ascii_alphabetic());
    (is_unit && number.ends_with(|c: char| c.is_ascii_digit())).then_some(())?;
    Some((number.parse().ok()?, unit))
}

/// As JavaScript writes it: there is no `-0`.
pub fn number(value: f64) -> String {
    (value + 0.0).to_string()
}

/// The dimension in the unit that others are compared in.
fn canonical(text: &str, rem: Option<f64>, normalize: bool) -> Option<String> {
    let (value, unit) = dimension(text)?;
    if unit.is_empty() {
        return Some(number(value));
    }
    if value == 0.0 && is_length_unit(unit) {
        return Some(if normalize { "0".to_string() } else { format!("0{unit}") });
    }
    if !normalize {
        return Some(text.to_string());
    }
    let (value, unit) = match &*unit.to_ascii_lowercase() {
        "in" => (value * 96.0, "px"),
        "cm" => (value * 96.0 / 2.54, "px"),
        "mm" => (value * 96.0 / 2.54 / 10.0, "px"),
        "q" => (value * 96.0 / 2.54 / 10.0 / 4.0, "px"),
        "pc" => (value * 96.0 / 6.0, "px"),
        "pt" => (value * 96.0 / 72.0, "px"),
        "rem" => (value * rem?, "px"),
        "grad" => (value * 0.9, "deg"),
        "rad" => (value.to_degrees(), "deg"),
        "turn" => (value * 360.0, "deg"),
        "ms" => (value / 1000.0, "s"),
        "khz" => (value * 1000.0, "hz"),
        _ => (value, unit),
    };
    Some(format!("{}{unit}", number(value)))
}

/// What a calculation of two parts comes to.
fn calculate(name: &str, nodes: &[Node], is_inner: bool) -> Option<Node> {
    let [left, _, Node::Word(operator), _, right] = nodes else {
        return None;
    };
    let (a, b) = (left.dimension(), right.dimension());
    let word = |text: String| Some(Node::Word(text));
    #[expect(clippy::float_cmp, reason = "Tailwind compares the numbers it calculated as they are")]
    let is = |side: Option<(f64, &str)>, value: f64| {
        side.is_some_and(|(n, unit)| n == value && unit.is_empty())
    };
    if operator == "*" {
        if is(a, 0.0) || is(b, 0.0) {
            return word("0".to_string());
        }
        for (zero, other) in [(a, b), (b, a)] {
            if let Some((0.0, unit)) = zero
                && !unit.is_empty()
                && other.is_none_or(|(_, unit)| unit.is_empty())
                && other.is_some()
            {
                return word(if is_inner { format!("0{unit}") } else { "0".to_string() });
            }
        }
        if is(a, 1.0) {
            return Some(right.clone());
        }
        if is(b, 1.0) {
            return Some(left.clone());
        }
    }
    let combine = |(x, x_unit): (f64, &str), (y, y_unit): (f64, &str)| {
        let unit = if x_unit.is_empty() { y_unit } else { x_unit };
        match &**operator {
            "*" if x_unit.is_empty() || y_unit.is_empty() || x_unit == y_unit => {
                Some((x * y, unit.to_string()))
            }
            "+" if x_unit == y_unit => Some((x + y, unit.to_string())),
            "-" if x_unit == y_unit => Some((x - y, unit.to_string())),
            "/" if y != 0.0 && y_unit.is_empty() => {
                let result = x / y;
                #[expect(
                    clippy::float_cmp,
                    reason = "Tailwind compares the numbers it calculated as they are"
                )]
                let is_short = (result * 100.0).round() / 100.0 == result;
                is_short.then(|| (result, unit.to_string()))
            }
            _ => None,
        }
    };
    if let (Some(a), Some(b)) = (a, b) {
        let (value, unit) = combine(a, b)?;
        return word(format!("{}{unit}", number(value)));
    }
    // `2 * calc(3 * var(--a))` is `6 * var(--a)`.
    let (known, nested) = if let Some(a) = a { (a, right) } else { (b?, left) };
    let Node::Call(inner_name, inner) = nested else {
        return None;
    };
    let [x, _, Node::Word(inner_operator), _, y] = &**inner else {
        return None;
    };
    if !matches!(&**inner_name, "calc" | "")
        || operator != inner_operator
        || !matches!(&**operator, "*" | "+")
    {
        return None;
    }
    let (other, unknown) = match (x.dimension(), y.dimension()) {
        (Some(other), None) => (other, y),
        (None, Some(other)) => (other, x),
        _ => return None,
    };
    if operator == "*" && !known.1.is_empty() && !other.1.is_empty() {
        return None;
    }
    let (value, unit) = combine(known, other)?;
    let combined = format!("{}{unit}", number(value));
    if operator == "*" && combined == "1" {
        return Some(unknown.clone());
    }
    let mut result = nodes.to_vec();
    result[0] = Node::Word(combined);
    result[4] = unknown.clone();
    Some(Node::Call(name.to_string(), result))
}

/// Does the calculations that can be done. The result is whether something changed.
pub fn fold(nodes: &mut [Node], rem: Option<f64>, normalize: bool, is_inner: bool) -> bool {
    let mut is_changed = false;
    for node in nodes {
        let result = match node {
            Node::Word(text) if text != "0" => canonical(text, rem, normalize)
                .and_then(|result| {
                    if result == "0" && is_inner {
                        canonical(text, rem, false)
                    } else {
                        Some(result)
                    }
                })
                .filter(|result| result != text)
                .map(Node::Word),
            Node::Call(name, inner) => {
                is_changed |= fold(inner, rem, normalize, true);
                if matches!(&**name, "calc" | "") { calculate(name, inner, is_inner) } else { None }
            }
            _ => None,
        };
        if let Some(result) = result {
            *node = result;
            is_changed = true;
        }
    }
    is_changed
}

/// Orders the two sides of sums and products.
fn sort(nodes: &mut [Node]) {
    for node in nodes {
        let Node::Call(name, inner) = node else {
            continue;
        };
        sort(inner);
        if !matches!(&**name, "calc" | "")
            || inner.len() != 5
            || !matches!(inner[2].word(), Some("*" | "+"))
        {
            continue;
        }
        #[expect(
            clippy::float_cmp,
            reason = "Tailwind compares the numbers it calculated as they are"
        )]
        let is_swapped = match (inner[0].dimension(), inner[4].dimension()) {
            (Some(_), None) => true,
            (None, Some(_)) => false,
            (Some((_, "")), Some((_, unit))) if !unit.is_empty() => true,
            (Some((_, unit)), Some((_, ""))) if !unit.is_empty() => false,
            (Some((a, _)), Some((b, _))) if a != b => a > b,
            _ => print(&inner[..1]) > print(&inner[4..]),
        };
        if is_swapped {
            inner.swap(0, 4);
        }
    }
}

const WIDE_KEYWORDS: [&str; 6] =
    ["initial", "inherit", "revert", "revert-layer", "revert-rule", "unset"];

/// Puts the values of the theme in place of its variables.
fn inline(nodes: &mut Vec<Node>, design: &Design, seen: &mut Vec<String>) {
    let mut i = 0;
    while i < nodes.len() {
        let mut length = 1;
        if let Node::Call(name, inner) = &mut nodes[i] {
            let variable = if name == "var" {
                inner.first().map(|node| node.text().to_string())
            } else {
                None
            };
            let value = variable.as_deref().and_then(|variable| design.variable(variable));
            if let (Some(variable), Some(value)) = (variable, value)
                && inner.len() != 2
                && !seen.contains(&variable)
                && !WIDE_KEYWORDS.contains(&value)
            {
                seen.push(variable);
                if inner.len() == 1 || print(&inner[1..]) == format!(",{value}") {
                    let mut replacement = parse(value);
                    inline(&mut replacement, design, seen);
                    length = replacement.len();
                    nodes.splice(i..=i, replacement);
                    i += length;
                    continue;
                }
            }
            inline(inner, design, seen);
        }
        i += length;
    }
}

/// The form of a value that all ways to write it have.
pub fn normalize(text: &str, design: &Design) -> String {
    let mut nodes = parse(text);
    inline(&mut nodes, design, &mut Vec::new());
    fold(&mut nodes, Some(16.0), true, false);
    sort(&mut nodes);
    write(nodes)
}

fn escape(nodes: &mut [Node]) {
    for node in nodes {
        let escaped = |text: &str| text.replace('_', "\\_").replace(' ', "_");
        match node {
            Node::Word(text) if text.starts_with("--") => {}
            Node::Word(text) | Node::Separator(text) => *text = escaped(text),
            Node::Call(name, inner) => {
                if name != "url" && !name.ends_with("_url") {
                    escape(inner);
                }
                *name = escaped(name);
            }
        }
    }
}

fn tighten(nodes: Vec<Node>) -> Vec<Node> {
    let is_space = |node: &Node| matches!(node, Node::Separator(text) if text == " ");
    let is_dropped = |i: usize| {
        let around = |at: usize| {
            nodes[at].word().is_some()
                && nodes[at].is_symbol()
                && at > 0
                && is_space(&nodes[at - 1])
                && nodes.get(at + 1).is_some_and(is_space)
                && (at < 2 || !nodes[at - 2].is_symbol())
                && !nodes.get(at + 2).is_some_and(Node::is_symbol)
        };
        let is_blank = matches!(&nodes[i], Node::Separator(text) if text.trim().is_empty());
        is_blank && (i == 0 || i + 1 == nodes.len() || around(i - 1) || around(i + 1))
    };
    let is_kept: Vec<bool> = (0..nodes.len()).map(|i| !is_dropped(i)).collect();
    let is_wrapped: Vec<bool> = (0..nodes.len())
        .map(|i| {
            matches!(&nodes[i], Node::Call(name, _) if name.starts_with("--"))
                && i > 0
                && !matches!(&nodes[i - 1], Node::Separator(text) if text.trim() == ",")
                && (i < 2 || nodes[i - 2].is_symbol())
        })
        .collect();
    let mut result = Vec::with_capacity(nodes.len());
    for (i, node) in nodes.into_iter().enumerate().filter(|(i, _)| is_kept[*i]) {
        result.push(match node {
            Node::Separator(text) if text.trim() == "," => Node::Separator(",".to_string()),
            node if is_wrapped[i] => Node::Call(String::new(), vec![node]),
            Node::Call(name, inner) => Node::Call(name, tighten(inner)),
            node => node,
        });
    }
    result
}

/// The value as it is written in a class.
pub fn write(nodes: Vec<Node>) -> String {
    let mut nodes = tighten(nodes);
    escape(&mut nodes);
    print(&nodes)
}
