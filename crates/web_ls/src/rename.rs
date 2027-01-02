//! Renames in component files, whose templates write some names in forms of their own.

use tsrs_lsp::extension::Dispatch;
use tsrs_lsproto::{self as lsproto, Error, Json, Method, RequestMessage, Value};
use web_index::is_plain_script;
use web_mapper::{Events, Outside, camelize, capitalize, events, is_native};
use web_syntax::Span;
use web_syntax::markup::{self, Language};

use crate::Workspace;
use crate::angular::rename::IN_PACKAGE;
use crate::angular::rename::Target;
use crate::document::Document;
use crate::features::failed;
use crate::imports::imports;

fn placeholder(range: lsproto::Range, name: &str) -> lsproto::PrepareRenameResponse {
    lsproto::PrepareRenameResponse {
        prepare_rename_placeholder: Some(lsproto::PrepareRenamePlaceholder {
            range,
            placeholder: name.to_string(),
        }),
        ..Default::default()
    }
}

/// The renames that do not start with what the language service finds at the position.
pub fn dispatch(
    workspace: &Workspace,
    path: &str,
    req: &RequestMessage,
) -> Result<Option<Dispatch>, Error> {
    let (position, new_name) = match req.method {
        Method::TEXT_DOCUMENT_PREPARE_RENAME => {
            let params = req.unmarshal_params::<lsproto::PrepareRenameParams>()?;
            (params.position, None)
        }
        Method::TEXT_DOCUMENT_RENAME => {
            let params = req.unmarshal_params::<lsproto::RenameParams>()?;
            (params.position, Some(params.new_name))
        }
        _ => return Ok(None),
    };
    let request = |uri: &lsproto::DocumentUri, position: lsproto::Position, new_name: &str| {
        let mut params = lsproto::RenameParams::default();
        params.text_document.uri = uri.clone();
        params.position = position;
        params.new_name = new_name.to_string();
        Box::new(RequestMessage {
            id: req.id.clone(),
            method: req.method,
            params: Some(params.to_json()),
            ..Default::default()
        })
    };
    let Some(target) = workspace.angular_name(path, position).map_err(failed)? else {
        return Ok(None);
    };
    if let Some(member) = target.member(workspace) {
        let name = new_name.as_deref().unwrap_or(target.name());
        let message = request(&member.uri, member.range.start, name);
        let is_prepared = new_name.is_none();
        // `finish` needs the texts again.
        let texts = workspace.clone();
        let restore = move |result: Value| {
            drop(texts);
            if is_prepared && !matches!(result, Value::Null) {
                placeholder(target.range, target.name()).to_json()
            } else {
                result
            }
        };
        return Ok(Some(Dispatch::Redirect(message, Some(Box::new(restore)))));
    }
    let workspace = workspace.clone();
    Ok(Some(Dispatch::Respond(Box::new(move || {
        let new_name = new_name.as_deref().map(str::trim);
        let rename = |target: &Target, name: &str| {
            workspace.rename_angular_name(target, name).map_err(failed)
        };
        let edit = rename(&target, new_name.unwrap_or(target.name()))?;
        Ok(if new_name.is_some() {
            lsproto::RenameResponse { workspace_edit: Some(edit) }.to_json()
        } else {
            placeholder(target.range, target.name()).to_json()
        })
    }))))
}

/// Completes the edits of the language service. The error says why the rename would break something.
pub fn finish(
    workspace: &Workspace,
    uri: &lsproto::DocumentUri,
    edit: &mut lsproto::WorkspaceEdit,
) -> Result<(), String> {
    let is_packaged = |uri: &lsproto::DocumentUri| uri.0.contains("/node_modules/");
    workspace.index.wait_until_scanned();
    // An object can have the names of a package's type, and a class the methods of its interface.
    if !is_packaged(uri) && edit.changes.iter().flatten().any(|(uri, _)| is_packaged(uri)) {
        return Err(IN_PACKAGE.to_string());
    }
    adjust(workspace, edit);
    workspace.complete_names(edit)?;
    for (uri, edits) in workspace.until_cancelled(edit.changes.iter_mut().flatten()) {
        let document = crate::path_of(uri).and_then(|path| {
            if is_plain_script(&path) {
                return Some(workspace.other_document(&path, workspace.index.text(&path)?));
            }
            workspace.document(&path).filter(|own| own.language == Some(Language::Vue))
        });
        if let Some(document) = document {
            check_events(workspace, &document, edits)?;
        }
        let mut ranges: Vec<_> = edits.iter().map(|edit| edit.range).collect();
        let key = |position: lsproto::Position| (position.line, position.character);
        ranges.sort_by_key(|range| (key(range.start), key(range.end)));
        if ranges.windows(2).any(|pair| key(pair[0].end) > key(pair[1].start)) {
            return Err("You cannot rename this element.".to_string());
        }
    }
    Ok(())
}

/// The listeners for the events of `defineEmits` are not connected with it.
fn check_events(
    workspace: &Workspace,
    document: &Document,
    edits: &[lsproto::TextEdit],
) -> Result<(), String> {
    let text = &*document.text;
    let is_component = document.language == Some(Language::Vue);
    let mut declared = None;
    for edit in edits {
        let (start, end) = offsets(document, edit.range);
        if is_component && text[..start].ends_with("v-model:") {
            return Err(format!("'v-model:{}' also needs an event.", &text[start..end]));
        }
        let name = text[start..end].trim_matches(['"', '\'']);
        let files = workspace.until_cancelled(workspace.index.files_with_extension(".vue"));
        let files = files.filter_map(|path| Some((workspace.index.text(&path)?, path)));
        // Most names are not of events, and to read what the scripts declare takes longer.
        let pages: Vec<_> = files.filter(|(text, _)| has_listener(text, name)).collect();
        if pages.is_empty() {
            continue;
        }
        let declared = declared.get_or_insert_with(|| events(text, is_component));
        let owners = declared.iter().filter(|own| own.names.iter().any(|own| own.contains(&start)));
        for component in components_with(workspace, &document.path, owners) {
            for (text, path) in &pages {
                if listens(workspace, path, text, name, &component) {
                    return Err(format!("'{name}' is an event that {path} listens to."));
                }
            }
        }
    }
    Ok(())
}

/// The components that have the events of a script, also through types of other files.
fn components_with<'a>(
    workspace: &Workspace,
    path: &str,
    owners: impl Iterator<Item = &'a Events>,
) -> Vec<String> {
    let mut components = Vec::new();
    let mut types = Vec::new();
    for own in owners {
        match &own.owner {
            None => components.push(path.to_string()),
            Some(name) => types.push((name.clone(), path.to_string())),
        }
    }
    if types.is_empty() {
        return components;
    }
    let index = &workspace.index;
    let mut files: Vec<String> =
        index.files_with_extension(".vue").iter().map(ToString::to_string).collect();
    files.extend(index.plain_scripts().iter().map(ToString::to_string));
    files.retain(|path| !path.contains("/node_modules/"));
    let mut next = 0;
    while let Some((name, from)) = types.get(next).cloned() {
        next += 1;
        for path in files.iter().filter(|path| **path != from) {
            let Some(text) = index.text(path).filter(|text| text.contains(&*name)) else {
                continue;
            };
            for own in events(&text, !is_plain_script(path)) {
                let is_from =
                    |own: &Outside| own.name == name && !is_another(workspace, path, own, &from);
                if !own.outside.iter().any(is_from) {
                    continue;
                }
                match own.owner {
                    None => components.push(path.clone()),
                    Some(name) => {
                        let found = (name, path.clone());
                        if !types.contains(&found) {
                            types.push(found);
                        }
                    }
                }
            }
        }
    }
    components
}

/// Whether a script imports a type of this name that another file than `from` declares.
fn is_another(workspace: &Workspace, path: &str, own: &Outside, from: &str) -> bool {
    workspace.module(path, &own.specifier).is_some_and(|(file, text)| {
        file != from
            && events(&text, !is_plain_script(&file))
                .iter()
                .any(|declared| declared.owner.as_ref() == Some(&own.name))
    })
}

/// Whether the attribute listens to the event. `v-model:name` does to `update:name`.
fn is_listener(attribute: &str, event: &str) -> bool {
    let is_name = |own: &str, name: &str| {
        camelize(own.split('.').next().unwrap_or_default()) == camelize(name)
    };
    if let Some(own) = attribute.strip_prefix('@').or_else(|| attribute.strip_prefix("v-on:")) {
        return is_name(own, event);
    }
    let model = event.strip_prefix("update:");
    model.zip(attribute.strip_prefix("v-model")).is_some_and(|(name, own)| {
        match own.strip_prefix(':') {
            Some(own) => is_name(own, name),
            None => name == "modelValue" && (own.is_empty() || own.starts_with('.')),
        }
    })
}

/// Whether the text can have a listener for the event.
fn has_listener(text: &str, event: &str) -> bool {
    ["@", "v-on:", "v-model"].iter().any(|mark| {
        text.match_indices(mark).any(|(at, _)| {
            let own = &text[at..];
            let is_end = |c: char| c.is_whitespace() || matches!(c, '=' | '>' | '/');
            is_listener(&own[..own.find(is_end).unwrap_or(own.len())], event)
        })
    })
}

/// Whether an element that can be the component has a listener for the event.
fn listens(workspace: &Workspace, path: &str, text: &str, event: &str, component: &str) -> bool {
    let imported = imports(text);
    markup::parse(text, Language::Vue).elements.iter().any(|element| {
        let tag = element.tag.text(text);
        let mut attributes = element.attributes.iter();
        if !attributes.any(|own| is_listener(own.name.text(text), event)) || is_native(tag) {
            return false;
        }
        let camel = camelize(tag);
        let names = [tag, &camel, &capitalize(&camel)];
        let own = names.iter().find(|name| imported.iter().any(|(own, _)| own == *name));
        match own {
            // One whose declaration is not known can be this one.
            Some(name) => workspace
                .declared(path, name)
                .is_none_or(|own| *own.file == *component || !own.file.ends_with(".vue")),
            None => true,
        }
    })
}

fn adjust(workspace: &Workspace, edit: &mut lsproto::WorkspaceEdit) {
    for (uri, edits) in workspace.until_cancelled(edit.changes.iter_mut().flatten()) {
        adjust_file(workspace, uri, edits.iter_mut());
    }
    for change in edit.document_changes.iter_mut().flatten() {
        if let Some(change) = &mut change.text_document_edit {
            let edits = change.edits.iter_mut().filter_map(|edit| edit.text_edit.as_mut());
            adjust_file(workspace, &change.text_document.uri, edits);
        }
    }
}

fn adjust_file<'e>(
    workspace: &Workspace,
    uri: &lsproto::DocumentUri,
    edits: impl Iterator<Item = &'e mut lsproto::TextEdit>,
) {
    let Some(path) = crate::path_of(uri) else {
        return;
    };
    // Whether the template's names are written as properties of the component.
    let has_context = match path.rsplit_once('.') {
        Some((_, "vue" | "html" | "ts")) => true,
        Some((_, "svelte" | "astro")) => false,
        _ => return,
    };
    let Some(document) = workspace.document(&path) else {
        return;
    };
    let is_script = matches!(path.rsplit_once('.'), Some((_, "ts")));
    let mut shorthands = None;
    for edit in edits {
        if is_script && !in_inline_template(&document, edit.range) {
            let shorthands = shorthands
                .get_or_insert_with(|| web_mapper::host_shorthands(&document.path, &document.text));
            let (start, end) = offsets(&document, edit.range);
            if shorthands.contains(&web_mapper::Span::new(start, end))
                && !edit.new_text.contains(':')
            {
                edit.new_text = format!("{}: {}", &document.text[start..end], edit.new_text);
            }
            continue;
        }
        if has_context {
            hyphenate(&document, edit);
            shorthand_property(&document, edit);
        } else {
            shorthand_attribute(&document, edit);
        }
    }
}

pub fn offsets(document: &Document, range: lsproto::Range) -> (usize, usize) {
    (document.offset(range.start) as usize, document.offset(range.end) as usize)
}

/// Whether the range is in the template string of an Angular component.
pub fn in_inline_template(document: &Document, range: lsproto::Range) -> bool {
    let before = &document.text[..offsets(document, range).0];
    let Some(property) = before.rfind("template:") else {
        return false;
    };
    let value = before[property + "template:".len()..].trim_start();
    value
        .chars()
        .next()
        .is_some_and(|quote| matches!(quote, '`' | '"' | '\'') && !value[1..].contains(quote))
}

/// `<my-item>` and `:my-title` stay in this form.
fn hyphenate(document: &Document, edit: &mut lsproto::TextEdit) {
    let (start, end) = offsets(document, edit.range);
    let old = &document.text[start..end];
    let is_hyphenated = old.contains('-')
        && old.chars().all(|c| c == '-' || c.is_alphanumeric() && !c.is_uppercase());
    if !is_hyphenated {
        return;
    }
    let mut text = String::with_capacity(edit.new_text.len() + 4);
    for c in edit.new_text.chars() {
        if c.is_uppercase() {
            if !text.is_empty() {
                text.push('-');
            }
            text.extend(c.to_lowercase());
        } else {
            text.push(c);
        }
    }
    edit.new_text = text;
}

/// `{ name }` in a template, where the translated code has a longer form.
fn shorthand_property(document: &Document, edit: &mut lsproto::TextEdit) {
    let (start, end) = offsets(document, edit.range);
    let text = &*document.text;
    let old = &text[start..end];
    // `{{{ name }}}` is the text `{{ name }}` of a message, which is translated as an object.
    if text[..start].trim_end().ends_with("{{{")
        && let Some((_, new)) = edit.new_text.split_once(": ")
    {
        edit.new_text = new.to_string();
        return;
    }
    let is_name = |name: &str| name.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '$'));
    if !is_name(old) || !is_name(&edit.new_text) {
        return;
    }
    let (before, after) = (text[..start].trim_end(), text[end..].trim_start());
    if !before.ends_with(['{', ',']) || !after.starts_with(['}', ',']) {
        return;
    }
    // Scripts are not translated.
    let in_script =
        before.rfind("<script").is_some_and(|script| !before[script..].contains("</script"));
    // The bracket around the name is of an object, not of a call, an array or an interpolation.
    let mut depth = 0;
    let open = before.bytes().rposition(|byte| match byte {
        b')' | b']' | b'}' => {
            depth += 1;
            false
        }
        b'(' | b'[' | b'{' if depth > 0 => {
            depth -= 1;
            false
        }
        b'(' | b'[' | b'{' => true,
        _ => false,
    });
    let is_object = open.is_some_and(|open| {
        before[open..].starts_with('{') && !before[..open].ends_with(['{', '$'])
    });
    if is_object && !in_script {
        edit.new_text = format!("{old}: {}", edit.new_text);
    }
}

/// The attribute `{name}` is short for `name={name}`, not a property of an object.
fn shorthand_attribute(document: &Document, edit: &mut lsproto::TextEdit) {
    let (start, end) = offsets(document, edit.range);
    let text = &*document.text;
    // The edit gives the property its name: `old: new` or, for the property itself, `new: old`.
    let Some((key, value)) = edit.new_text.split_once(": ") else {
        return;
    };
    let before = text[..start].trim_end();
    let after = text[end..].trim_start();
    let Some(outside) = before.strip_suffix('{') else {
        return;
    };
    // Between the attributes of an element, and not in one.
    let at = outside.len() as u32;
    let is_attribute = after.starts_with('}')
        && outside.ends_with(char::is_whitespace)
        && !outside.trim_end().ends_with(['(', ',', '{', '=', ':', '[', '?', '|', '&', '.'])
        && document.language.is_some_and(|language: Language| {
            markup::parse(text, language).elements.iter().any(|element| {
                let is_in = |span: &Span| span.start < at && at < span.end;
                is_in(&element.open)
                    && !element
                        .attributes
                        .iter()
                        .any(|own| own.value.iter().chain(&own.braces).any(is_in))
            })
        });
    if !is_attribute {
        return;
    }
    edit.new_text = format!("{key}={{{value}}}");
    let close = text.len() - after.len() + 1;
    edit.range = document.range(Span::new(outside.len(), close));
}
