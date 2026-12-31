//! The scripts in HTML files.
//!
//! The TypeScript server gets them as a document of its own: the HTML with everything but the scripts blank, so that
//! positions are the same in both. Its name starts with a dot, which keeps it out of what projects include.

use tsrs_core::json::JsonMap;
use tsrs_lsproto::{self as lsproto, DocumentUri, Json, Method, RequestMessage, Value};
use web_syntax::markup::{self, Language};
use web_syntax::{PositionEncoding, Span};

use crate::Workspace;
use crate::check;
use crate::document::Document;

/// The contents of the scripts, if there are any.
pub fn contents(text: &str) -> Vec<Span> {
    if !text.contains("<script") && !text.contains("<SCRIPT") {
        return Vec::new();
    }
    let tree = markup::parse(text, Language::Html);
    tree.elements
        .iter()
        .filter(|element| element.tag.text(text).eq_ignore_ascii_case("script"))
        .filter(|element| {
            let kind = element.attributes.iter().find(|a| a.name.text(text) == "type");
            let kind = kind.and_then(|kind| kind.value).map_or("", |value| value.text(text));
            // Others are data or templates: `importmap`, `application/json`, `text/template`.
            matches!(kind, "" | "module") || kind.ends_with("javascript") || kind == "text/babel"
        })
        .filter_map(|element| {
            let close = element.close?;
            // Before `</`.
            Some(Span { start: element.open.end, end: close.start - 2 })
        })
        .filter(|span| !span.text(text).trim().is_empty())
        .collect()
}

/// The HTML with only its scripts.
fn blank(text: &str, scripts: &[Span], encoding: PositionEncoding) -> String {
    let mut result = String::with_capacity(text.len());
    let mut at = 0;
    for span in scripts {
        blank_part(&text[at..span.start as usize], encoding, &mut result, at > 0);
        // Browsers read `<!--` as `//`, and `-->` at the start of a line. In a module neither is a comment.
        for line in span.text(text).split_inclusive('\n') {
            let code = line.trim_start();
            if code.starts_with("-->") {
                result.push_str(&line.replacen("-->", "// ", 1));
            } else {
                result.push_str(&line.replace("<!--", "// -"));
            }
        }
        at = span.end as usize;
    }
    blank_part(&text[at..], encoding, &mut result, at > 0);
    result
}

fn blank_part(part: &str, encoding: PositionEncoding, result: &mut String, after_script: bool) {
    for (i, c) in part.char_indices() {
        match c {
            '\n' | '\r' => result.push(c),
            // The `<` of the closing tag: scripts do not continue each other's statements.
            _ if i == 0 && after_script => result.push(';'),
            _ => {
                let width = match encoding {
                    PositionEncoding::Utf8 => c.len_utf8(),
                    PositionEncoding::Utf16 => c.len_utf16(),
                };
                result.extend(std::iter::repeat_n(' ', width));
            }
        }
    }
}

/// `file:///p/index.html` -> `file:///p/.index.html.js`
pub fn uri_of(uri: &DocumentUri) -> DocumentUri {
    let (directory, name) = uri.0.rsplit_once('/').unwrap_or(("", &uri.0));
    DocumentUri(format!("{directory}/.{name}.js"))
}

/// Whether it is the path of the scripts of an HTML file.
pub fn is_of_html(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or_default();
    name.starts_with('.') && (name.ends_with(".html.js") || name.ends_with(".htm.js"))
}

/// Tells the server the text of the scripts: the first time by opening the document.
pub fn synchronize(
    document: &Document,
    encoding: PositionEncoding,
    version: i32,
    is_open: bool,
) -> RequestMessage {
    let uri = uri_of(&document.uri());
    let text = blank(&document.text, &contents(&document.text), encoding);
    if is_open {
        let params = lsproto::DidChangeTextDocumentParams {
            text_document: lsproto::VersionedTextDocumentIdentifier { uri, version },
            content_changes: vec![lsproto::TextDocumentContentChangePartialOrWholeDocument {
                whole_document: Some(lsproto::TextDocumentContentChangeWholeDocument { text }),
                ..Default::default()
            }],
        };
        return notification(Method::TEXT_DOCUMENT_DID_CHANGE, params.to_json());
    }
    let params = lsproto::DidOpenTextDocumentParams {
        text_document: lsproto::TextDocumentItem {
            uri,
            language_id: lsproto::LanguageKind("javascript"),
            version,
            text,
        },
    };
    notification(Method::TEXT_DOCUMENT_DID_OPEN, params.to_json())
}

pub fn close(uri: &DocumentUri) -> RequestMessage {
    let mut params = lsproto::DidCloseTextDocumentParams::default();
    params.text_document.uri = uri_of(uri);
    notification(Method::TEXT_DOCUMENT_DID_CLOSE, params.to_json())
}

fn notification(method: Method, params: Value) -> RequestMessage {
    RequestMessage { method, params: Some(params), ..Default::default() }
}

/// What the TypeScript server answers about a script: requests with a position in one, and those about all of them.
pub fn is_answered(document: &Document, req: &RequestMessage) -> bool {
    if matches!(
        req.method,
        Method::TEXT_DOCUMENT_DIAGNOSTIC
            | Method::TEXT_DOCUMENT_SEMANTIC_TOKENS_FULL
            | Method::TEXT_DOCUMENT_SEMANTIC_TOKENS_RANGE
            | Method::TEXT_DOCUMENT_INLAY_HINT
    ) {
        return true;
    }
    let has_position = matches!(
        req.method,
        Method::TEXT_DOCUMENT_HOVER
            | Method::TEXT_DOCUMENT_COMPLETION
            | Method::TEXT_DOCUMENT_SIGNATURE_HELP
            | Method::TEXT_DOCUMENT_DEFINITION
            | Method::TEXT_DOCUMENT_TYPE_DEFINITION
            | Method::TEXT_DOCUMENT_IMPLEMENTATION
            | Method::TEXT_DOCUMENT_REFERENCES
            | Method::TEXT_DOCUMENT_DOCUMENT_HIGHLIGHT
            | Method::TEXT_DOCUMENT_PREPARE_RENAME
            | Method::TEXT_DOCUMENT_RENAME
            | Method::TEXT_DOCUMENT_CODE_ACTION
            | Method::TEXT_DOCUMENT_PREPARE_CALL_HIERARCHY
    );
    let Some(Value::Object(params)) = req.params.as_ref().filter(|_| has_position) else {
        return false;
    };
    let position = params.get("position").or_else(|| match params.get("range")? {
        Value::Object(range) => range.get("start"),
        _ => None,
    });
    let Some(position) = position.and_then(|at| lsproto::Position::from_json(at).ok()) else {
        return false;
    };
    let offset = document.offset(position);
    contents(&document.text).iter().any(|span| span.touches(offset))
}

/// The same request about the document with the scripts.
pub fn request(uri: &DocumentUri, req: &RequestMessage) -> RequestMessage {
    let mut params = req.params.clone().unwrap_or_default();
    replace(&mut params, &uri.0, &uri_of(uri).0);
    RequestMessage {
        id: req.id.clone(),
        method: req.method,
        params: Some(params),
        ..Default::default()
    }
}

/// Every module has names of its own, and here they are in one file. A name that is not found can be of a script from
/// elsewhere.
const UNRELIABLE: [i32; 3] = [2451, 2300, 2570];

fn replace(value: &mut Value, from: &str, to: &str) {
    match value {
        Value::String(text) if text == from => *text = to.to_string(),
        Value::Array(values) => values.iter_mut().for_each(|value| replace(value, from, to)),
        Value::Object(members) => {
            // The keys of `changes` are URIs.
            if members.contains_key(from) {
                *members = std::mem::take(members)
                    .into_iter()
                    .map(|(key, value)| (if key == from { to.to_string() } else { key }, value))
                    .collect::<JsonMap>();
            }
            for (_, value) in members.iter_mut() {
                replace(value, from, to);
            }
        }
        _ => {}
    }
}

/// The answer about the scripts as one about the HTML file.
pub fn restore(
    workspace: &Workspace,
    document: &Document,
    method: Method,
    mut result: Value,
) -> Value {
    let uri = document.uri();
    replace(&mut result, &uri_of(&uri).0, &uri.0);
    let scripts = contents(&document.text);
    let is_inside = |value: Option<&Value>| {
        value.and_then(|range| lsproto::Range::from_json(range).ok()).is_none_or(|range| {
            let (start, end) = (document.offset(range.start), document.offset(range.end));
            scripts.iter().any(|span| span.start <= start && end <= span.end)
        })
    };
    if method == Method::TEXT_DOCUMENT_DIAGNOSTIC {
        let Value::Object(report) = &mut result else {
            return result;
        };
        let mut items = match report.shift_remove("items") {
            Some(Value::Array(items)) => items,
            _ => Vec::new(),
        };
        let is_template = scripts.iter().any(|span| {
            ["{{", "{%", "<%", "<?"].iter().any(|mark| span.text(&document.text).contains(mark))
        });
        items.retain(|item| match item {
            Value::Object(item) => {
                let code = item.get("code").and_then(|code| i32::from_json(code).ok());
                let is_unreliable = code.is_some_and(|code| UNRELIABLE.contains(&code));
                !is_template && !is_unreliable && is_inside(item.get("range"))
            }
            _ => false,
        });
        items.extend(check::diagnostics(workspace, document).iter().map(Json::to_json));
        report.insert("items".to_string(), Value::Array(items));
    }
    // Code outside of the scripts, such as an import at the start of the file, would be in the HTML.
    let edits_outside = |value: &Value| has_edit(value, &|range| !is_inside(Some(range)));
    match &mut result {
        Value::Object(list) if method == Method::TEXT_DOCUMENT_COMPLETION => {
            if let Some(Value::Array(items)) = list.get_mut("items") {
                items.retain(|item| !is_import(item) && !edits_outside(item));
            }
        }
        Value::Array(actions) if method == Method::TEXT_DOCUMENT_CODE_ACTION => {
            actions.retain(|action| !edits_outside(action));
        }
        _ => {}
    }
    result
}

/// Whether a completion item adds an import when it is accepted.
fn is_import(item: &Value) -> bool {
    let Value::Object(item) = item else {
        return false;
    };
    matches!(item.get("data"), Some(Value::Object(data)) if data.contains_key("autoImport"))
}

/// Whether an edit in the value has a range the test accepts.
fn has_edit(value: &Value, test: &dyn Fn(&Value) -> bool) -> bool {
    match value {
        Value::Array(values) => values.iter().any(|value| has_edit(value, test)),
        Value::Object(members) => {
            members.contains_key("newText") && members.get("range").is_some_and(test)
                || members.values().any(|value| has_edit(value, test))
        }
        _ => false,
    }
}
