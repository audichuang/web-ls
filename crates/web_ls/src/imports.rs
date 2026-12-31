//! The import declarations of a script: what they bind, and the edits that add to them.

/// The names that import declarations bind, with what they import from.
pub fn imports(script: &str) -> Vec<(&str, &str)> {
    imported(script).into_iter().map(|own| (own.name, own.specifier)).collect()
}

/// A name that a script imports.
pub struct Imported<'a> {
    /// What the script calls it.
    pub name: &'a str,
    /// The name that the module exports it with: `default` and `*`, too.
    pub original: &'a str,
    pub specifier: &'a str,
    /// Where the declaration starts.
    pub start: usize,
}

pub fn imported(script: &str) -> Vec<Imported<'_>> {
    let mut found = Vec::new();
    let mut rest = script;
    while let Some(at) = rest.find("import") {
        let is_start = rest[..at].trim_end_matches([' ', '\t']).ends_with(['\n', ';', '>'])
            || rest[..at].trim().is_empty();
        let start = script.len() - rest.len() + at;
        rest = &rest[at + "import".len()..];
        if !is_start || !rest.starts_with([' ', '{', '*']) {
            continue;
        }
        let Some((clause, after)) = rest.split_once(" from ").or_else(|| rest.split_once("}from"))
        else {
            break;
        };
        // Another statement: `import "./a.css"`.
        if clause.contains([';', '"', '\'', '(']) {
            continue;
        }
        let after = after.trim_start();
        let Some(quote) = after.chars().next().filter(|c| matches!(c, '"' | '\'')) else {
            continue;
        };
        let specifier = after[1..].split(quote).next().unwrap_or_default();
        let is_type = clause.trim_start().starts_with("type ");
        let (default, named) = clause.split_once('{').unwrap_or((clause, ""));
        for (is_default, names) in [(true, default), (false, named)] {
            for name in names.split([',', '}']).map(str::trim) {
                if name.is_empty() || is_type {
                    continue;
                }
                let name = name.trim_start_matches("type ");
                let (original, name) = name.split_once(" as ").unwrap_or((name, name));
                let original = match original.trim() {
                    "*" => "*",
                    _ if is_default => "default",
                    original => original,
                };
                found.push(Imported { name: name.trim(), original, specifier, start });
            }
        }
        rest = after;
    }
    found
}

/// An offset with the text to insert there.
pub type Insertion = (usize, String);

/// Adds a name to the list between two offsets, in the form of the list. None if a comment is in the way.
pub fn append(text: &str, start: usize, end: usize, name: &str) -> Option<Insertion> {
    let used = text[start..end].trim_end();
    if used.trim_start().is_empty() {
        return Some((start, name.to_string()));
    }
    let last = used.rsplit('\n').next().unwrap_or(used);
    if last.contains("//") {
        return None;
    }
    let indent = &last[..last.len() - last.trim_start().len()];
    let added = match (used.contains('\n'), used.ends_with(',')) {
        (true, true) => format!("\n{indent}{name},"),
        (true, false) => format!(",\n{indent}{name}"),
        (false, true) => format!(" {name}"),
        (false, false) => format!(", {name}"),
    };
    Some((start + used.len(), added))
}

/// The names between the braces of a declaration that imports values from `specifier`.
fn names_from(script: &str, specifier: &str) -> Option<(usize, usize)> {
    ['"', '\''].iter().find_map(|quote| {
        script.match_indices(&format!("{quote}{specifier}{quote}")).find_map(|(at, _)| {
            let before = script[..at].trim_end().strip_suffix("from")?.trim_end();
            let before = before.strip_suffix('}')?;
            let open = before.rfind('{')?;
            let import = before[..open].rfind("import")? + "import".len();
            let clause = &before[import..open];
            let is_own = !clause.contains(['"', '\'', ';']) && !clause.trim().starts_with("type");
            is_own.then_some((open + 1, before.len()))
        })
    })
}

/// Where and how a script imports, found once for everything that can be added.
pub struct Imports<'a> {
    script: &'a str,
    quote: char,
    offset: usize,
    before: String,
    after: &'static str,
}

/// The quote that the imports of a document use.
pub fn quote_of(text: &str) -> char {
    if text.contains("from \"") || !text.contains("from '") { '"' } else { '\'' }
}

impl<'a> Imports<'a> {
    pub fn new(script: &'a str, quote: char) -> Imports<'a> {
        // After the last import, in the form of that one.
        let mut last = None;
        let mut offset = 0;
        let mut is_open = false;
        for line in script.split_inclusive('\n') {
            let trimmed = line.trim();
            is_open |= trimmed.starts_with("import ") || trimmed.starts_with("import{");
            offset += line.len();
            if is_open && trimmed.trim_end_matches(';').ends_with(['"', '\'']) {
                last = Some((offset, line));
                is_open = false;
            }
        }
        let first = script.lines().find(|line| !line.trim().is_empty()).unwrap_or_default();
        let model = last.map_or(first, |(_, line)| line);
        let indent = &model[..model.len() - model.trim_start().len()];
        let has_semicolon = last.is_none_or(|(_, line)| line.trim_end().ends_with(';'));
        let (offset, is_new_line) = match last {
            Some((offset, line)) => (offset, line.ends_with('\n')),
            None if script.starts_with('\n') => (1, true),
            None => (0, false),
        };
        let line_break = if is_new_line { "" } else { "\n" };
        Imports {
            script,
            quote,
            offset,
            before: format!("{line_break}{indent}"),
            after: match (has_semicolon, is_new_line || last.is_none()) {
                (true, true) => ";\n",
                (true, false) => ";",
                (false, true) => "\n",
                (false, false) => "",
            },
        }
    }

    /// Imports the name, with the others from the same module if there are any.
    pub fn add(&self, name: &str, specifier: &str, is_named: bool) -> Insertion {
        if is_named
            && let Some((start, end)) = names_from(self.script, specifier)
            && let Some(insertion) = append(self.script, start, end, name)
        {
            return insertion;
        }
        let statement = statement(name, specifier, is_named, self.quote);
        (self.offset, format!("{}{statement}{}", self.before, self.after))
    }
}

pub fn statement(name: &str, specifier: &str, is_named: bool, quote: char) -> String {
    let binding = if is_named { format!("{{ {name} }}") } else { name.to_string() };
    format!("import {binding} from {quote}{specifier}{quote}")
}

/// The path of a file as a specifier in the files of `directory`.
pub fn relative_path(directory: &str, path: &str) -> String {
    let from: Vec<&str> = directory.split('/').filter(|part| !part.is_empty()).collect();
    let to: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    let shared = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let up = "../".repeat(from.len() - shared);
    format!("{}{}", if up.is_empty() { "./" } else { &up }, to[shared..].join("/"))
}
