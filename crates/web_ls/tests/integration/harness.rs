//! Runs the server in-process on a virtual project. `/*|*/` marks the cursor; `/*<*/` and `/*>*/` a selection.

use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tsrs_lsproto::{self as lsproto, DocumentUri, Json, Method, ResponseMessage, Value};
use tsrs_vfs::FS;
use tsrs_vfs::vfstest::{MapFile, from_map, symlink};
use web_ls::WebExtension;

use crate::lsptestutil::{
    CloseClient, LSPClient, ServerRequestHandler, acknowledge_registrations, new_lsp_client,
    test_server_options,
};

const CONFIG: &str = r#"{"compilerOptions":{"noLib":true,"jsx":"preserve","strict":true}}"#;

const INITIALIZE_PARAMS: &str = r#"{
    "processId": null,
    "rootUri": "file:///p",
    "capabilities": {
        "textDocument": { "completion": { "completionItem": { "snippetSupport": true } }, "implementation": { "linkSupport": true }, "typeDefinition": { "linkSupport": true } },
        "workspace": { "workspaceEdit": { "documentChanges": true, "resourceOperations": ["create"] } }
    }
}"#;

pub struct Project {
    pub client: Arc<LSPClient>,
    close: CloseClient,
    fs: Arc<dyn FS>,
    files: Vec<(String, String)>,
    path: String,
    start: usize,
    end: usize,
    /// The edits the server asked the client to apply.
    applied: Arc<Mutex<Vec<lsproto::WorkspaceEdit>>>,
    published: Receiver<lsproto::PublishDiagnosticsParams>,
}

fn position(text: &str, offset: usize) -> lsproto::Position {
    let before = &text[..offset];
    let line_start = before.rfind('\n').map_or(0, |i| i + 1);
    lsproto::Position {
        line: before.matches('\n').count() as u32,
        character: before[line_start..].encode_utf16().count() as u32,
    }
}

pub fn offset(text: &str, position: lsproto::Position) -> usize {
    let start: usize = text.split_inclusive('\n').take(position.line as usize).map(str::len).sum();
    let mut units = 0;
    for (i, c) in text[start..].char_indices() {
        if units >= position.character as usize {
            return start + i;
        }
        units += c.len_utf16();
    }
    text.len()
}

/// The names of the files an edit changes.
pub fn changed_files(edit: &lsproto::WorkspaceEdit) -> Vec<String> {
    let mut paths: Vec<String> = edit
        .changes
        .iter()
        .flatten()
        .map(|(uri, _)| uri.file_name())
        .chain(edit.document_changes.iter().flatten().filter_map(|change| {
            change.text_document_edit.as_ref().map(|change| change.text_document.uri.file_name())
        }))
        .map(|path| path.trim_start_matches("/p/").to_string())
        .collect();
    paths.sort();
    paths
}

impl Project {
    /// Opens the file with the markers. The text `link:/p/a` makes a symbolic link.
    pub fn new(files: &[(&str, &str)]) -> Project {
        let mut opened = None;
        let mut project_files = Vec::new();
        if !files.iter().any(|(name, _)| *name == "tsconfig.json") {
            project_files.push(("/p/tsconfig.json".to_string(), CONFIG.to_string()));
        }
        for (name, content) in files {
            let mut text = (*content).to_string();
            let mut take = |marker: &str| {
                let at = text.find(marker)?;
                text.replace_range(at..at + marker.len(), "");
                Some(at)
            };
            let cursor = take("/*|*/").map(|at| (at, at));
            let selection = take("/*<*/").and_then(|start| Some((start, take("/*>*/")?)));
            let path = format!("/p/{name}");
            if let Some((start, end)) = cursor.or(selection) {
                opened = Some((path.clone(), start, end));
            }
            project_files.push((path, text));
        }
        let (path, start, end) = opened.expect("no file has a marker");

        let borrowed: Vec<(&str, &str)> =
            project_files.iter().map(|(path, text)| (path.as_str(), text.as_str())).collect();
        let mut options = test_server_options("/p", &borrowed);
        let entries = borrowed.iter().map(|&(path, text)| {
            (path, text.strip_prefix("link:").map_or_else(|| MapFile::from(text), symlink))
        });
        let fs: Arc<dyn FS> = Arc::new(tsrs_vfs::bundled::wrap_fs(from_map(entries, false)));
        options.fs = Some(Arc::clone(&fs));
        let extension = WebExtension::new();
        options.extension = Some(Arc::<WebExtension>::clone(&extension));
        let applied = Arc::<Mutex<Vec<lsproto::WorkspaceEdit>>>::default();
        let edits = Arc::clone(&applied);
        let acknowledge = acknowledge_registrations();
        let answer: ServerRequestHandler = Box::new(move |req| {
            if req.method != lsproto::WORKSPACE_APPLY_EDIT_INFO.method {
                return acknowledge(req);
            }
            let params = req.unmarshal_params::<lsproto::ApplyWorkspaceEditParams>().unwrap();
            edits.lock().unwrap().push(params.edit);
            Some(ResponseMessage {
                id: req.id.clone(),
                result: Some(tsrs_core::json::unmarshal(r#"{"applied":true}"#).unwrap()),
                ..Default::default()
            })
        });
        let (client, close) = new_lsp_client(options, Some(answer));
        let (publish, published) = channel();
        *client.on_server_notification.lock().unwrap() = Some(Box::new(move |req| {
            if req.method == lsproto::TEXT_DOCUMENT_PUBLISH_DIAGNOSTICS_INFO.method {
                let _ = publish.send(req.unmarshal_params().unwrap());
            }
        }));
        let (response, _) = client.send_request(
            lsproto::INITIALIZE_INFO,
            lsproto::InitializeParams::from_json(
                &tsrs_core::json::unmarshal(INITIALIZE_PARAMS).expect("the parameters are JSON"),
            )
            .expect("the parameters are valid"),
        );
        assert!(response.error.is_none(), "initialize failed");
        client.send_notification(lsproto::INITIALIZED_INFO, lsproto::InitializedParams::default());
        client.server.init_complete().wait();
        extension.wait_until_indexed();
        let project = Project {
            client,
            close,
            fs,
            files: project_files,
            path,
            start,
            end,
            applied,
            published,
        };
        let text = project.text(&project.path).to_string();
        project.client.send_notification(
            lsproto::TEXT_DOCUMENT_DID_OPEN_INFO,
            lsproto::DidOpenTextDocumentParams {
                text_document: lsproto::TextDocumentItem {
                    uri: project.uri(),
                    language_id: lsproto::LanguageKind(match project.path.rsplit('.').next() {
                        Some("tsx") => "typescriptreact",
                        Some("ts") => "typescript",
                        Some("scss") => "scss",
                        Some("less") => "less",
                        Some("html") => "html",
                        Some("vue") => "vue",
                        Some("svelte") => "svelte",
                        Some("astro") => "astro",
                        _ => "css",
                    }),
                    version: 1,
                    text,
                },
            },
        );
        project
    }

    pub fn close(self) {
        let _ = self.close.close();
    }

    pub fn text(&self, path: &str) -> &str {
        &self.files.iter().find(|(p, _)| p == path).expect("no such file").1
    }

    pub fn uri(&self) -> DocumentUri {
        DocumentUri(format!("file://{}", self.path))
    }

    /// The codes of the problems that the server reports for a file without a request.
    pub fn published(&self, name: &str) -> Vec<i32> {
        let path = format!("/p/{name}");
        loop {
            let params = self
                .published
                .recv_timeout(Duration::from_secs(10))
                .expect("the server published nothing");
            if params.uri.file_name() == path && !params.diagnostics.is_empty() {
                let codes = params.diagnostics.iter();
                return codes.filter_map(|item| item.code.as_ref()?.integer).collect();
            }
        }
    }

    /// Writes or removes a file on disk, as another program does.
    pub fn change_on_disk(&self, name: &str, text: Option<&str>) {
        self.change_among(name, text, 0);
    }

    /// Does so together with `others` files that nothing uses.
    pub fn change_among(&self, name: &str, text: Option<&str>, others: usize) {
        let path = format!("/p/{name}");
        let type_ = match text {
            Some(_) if self.fs.file_exists(&path) => lsproto::FileChangeType::CHANGED,
            Some(_) => lsproto::FileChangeType::CREATED,
            None => lsproto::FileChangeType::DELETED,
        };
        match text {
            Some(text) => self.fs.write_file(&path, text),
            None => self.fs.remove(&path),
        }
        .expect("the file can change");
        self.report(&[(&path, type_)], others);
    }

    /// Moves a directory. As editors do, this reports the directory and not the files in it.
    pub fn move_directory(&mut self, old: &str, new: &str) {
        let [old, new] = [old, new].map(|name| format!("/p/{name}"));
        for (path, _) in &mut self.files {
            if let Some(rest) = path.strip_prefix(&old).filter(|rest| rest.starts_with('/')) {
                let moved = format!("{new}{rest}");
                let text = self.fs.read_file(path).expect("no such file");
                self.fs.write_file(&moved, &text).expect("the file can change");
                *path = moved;
            }
        }
        self.fs.remove(&old).expect("the directory can change");
        self.report(
            &[(&old, lsproto::FileChangeType::DELETED), (&new, lsproto::FileChangeType::CREATED)],
            0,
        );
    }

    /// Replaces a directory by one with these files, or deletes it if there are none. Only the directory is reported, after
    /// `others` files that nothing uses.
    pub fn replace_directory(&self, directory: &str, files: &[(&str, &str)], others: usize) {
        let directory = format!("/p/{directory}");
        self.fs.remove(&directory).expect("the directory can change");
        for (name, text) in files {
            self.fs.write_file(&format!("{directory}/{name}"), text).expect("the file can change");
        }
        let type_ = if files.is_empty() {
            lsproto::FileChangeType::DELETED
        } else {
            lsproto::FileChangeType::CHANGED
        };
        self.report(&[(&directory, type_)], others);
    }

    fn report(&self, changes: &[(&str, lsproto::FileChangeType)], others: usize) {
        let others =
            (0..others).map(|n| (format!("/p/logs/{n}.txt"), lsproto::FileChangeType::CREATED));
        let changes = others
            .chain(changes.iter().map(|&(path, type_)| (path.to_string(), type_)))
            .map(|(path, type_)| {
                let uri = DocumentUri(format!("file://{path}"));
                lsproto::FileEvent { uri, type_ }
            })
            .collect();
        self.client.send_notification(
            lsproto::WORKSPACE_DID_CHANGE_WATCHED_FILES_INFO,
            lsproto::DidChangeWatchedFilesParams { changes },
        );
    }

    /// Writes a file on disk in a new directory. Editors report only the directory.
    pub fn create_in(&self, directory: &str, name: &str, text: &str) {
        let directory = format!("/p/{directory}");
        self.fs.write_file(&format!("{directory}/{name}"), text).expect("the file can change");
        let uri = DocumentUri(format!("file://{directory}"));
        self.client.send_notification(
            lsproto::WORKSPACE_DID_CHANGE_WATCHED_FILES_INFO,
            lsproto::DidChangeWatchedFilesParams {
                changes: vec![lsproto::FileEvent { uri, type_: lsproto::FileChangeType::CREATED }],
            },
        );
    }

    /// Writes a file on disk without a word to the server.
    pub fn write_unnoticed(&self, name: &str, text: &str) {
        self.fs.write_file(&format!("/p/{name}"), text).expect("the file can change");
    }

    /// Opens a script as it is on disk.
    pub fn open_script(&self, name: &str) {
        let uri = DocumentUri(format!("file:///p/{name}"));
        self.client.send_notification(
            lsproto::TEXT_DOCUMENT_DID_OPEN_INFO,
            lsproto::DidOpenTextDocumentParams {
                text_document: lsproto::TextDocumentItem {
                    uri,
                    language_id: lsproto::LanguageKind("typescript"),
                    version: 1,
                    text: self.fs.read_file(&format!("/p/{name}")).expect("no such file"),
                },
            },
        );
    }

    pub fn close_script(&self, name: &str) {
        let uri = DocumentUri(format!("file:///p/{name}"));
        self.client.send_notification(
            lsproto::TEXT_DOCUMENT_DID_CLOSE_INFO,
            lsproto::DidCloseTextDocumentParams {
                text_document: lsproto::TextDocumentIdentifier { uri },
            },
        );
    }

    /// Opens another script as it is on disk, then changes it without saving.
    pub fn edit_script(&self, name: &str, text: &str) {
        self.open_script(name);
        self.replace_script(name, text);
    }

    /// Changes an opened script without saving.
    pub fn replace_script(&self, name: &str, text: &str) {
        let uri = DocumentUri(format!("file:///p/{name}"));
        self.client.send_notification(
            lsproto::TEXT_DOCUMENT_DID_CHANGE_INFO,
            lsproto::DidChangeTextDocumentParams {
                text_document: lsproto::VersionedTextDocumentIdentifier { uri, version: 2 },
                content_changes: vec![lsproto::TextDocumentContentChangePartialOrWholeDocument {
                    whole_document: Some(lsproto::TextDocumentContentChangeWholeDocument {
                        text: text.to_string(),
                    }),
                    ..Default::default()
                }],
            },
        );
    }

    /// Replaces the opened document's selection, as typing does.
    pub fn type_text(&mut self, new_text: &str) {
        let text = self.text(&self.path).to_string();
        let range =
            lsproto::Range { start: position(&text, self.start), end: position(&text, self.end) };
        self.client.send_notification(
            lsproto::TEXT_DOCUMENT_DID_CHANGE_INFO,
            lsproto::DidChangeTextDocumentParams {
                text_document: lsproto::VersionedTextDocumentIdentifier {
                    uri: self.uri(),
                    version: 2,
                },
                content_changes: vec![lsproto::TextDocumentContentChangePartialOrWholeDocument {
                    partial: Some(lsproto::TextDocumentContentChangePartial {
                        range,
                        range_length: None,
                        text: new_text.to_string(),
                    }),
                    ..Default::default()
                }],
            },
        );
        let (path, start, end) = (self.path.clone(), self.start, self.end);
        let file = self.files.iter_mut().find(|(p, _)| *p == path).unwrap();
        file.1.replace_range(start..end, new_text);
        self.start += new_text.len();
        self.end = self.start;
    }

    /// Sends the next requests for another file.
    pub fn switch_to(&mut self, name: &str) {
        self.path = format!("/p/{name}");
        (self.start, self.end) = (0, 0);
    }

    /// Selects the first `part` of the file.
    pub fn select(&mut self, part: &str) {
        self.start = self.text(&self.path).find(part).expect("the file has no such part");
        self.end = self.start + part.len();
    }

    /// Sends a request at the cursor; `extra` holds more members of the params.
    pub fn request(&self, method: Method, extra: &str) -> Result<Value, String> {
        let text = self.text(&self.path);
        let start = position(text, self.start);
        let end = position(text, self.end);
        let params = format!(
            r#"{{"textDocument":{{"uri":"{}"}},"position":{{"line":{},"character":{}}},"range":{{"start":{{"line":{},"character":{}}},"end":{{"line":{},"character":{}}}}}{extra}}}"#,
            self.uri(),
            start.line,
            start.character,
            start.line,
            start.character,
            end.line,
            end.character,
        );
        let response = self.client.send_raw_request(method, &params);
        match response.error {
            Some(error) => Err(error.message),
            None => Ok(response.result.unwrap_or_default()),
        }
    }

    /// Asks about another script, so that the server looks for the project of that one only.
    pub fn visit(&self, name: &str) {
        let params = format!(
            r#"{{"textDocument":{{"uri":"file:///p/{name}"}},"position":{{"line":0,"character":0}}}}"#
        );
        let method = Method::TEXT_DOCUMENT_HOVER;
        assert!(self.client.send_raw_request(method, &params).error.is_none());
    }

    pub fn typed<T: Json>(&self, method: Method, extra: &str) -> T {
        T::from_json(&self.request(method, extra).expect("the request failed")).expect("bad result")
    }

    /// The text that is inserted after `character` was typed.
    pub fn auto_insert(&self, character: &str) -> Option<String> {
        let start = position(self.text(&self.path), self.start);
        let params = format!(
            r#"{{"_vs_textDocument":{{"uri":"{}"}},"_vs_position":{{"line":{},"character":{}}},"_vs_ch":"{character}","_vs_options":{{"tabSize":2,"insertSpaces":true}}}}"#,
            self.uri(),
            start.line,
            start.character
        );
        let method = lsproto::TEXT_DOCUMENT_VS_ON_AUTO_INSERT_INFO.method;
        let response = self.client.send_raw_request(method, &params);
        lsproto::VSOnAutoInsertResponse::from_json(&response.result?)
            .unwrap()
            .vs_on_auto_insert_response_item
            .map(|item| item.vs_text_edit.new_text)
    }

    /// The opened document with its inlay hints, each as `‹text›`, with the settings that show all of them.
    pub fn with_hints(&self) -> String {
        let hints = r#"{"parameterNames":{"enabled":"all"},"parameterTypes":{"enabled":true},"variableTypes":{"enabled":true},"functionLikeReturnTypes":{"enabled":true}}"#;
        let settings = format!(r#"{{"settings":{{"typescript":{{"inlayHints":{hints}}}}}}}"#);
        self.client.send_notification(
            lsproto::WORKSPACE_DID_CHANGE_CONFIGURATION_INFO,
            lsproto::DidChangeConfigurationParams::from_json(
                &tsrs_core::json::unmarshal(&settings).expect("the settings are JSON"),
            )
            .expect("the settings are valid"),
        );
        let mut text = self.text(&self.path).to_string();
        let end = position(&text, text.len());
        let params = format!(
            r#"{{"textDocument":{{"uri":"{}"}},"range":{{"start":{{"line":0,"character":0}},"end":{{"line":{},"character":{}}}}}}}"#,
            self.uri(),
            end.line,
            end.character
        );
        let response = self.client.send_raw_request(Method::TEXT_DOCUMENT_INLAY_HINT, &params);
        let response = lsproto::InlayHintResponse::from_json(&response.result.expect("no result"));
        let mut hints = response.unwrap().inlay_hints.unwrap_or_default();
        hints.sort_by_key(|hint| (hint.position.line, hint.position.character));
        for hint in hints.into_iter().rev() {
            let parts = hint.label.inlay_hint_label_parts.unwrap_or_default();
            let label: String = parts.into_iter().map(|part| part.value).collect();
            text.insert_str(offset(&text, hint.position), &format!("‹{label}›"));
        }
        text
    }

    /// Runs the command and returns the files with the edits that it makes.
    pub fn execute(&self, command: &lsproto::Command) -> Vec<(String, String)> {
        let params = lsproto::ExecuteCommandParams {
            command: command.command.clone(),
            arguments: command.arguments.clone(),
            ..Default::default()
        };
        let params = tsrs_core::json::marshal(&params.to_json()).unwrap();
        let method = lsproto::WORKSPACE_EXECUTE_COMMAND_INFO.method;
        assert!(self.client.send_raw_request(method, &params).error.is_none());
        let edit = self.applied.lock().unwrap().pop().expect("the server made no edit");
        self.apply(edit)
    }

    pub fn resolve(&self, item: &lsproto::CompletionItem) -> lsproto::CompletionItem {
        let params = tsrs_core::json::marshal(&item.to_json()).unwrap();
        let response = self.client.send_raw_request(Method::COMPLETION_ITEM_RESOLVE, &params);
        lsproto::CompletionItem::from_json(&response.result.expect("no result")).unwrap()
    }

    /// The text of the selection ranges at the cursor, the smallest first.
    pub fn selections(&self) -> Vec<String> {
        let text = self.text(&self.path);
        let start = position(text, self.start);
        let extra =
            format!(r#","positions":[{{"line":{},"character":{}}}]"#, start.line, start.character);
        let response: lsproto::SelectionRangeResponse =
            self.typed(Method::TEXT_DOCUMENT_SELECTION_RANGE, &extra);
        let mut selected = Vec::new();
        let mut current = response.selection_ranges.unwrap().into_iter().next().map(Box::new);
        while let Some(range) = current {
            let span = offset(text, range.range.start)..offset(text, range.range.end);
            selected.push(text[span].to_string());
            current = range.parent;
        }
        selected
    }

    /// The same for the targets, whether the client gets links or not.
    pub fn show_targets(&self, response: lsproto::DefinitionResponse) -> Vec<String> {
        let links = response.definition_links.into_iter().flatten();
        let targets = links.map(|link| lsproto::Location {
            uri: link.target_uri,
            range: link.target_selection_range,
        });
        self.show(Some(response.locations.into_iter().flatten().chain(targets).collect()))
    }

    /// `file:text` of each location, sorted.
    pub fn show(&self, locations: Option<Vec<lsproto::Location>>) -> Vec<String> {
        let mut shown: Vec<String> = locations
            .unwrap_or_default()
            .iter()
            .map(|location| {
                let path = location.uri.file_name();
                let text = self.text(&path);
                let start = offset(text, location.range.start);
                let end = offset(text, location.range.end);
                let line = position(text, start).line + 1;
                format!("{}:{line}:{}", path.trim_start_matches("/p/"), &text[start..end])
            })
            .collect();
        shown.sort();
        shown
    }

    /// The text of the opened document in the range.
    pub fn marked(&self, range: lsproto::Range) -> &str {
        let text = self.text(&self.path);
        &text[offset(text, range.start)..offset(text, range.end)]
    }

    /// The files an edit changes or creates, with their new text.
    pub fn apply(&self, edit: lsproto::WorkspaceEdit) -> Vec<(String, String)> {
        let mut changes: Vec<(String, Vec<lsproto::TextEdit>)> = Vec::new();
        for (uri, edits) in edit.changes.unwrap_or_default() {
            changes.push((uri.file_name(), edits));
        }
        let mut created = Vec::new();
        for change in edit.document_changes.unwrap_or_default() {
            if let Some(create) = change.create_file {
                created.push(create.uri.file_name());
            }
            if let Some(change) = change.text_document_edit {
                let edits = change.edits.into_iter().map(|edit| edit.text_edit.unwrap()).collect();
                changes.push((change.text_document.uri.file_name(), edits));
            }
        }
        let mut result = Vec::new();
        for (path, edits) in changes {
            let mut text =
                if created.contains(&path) { String::new() } else { self.text(&path).to_string() };
            let mut edits: Vec<(usize, usize, String)> = edits
                .into_iter()
                .map(|e| (offset(&text, e.range.start), offset(&text, e.range.end), e.new_text))
                .collect();
            // Stable: an insertion precedes a replacement at the same place.
            edits.sort_by_key(|&(start, end, _)| (start, end));
            for pair in edits.windows(2) {
                assert!(pair[0].1 <= pair[1].0, "overlapping edits in {path}: {pair:?}");
            }
            for (start, end, new_text) in edits.into_iter().rev() {
                text.replace_range(start..end, &new_text);
            }
            result.push((path.trim_start_matches("/p/").to_string(), text));
        }
        result.sort();
        result
    }

    /// The code actions of `kind` at the cursor, for the given diagnostics.
    pub fn code_actions(&self, kind: &str, diagnostics: &str) -> Vec<lsproto::CodeAction> {
        let response: lsproto::CodeActionResponse = self.typed(
            Method::TEXT_DOCUMENT_CODE_ACTION,
            &format!(r#","context":{{"diagnostics":{diagnostics},"only":["{kind}"]}}"#),
        );
        let actions = response.command_or_code_action_array.unwrap_or_default();
        actions.into_iter().filter_map(|action| action.code_action).collect()
    }
}
