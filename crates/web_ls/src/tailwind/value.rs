//! The values in classes: how they are written, what they look like and what they come to.

use std::borrow::Cow;

/// The letters of `SHAPES` in tools/tailwind-data.mjs.
pub const COLOR: char = 'a';
const URL: char = 'b';
const IMAGE: char = 'c';
const LENGTH: char = 'd';
const PERCENTAGE: char = 'e';
const INTEGER: char = 'f';
const NUMBER: char = 'g';
const MATH: char = 'h';
const RATIO: char = 'i';
const ANGLE: char = 'j';
const VECTOR: char = 'k';
const POSITION: char = 'l';
const LENGTHS: char = 'm';
const SIZE: char = 'n';
const WIDTH: char = 'o';
const GENERIC: char = 'p';
const ABSOLUTE: char = 'q';
const RELATIVE: char = 'r';
const VARIABLE: char = 's';
const OTHER: char = 't';

/// The order gives each its letter.
const HINTS: &str = "color length percentage ratio number integer url position bg-size line-width image family-name \
                     generic-name absolute-size relative-size angle vector size shadow weight family";

const LENGTH_UNITS: &str = "cm mm Q in pc pt px em ex ch cap ic rem rex rch rcap ric lh rlh vw vh vmin vmax vb vi svw \
                            svh svi svb svmin svmax lvw lvh lvi lvb lvmin lvmax dvw dvh dvi dvb dvmin dvmax cqw cqh cqi \
                            cqb cqmin cqmax";

const COLOR_FUNCTIONS: &str =
    "rgb rgba hsl hsla hwb color lab lch oklab oklch light-dark color-mix";

const MATH_FUNCTIONS: &str = "calc min max clamp mod rem sin cos tan asin acos atan atan2 pow sqrt hypot log exp round \
                              abs sign";

pub fn has_word(list: &str, word: &str) -> bool {
    list.split_ascii_whitespace().any(|known| known == word)
}

/// The letter of a type written before a value.
pub fn hint(name: &str) -> Option<char> {
    let index = HINTS.split_ascii_whitespace().position(|hint| hint == name)?;
    Some(char::from(b'a' + index as u8))
}

/// Whether brackets are nested deeper than anybody writes them, and than what calls itself for each can follow.
pub fn is_deep(text: &str) -> bool {
    let mut open = 0;
    text.bytes().any(|b| {
        open +=
            i32::from(matches!(b, b'(' | b'[' | b'{')) - i32::from(matches!(b, b')' | b']' | b'}'));
        open > 100
    })
}

/// Calls `visit` for each byte outside of strings with how many brackets are open around it, until it returns true.
/// The result is false if the brackets do not match.
fn walk(text: &str, mut visit: impl FnMut(usize, u8, usize) -> bool) -> bool {
    let bytes = text.as_bytes();
    let mut open = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        match b {
            b'\\' => i += 1,
            b'"' | b'\'' => {
                i += 1;
                while i < bytes.len() && bytes[i] != b {
                    i += 1 + usize::from(bytes[i] == b'\\');
                }
            }
            b'(' | b'[' => {
                if visit(i, b, open.len()) {
                    return true;
                }
                open.push(if b == b'(' { b')' } else { b']' });
            }
            b')' | b']' => {
                if open.pop() != Some(b) || visit(i, b, open.len()) {
                    return false;
                }
            }
            _ => {
                if visit(i, b, open.len()) {
                    return true;
                }
            }
        }
        i += 1;
    }
    open.is_empty()
}

/// The parts between `separator`s that are outside of brackets and strings.
pub fn segment(text: &str, separator: u8) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    walk(text, |i, b, depth| {
        if b == separator && depth == 0 {
            parts.push(&text[start..i]);
            start = i + 1;
        }
        false
    });
    parts.push(&text[start..]);
    parts
}

/// The value written in brackets: underscores are spaces. None if the brackets in it do not match.
pub fn decode(raw: &str) -> Option<String> {
    let mut is_valid = true;
    let matches = walk(raw, |_, b, depth| {
        is_valid &= !(depth == 0 && matches!(b, b';' | b'}'));
        false
    });
    if !is_valid || !matches || raw.trim_matches(['_', ' ']).is_empty() {
        return None;
    }
    let mut result = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(c) = rest.chars().next() {
        // The names of variables and addresses keep theirs.
        if rest.starts_with("url(") {
            let end = rest.find(')').map_or(rest.len(), |i| i + 1);
            result.push_str(&rest[..end]);
            rest = &rest[end..];
            continue;
        }
        if rest.starts_with("--") {
            let end = rest.find([',', ')', '(', ' ', ']']).unwrap_or(rest.len());
            result.push_str(&rest[..end].replace("\\_", "_"));
            rest = &rest[end..];
            continue;
        }
        if let Some(after) = rest.strip_prefix("\\_") {
            result.push('_');
            rest = after;
            continue;
        }
        result.push(if c == '_' { ' ' } else { c });
        rest = &rest[c.len_utf8()..];
    }
    Some(space_operators(&result).into_owned())
}

/// `calc(1px+2px)` with spaces around the operator.
fn space_operators(text: &str) -> Cow<'_, str> {
    if !text.contains('(') || !text.contains(['+', '-', '*', '/']) {
        return Cow::Borrowed(text);
    }
    let bytes = text.as_bytes();
    let mut result = String::with_capacity(text.len() + 8);
    // Whether each open bracket is one of a calculation.
    let mut open: Vec<bool> = Vec::new();
    let mut word = 0;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        let in_math = open.last() == Some(&true);
        let before = text[word..i].trim_start();
        match b {
            b'(' => {
                let name = &before[before.rfind([' ', ',', '(']).map_or(0, |n| n + 1)..];
                open.push(name.is_empty() && in_math || has_word(MATH_FUNCTIONS, name));
                word = i + 1;
            }
            b')' => {
                open.pop();
                word = i;
            }
            b',' | b' ' => word = i + 1,
            b'*' | b'/' | b'+' | b'-' if in_math && !before.is_empty() => {
                let is_operand = before.starts_with(')')
                    || before
                        .trim_start_matches(['-', '+'])
                        .starts_with(|c: char| c.is_ascii_digit() || c == '.');
                let is_exponent = before.ends_with(['e', 'E'])
                    && before[..before.len() - 1].ends_with(|c: char| c.is_ascii_digit())
                    && bytes.get(i + 1).is_some_and(u8::is_ascii_digit);
                if matches!(b, b'*' | b'/') || is_operand && !is_exponent {
                    result.push(' ');
                    result.push(char::from(b));
                    if bytes.get(i + 1) != Some(&b' ') {
                        result.push(' ');
                    }
                    i += 1;
                    word = i;
                    continue;
                }
            }
            _ => {}
        }
        let c = text[i..].chars().next().unwrap_or(' ');
        if c == ',' && in_math && bytes.get(i + 1).is_some_and(|next| *next != b' ') {
            result.push_str(", ");
        } else {
            result.push(c);
        }
        i += c.len_utf8();
    }
    Cow::Owned(result)
}

/// A number and its unit; the unit is empty without one.
pub fn dimension(text: &str) -> Option<(f64, &str)> {
    let end = text
        .char_indices()
        .find(|&(i, c)| !(c.is_ascii_digit() || c == '.' || i == 0 && matches!(c, '-' | '+')))
        .map_or(text.len(), |(i, _)| i);
    let unit = &text[end..];
    let is_unit = unit == "%" || unit.bytes().all(|b| b.is_ascii_alphabetic());
    let number: f64 = text[..end].parse().ok()?;
    is_unit.then_some((number, unit))
}

pub fn is_length_unit(unit: &str) -> bool {
    has_word(LENGTH_UNITS, unit)
}

fn function_name(value: &str) -> Option<&str> {
    let (name, _) = value.split_once('(')?;
    value.ends_with(')').then_some(name)
}

/// The letter of what a value in brackets looks like.
pub fn shape(value: &str) -> char {
    if value.starts_with("var(") {
        return VARIABLE;
    }
    let first = segment(value, b',')[0].trim();
    if let Some(name) = function_name(first) {
        let is_gradient = name.ends_with("-gradient")
            || matches!(name, "element" | "image" | "cross-fade" | "image-set");
        match name {
            "url" => return if value == first { URL } else { IMAGE },
            "--spacing" => return LENGTH,
            _ if has_word(COLOR_FUNCTIONS, name) && value == first => return COLOR,
            _ if is_gradient => return IMAGE,
            _ => {}
        }
    }
    let has_math = segment(value, b' ')
        .iter()
        .any(|part| function_name(part).is_some_and(|name| has_word(MATH_FUNCTIONS, name)));
    let parts: Vec<&str> =
        segment(value, b' ').into_iter().filter(|part| !part.is_empty()).collect();
    let is_length =
        |part: &str| dimension(part).is_some_and(|(_, unit)| unit == "%" || is_length_unit(unit));
    if parts.len() > 1 {
        let is_place =
            |part: &&str| matches!(*part, "center" | "top" | "right" | "bottom" | "left");
        return if parts.len() == 3
            && parts.iter().all(|part| dimension(part).is_some_and(|(_, unit)| unit.is_empty()))
        {
            VECTOR
        } else if parts.iter().any(&is_place)
            && parts.iter().all(|part| is_place(part) || is_length(part))
        {
            POSITION
        } else if has_math {
            MATH
        } else if parts.len() == 2 && parts.iter().all(|part| is_length(part)) {
            LENGTHS
        } else if parts.len() == 2 && parts.iter().all(|part| is_length(part) || *part == "auto") {
            SIZE
        } else {
            OTHER
        };
    }
    if has_math {
        return MATH;
    }
    if let Some((number, unit)) = dimension(value) {
        return match unit {
            "" if number >= 0.0 && number.fract() == 0.0 && !value.contains('.') => INTEGER,
            "" => NUMBER,
            "%" => PERCENTAGE,
            "deg" | "rad" | "grad" | "turn" => ANGLE,
            _ if is_length_unit(unit) => LENGTH,
            _ => OTHER,
        };
    }
    if let Some((left, right)) = value.split_once('/')
        && dimension(left.trim()).is_some_and(|(_, unit)| unit.is_empty())
        && dimension(right.trim()).is_some_and(|(_, unit)| unit.is_empty())
    {
        return RATIO;
    }
    match value {
        "center" | "top" | "right" | "bottom" | "left" => POSITION,
        "cover" | "contain" | "auto" => SIZE,
        "thin" | "medium" | "thick" => WIDTH,
        "xx-small" | "x-small" | "small" | "large" | "x-large" | "xx-large" | "xxx-large" => {
            ABSOLUTE
        }
        "larger" | "smaller" => RELATIVE,
        "serif" | "sans-serif" | "monospace" | "cursive" | "fantasy" | "system-ui" | "ui-serif"
        | "ui-sans-serif" | "ui-monospace" | "ui-rounded" | "math" | "emoji" | "fangsong" => {
            GENERIC
        }
        _ if value.starts_with('#') || crate::color::is_name(value) => COLOR,
        _ => OTHER,
    }
}

/// How a number is written, without the noise of floating point.
pub fn number(value: f64) -> String {
    let rounded = (value * 1e6).round() / 1e6;
    // Not `-0`.
    (rounded + 0.0).to_string()
}

/// A calculation of numbers of one unit.
struct Calculation<'a> {
    text: &'a str,
    /// How many pixels a `rem` is, if the two are to be one unit.
    rem: Option<f64>,
}

impl<'a> Calculation<'a> {
    fn skip_space(&mut self) {
        self.text = self.text.trim_start();
    }

    fn take(&mut self, token: char) -> bool {
        self.skip_space();
        let rest = self.text.strip_prefix(token);
        self.text = rest.unwrap_or(self.text);
        rest.is_some()
    }

    fn sum(&mut self) -> Option<(f64, &'a str)> {
        let (mut value, mut unit) = self.product()?;
        loop {
            let sign = if self.take('+') {
                1.0
            } else if self.take('-') {
                -1.0
            } else {
                return Some((value, unit));
            };
            let (other, other_unit) = self.product()?;
            if unit != other_unit {
                return None;
            }
            value = f64::mul_add(sign, other, value);
            unit = other_unit;
        }
    }

    fn product(&mut self) -> Option<(f64, &'a str)> {
        let (mut value, mut unit) = self.operand()?;
        loop {
            if self.take('*') {
                let (other, other_unit) = self.operand()?;
                if !unit.is_empty() && !other_unit.is_empty() {
                    return None;
                }
                value *= other;
                unit = if unit.is_empty() { other_unit } else { unit };
            } else if self.take('/') {
                let (other, other_unit) = self.operand()?;
                if other == 0.0 || !other_unit.is_empty() && other_unit != unit {
                    return None;
                }
                value /= other;
                unit = if other_unit.is_empty() { unit } else { "" };
            } else {
                return Some((value, unit));
            }
        }
    }

    fn operand(&mut self) -> Option<(f64, &'a str)> {
        self.skip_space();
        if let Some(rest) = self.text.strip_prefix("calc(").or_else(|| self.text.strip_prefix('('))
        {
            self.text = rest;
            let result = self.sum()?;
            return self.take(')').then_some(result);
        }
        let sign = usize::from(self.text.starts_with(['-', '+']));
        let end = self.text[sign..]
            .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '%')))
            .map_or(self.text.len(), |n| sign + n);
        let (value, unit) = dimension(&self.text[..end])?;
        self.text = &self.text[end..];
        Some(match (unit, self.rem) {
            ("rem", Some(rem)) => (value * rem, "px"),
            _ => (value, unit),
        })
    }
}

/// The number that a value comes to, such as `calc(0.25rem * 4)`.
pub fn evaluate(text: &str, rem: Option<f64>) -> Option<(f64, &str)> {
    let mut calculation = Calculation { text, rem };
    let result = calculation.operand()?;
    calculation.text.trim().is_empty().then_some(result)
}

/// The value with its calculations done as far as they can be.
pub fn fold(text: &str, rem: Option<f64>) -> String {
    let mut result = String::with_capacity(text.len());
    let mut rest = text;
    let is_part = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '%' | '#');
    while let Some(c) = rest.chars().next() {
        if rest.starts_with("calc(") || rem.is_some() && rest.starts_with('(') {
            let mut end = rest.len();
            walk(&rest[rest.find('(').unwrap_or(0)..], |i, b, depth| {
                if b == b')' && depth == 0 {
                    end = rest.find('(').unwrap_or(0) + i + 1;
                    return true;
                }
                false
            });
            if let Some((value, unit)) = evaluate(&rest[..end], rem) {
                result.push_str(&number(value));
                result.push_str(unit);
                rest = &rest[end..];
                continue;
            }
        }
        if is_part(c) {
            let end = rest.find(|c| !is_part(c)).unwrap_or(rest.len());
            // The name of a function goes with its bracket.
            let end = if end == 4 && rest.starts_with("calc(") { 5 } else { end };
            match evaluate(&rest[..end], rem).filter(|_| rem.is_some()) {
                Some((value, unit)) => {
                    result.push_str(&number(value));
                    result.push_str(unit);
                }
                None => result.push_str(&rest[..end]),
            }
            rest = &rest[end..];
            continue;
        }
        result.push(c);
        rest = &rest[c.len_utf8()..];
    }
    result
}

/// Where in a shadow its color is. None if it cannot be told.
fn shadow_color(shadow: &str) -> Option<(usize, usize)> {
    let (mut lengths, mut unknown, mut unknowns) = (0, None, 0);
    for part in segment(shadow, b' ').into_iter().filter(|part| !part.is_empty()) {
        let start = part.as_ptr().addr() - shadow.as_ptr().addr();
        let place = (start, start + part.len());
        let name = function_name(part);
        if part.starts_with('#')
            || crate::color::is_name(part)
            || name.is_some_and(|name| has_word(COLOR_FUNCTIONS, name))
        {
            return Some(place);
        }
        if matches!(part, "inset" | "inherit" | "initial" | "revert" | "unset") {
        } else if dimension(part).is_some()
            || matches!(name, Some("calc" | "clamp" | "max" | "min" | "--spacing"))
        {
            lengths += 1;
        } else {
            unknown = Some(place);
            unknowns += 1;
        }
    }
    match (lengths, unknowns) {
        (2.., 0) => Some((shadow.len(), shadow.len())),
        (2.., 1) => unknown,
        _ => None,
    }
}

/// The shadows with their colors in a variable that another class can set.
pub fn colored_shadow(value: &str, variable: &str) -> String {
    let shadows =
        segment(value, b',').into_iter().map(str::trim).map(|shadow| match shadow_color(shadow) {
            Some((start, end)) if start == end => format!("{shadow} var({variable}, currentcolor)"),
            Some((start, end)) => {
                format!(
                    "{}var({variable}, {}){}",
                    &shadow[..start],
                    &shadow[start..end],
                    &shadow[end..]
                )
            }
            None => shadow.to_string(),
        });
    shadows.collect::<Vec<_>>().join(", ")
}
