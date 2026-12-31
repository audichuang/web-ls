//! What `theme(…)` stands for: a variable, or a path as version 3 had them.

use std::fmt::Write as _;

use super::design::Design;
use super::table::table;
use super::value;

/// Namespaces of the theme that have another name since version 4.
const RENAMED: &[(&str, &str)] = &[
    ("animation", "animate"),
    ("aspectRatio", "aspect"),
    ("borderRadius", "radius"),
    ("boxShadow", "shadow"),
    ("colors", "color"),
    ("containers", "container"),
    ("fontFamily", "font"),
    ("fontSize", "text"),
    ("letterSpacing", "tracking"),
    ("lineHeight", "leading"),
    ("maxWidth", "container"),
    ("screens", "breakpoint"),
    ("transitionTimingFunction", "ease"),
];

/// The names in a path of the theme: `spacing[1.5]` has two.
fn names_of(path: &str) -> Vec<&str> {
    let mut names = Vec::new();
    for (i, part) in path.split('[').enumerate() {
        let (inner, rest) =
            if i == 0 { ("", part) } else { part.split_once(']').unwrap_or((part, "")) };
        names.push(inner);
        names.extend(rest.split('.'));
    }
    names.retain(|name| !name.is_empty());
    names
}

/// Whether `theme(colors.red.500)` has a value: the theme of version 3 has it, or a variable of the project can be it.
pub fn has_path(path: &str, design: &Design) -> bool {
    let names = names_of(path);
    let Some((first, rest)) = names.split_first() else {
        return true;
    };
    let written: Vec<String> = rest
        .iter()
        .map(|name| if name.contains('.') { format!("[{name}]") } else { (*name).to_string() })
        .collect();
    let written = written.join(".");
    let start = format!("--{first}");
    let end = format!("-{}", rest.join("-").replace('.', "_"));
    table().old_paths.iter().any(|(names, paths)| {
        value::has_word(names, first) && paths.split(' ').any(|path| path == written)
    }) || design.theme.variables().any(|variable| {
        if rest.is_empty() {
            variable.starts_with(&start)
        } else {
            variable.replace('.', "_").ends_with(&end)
                && (*first != "colors" || variable.starts_with("--color-"))
        }
    })
}

/// How far the end of a path is looked for, in characters.
const MAX_PATH: usize = 1000;

/// The path that `theme(` has, from its start.
pub fn path_of(arguments: &str) -> Option<&str> {
    let (mut depth, mut quote, mut comma) = (0, None, None);
    let end = arguments.char_indices().take(MAX_PATH).find_map(|(i, c)| {
        match c {
            _ if quote.is_some() => quote = quote.filter(|quote| *quote != c),
            '"' | '\'' => quote = Some(c),
            '(' => depth += 1,
            ')' if depth == 0 => return Some(i),
            ')' => depth -= 1,
            ',' if depth == 0 => comma = comma.or(Some(i)),
            _ => {}
        }
        None
    })?;
    // An opacity can follow it.
    let path = arguments[..comma.unwrap_or(end)].trim();
    // `--theme(--color-red-500 inline)`
    let path = if path.starts_with("--") { path.split(' ').next()? } else { path };
    let path = path.trim_matches(['"', '\'']);
    Some(path.split('/').next().unwrap_or_default().trim().trim_matches(['"', '\'']))
}

/// A value with what its `theme(…)` stands for. None if the theme does not have it, so there is no such class.
pub fn with_theme(text: &str, design: &Design) -> Option<String> {
    let mut result = String::new();
    let mut rest = text;
    while let Some((before, call)) = rest.split_once("theme(") {
        let before = before.strip_suffix("--").unwrap_or(before);
        result.push_str(before);
        let end = call.find(')')?;
        let path = path_of(call)?;
        let opacity = call[..end].split_once('/').map(|(_, opacity)| opacity.trim());
        let value = match names_of(path).split_first() {
            _ if path.starts_with("--") => Some(design.theme.value(path)?.to_string()),
            Some((first, names)) => {
                let namespace =
                    RENAMED.iter().find(|(old, _)| old == first).map_or(*first, |(_, new)| new);
                let variable = format!("--{namespace}-{}", names.join("-"));
                design.theme.value(&variable).map(str::to_string)
            }
            None => None,
        };
        match (value, opacity) {
            (Some(value), Some(opacity)) => {
                let _ = write!(result, "color-mix(in oklab, {value} {opacity}, transparent)");
            }
            (Some(value), None) => result.push_str(&value),
            (None, _) if has_path(path, design) => {
                result.push_str("theme(");
                result.push_str(&call[..=end]);
            }
            (None, _) => return None,
        }
        rest = &call[end + 1..];
    }
    result.push_str(rest);
    Some(result)
}
