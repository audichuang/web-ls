//! What is not code in scripts and expressions: strings, comments and regular expressions.

/// The end of the string, comment or regular expression that starts at `pos`, if one does. What is still being written
/// ends with its line, or with the text.
pub fn skip(source: &str, pos: usize) -> Option<usize> {
    if source.as_bytes().get(pos) == Some(&b'`') {
        return Some(template_end(source, pos));
    }
    skip_simple(source, pos)
}

fn skip_simple(source: &str, pos: usize) -> Option<usize> {
    let bytes = source.as_bytes();
    match *bytes.get(pos)? {
        quote @ (b'"' | b'\'') => {
            let mut end = pos + 1;
            while let Some(&byte) = bytes.get(end) {
                match byte {
                    b'\n' => return Some(end),
                    b'\\' if bytes[end..].starts_with(b"\\\r\n") => end += 2,
                    b'\\' => end += 1,
                    _ if byte == quote => return Some(end + 1),
                    _ => {}
                }
                end += 1;
            }
            Some(bytes.len())
        }
        b'/' if bytes.get(pos + 1) == Some(&b'/') => Some(line_end(bytes, pos)),
        b'/' if bytes.get(pos + 1) == Some(&b'*') => {
            let end = memchr::memmem::find(&bytes[pos + 2..], b"*/");
            Some(end.map_or(bytes.len(), |length| pos + 2 + length + 2))
        }
        b'/' if is_after_value(&source[..pos], true) => None,
        b'/' => Some(closed_pattern_end(bytes, pos).unwrap_or_else(|| line_end(bytes, pos))),
        _ => None,
    }
}

fn line_end(bytes: &[u8], pos: usize) -> usize {
    memchr::memchr(b'\n', &bytes[pos..]).map_or(bytes.len(), |length| pos + length)
}

fn template_end(source: &str, mut pos: usize) -> usize {
    let bytes = source.as_bytes();
    // The template strings, and the braces in their substitutions, that are open.
    let mut open = Vec::new();
    while let Some(&byte) = bytes.get(pos) {
        if open.last() == Some(&b'`') {
            match byte {
                b'\\' => pos += 1,
                b'`' => {
                    open.pop();
                }
                b'$' if bytes.get(pos + 1) == Some(&b'{') => {
                    open.push(b'{');
                    pos += 1;
                }
                _ => {}
            }
        } else {
            match byte {
                b'`' | b'{' => open.push(byte),
                b'}' => {
                    open.pop();
                }
                _ => {
                    if let Some(end) = skip_simple(source, pos) {
                        pos = end;
                        continue;
                    }
                }
            }
        }
        pos += 1;
        if open.is_empty() {
            return pos;
        }
    }
    bytes.len()
}

/// The end of the regular expression that starts with the `/` at `pos`, with its flags. None for a division and for one
/// that is not closed on its line. `code` starts where the script or expression does.
pub fn pattern_end(code: &str, pos: usize) -> Option<usize> {
    if is_after_value(&code[..pos], true) { None } else { closed_pattern_end(code.as_bytes(), pos) }
}

/// `pattern_end` by the rules of Angular's lexer, for which `new` and the like are names.
pub fn angular_pattern_end(code: &str, pos: usize) -> Option<usize> {
    if is_after_value(&code[..pos], false) {
        None
    } else {
        closed_pattern_end(code.as_bytes(), pos)
    }
}

fn closed_pattern_end(code: &[u8], pos: usize) -> Option<usize> {
    let mut is_in_set = false;
    let mut end = pos + 1;
    loop {
        match *code.get(end)? {
            b'\n' => return None,
            b'\\' if code.get(end + 1) != Some(&b'\n') => end += 1,
            b'[' => is_in_set = true,
            b']' => is_in_set = false,
            b'/' if !is_in_set => break,
            _ => {}
        }
        end += 1;
    }
    end += 1;
    Some(end + code[end..].iter().take_while(|byte| byte.is_ascii_alphabetic()).count())
}

/// Whether the code ends with a value, so that a `/` after it divides that. A keyword is none if the code `has_keywords`.
pub fn is_after_value(code: &str, has_keywords: bool) -> bool {
    let mut before = code.trim_end();
    loop {
        // `value! / 2`, but `!/a/.test(value)`
        before = if let Some(rest) = before.strip_suffix('!') {
            rest
        } else if let Some(comment) = before.strip_suffix("*/").and_then(|rest| rest.rfind("/*")) {
            &before[..comment]
        } else {
            break;
        }
        .trim_end();
    }
    let is_word = |c: char| {
        c.is_ascii_alphanumeric() || matches!(c, '_' | '$') || !c.is_ascii() && !c.is_whitespace()
    };
    let rest = before.trim_end_matches(is_word);
    let word = &before[rest.len()..];
    if word.is_empty() {
        return before.ends_with([')', ']', '}', '"', '\'', '`'])
            || before.ends_with("++")
            || before.ends_with("--");
    }
    let is_keyword = has_keywords
        && matches!(
            word,
            "return"
                | "typeof"
                | "case"
                | "in"
                | "instanceof"
                | "void"
                | "delete"
                | "do"
                | "else"
                | "throw"
                | "new"
                | "yield"
                | "await"
        );
    !is_keyword || rest.ends_with('.')
}

/// Where `needle` is in the code of a script, and not in a string, a comment or a regular expression.
pub fn find_in_code(source: &str, needle: &str) -> Vec<usize> {
    let bytes = source.as_bytes();
    let mut found = Vec::new();
    let Some(last) = memchr::memmem::rfind(bytes, needle.as_bytes()) else {
        return found;
    };
    // The open parentheses, and whether each is that of a condition: `if (a) /b/.test(c)` has no division.
    let mut open = Vec::new();
    let mut condition_end = None;
    // The end of the code before, without spaces and comments.
    let mut code_end = 0;
    let mut pos = 0;
    while pos <= last {
        let byte = bytes[pos];
        let is_comment = byte == b'/' && matches!(bytes.get(pos + 1), Some(b'/' | b'*'));
        let end = if byte == b'/' && !is_comment {
            let is_pattern =
                condition_end == Some(code_end) || !is_after_value(&source[..code_end], true);
            is_pattern
                .then(|| closed_pattern_end(bytes, pos).unwrap_or_else(|| line_end(bytes, pos)))
        } else {
            skip(source, pos)
        };
        if let Some(end) = end {
            if !is_comment {
                code_end = end;
            }
            pos = end;
            continue;
        }
        if !byte.is_ascii_whitespace() {
            code_end = pos + 1;
        }
        match byte {
            b'(' => {
                let before = source[..pos].trim_end();
                open.push(["if", "while", "for"].iter().any(|word| {
                    before.strip_suffix(word).is_some_and(|rest| {
                        !rest.ends_with(|c: char| {
                            c.is_alphanumeric() || matches!(c, '_' | '$' | '.')
                        })
                    })
                }));
            }
            b')' if open.pop() == Some(true) => condition_end = Some(pos + 1),
            _ => {}
        }
        if bytes[pos..].starts_with(needle.as_bytes()) {
            found.push(pos);
        }
        pos += 1;
    }
    found
}
