//! The selectors of Angular's components and directives, read like its compiler does (`CssSelector.parse`).
//!
//! What a selector asks for and what an element has are both written as tokens: `button`, `[type]`, `[type=text]` and
//! `.name`. A selector matches if the element has all of its tokens.

/// One alternative of a selector: `button[mat-button]:not([type=submit])`.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Selector {
    pub tokens: Vec<String>,
    /// Those of each `:not()`, of which an element cannot have all.
    pub excluded: Vec<Vec<String>>,
}

impl Selector {
    pub fn parse(text: &str) -> Vec<Selector> {
        parse(text)
    }

    /// Whether it matches an element with these tokens.
    pub fn is_match(&self, tokens: &[String]) -> bool {
        let has_all = |wanted: &[String]| wanted.iter().all(|token| tokens.contains(token));
        has_all(&self.tokens) && !self.excluded.iter().any(|excluded| has_all(excluded))
    }
}

/// The token of an attribute. Values have no case.
pub fn attribute(name: &str, value: &str) -> String {
    if value.is_empty() {
        format!("[{name}]")
    } else {
        format!("[{name}={}]", value.to_lowercase())
    }
}

pub fn class(name: &str) -> String {
    format!(".{}", name.to_lowercase())
}

/// The name of the attribute that a token without a value is for.
pub fn attribute_name(token: &str) -> Option<&str> {
    token.strip_prefix('[')?.strip_suffix(']').filter(|name| !name.contains('='))
}

/// Whether a token is for an element's name.
pub fn is_element(token: &str) -> bool {
    !token.starts_with(['[', '.'])
}

pub fn parse(text: &str) -> Vec<Selector> {
    let mut selectors = Vec::new();
    let mut current = Selector::default();
    let mut is_excluded = false;
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        let mut length = first.len_utf8();
        let mut token = None;
        if rest.starts_with(":not(") {
            current.excluded.push(Vec::new());
            is_excluded = true;
            length = ":not(".len();
        } else if first == ')' {
            is_excluded = false;
        } else if first == ',' {
            selectors.push(std::mem::take(&mut current));
        } else if first == '[' {
            length = rest.find(']').map_or(rest.len(), |end| end + 1);
            let written = rest[1..length].trim_end_matches(']');
            let (name, value) = written.split_once('=').unwrap_or((written, ""));
            // `\$` is a `$` in the name.
            token = Some(attribute(&name.replace('\\', ""), value.trim_matches(['"', '\''])));
        } else {
            let prefix = usize::from(matches!(first, '.' | '#'));
            let name = &rest[prefix..];
            let name = &name[..name.find(|c| !is_word(c)).unwrap_or(name.len())];
            if !name.is_empty() {
                length = prefix + name.len();
                token = Some(match first {
                    '.' => class(name),
                    '#' => attribute("id", name),
                    _ => name.to_string(),
                });
            }
        }
        if let Some(token) = token {
            let tokens = match current.excluded.last_mut() {
                Some(tokens) if is_excluded => tokens,
                _ => &mut current.tokens,
            };
            tokens.push(token);
        }
        rest = &rest[length..];
    }
    selectors.push(current);
    selectors.retain(|selector| !selector.tokens.is_empty() || !selector.excluded.is_empty());
    selectors
}

/// Like Angular's, without letters such as `é`.
fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '-' | '_')
}
