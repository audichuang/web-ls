//! What else the server does while it renames.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use tsrs_lsproto::{
    self as lsproto, ErrorCode, FileChangeType, Json, Method, RequestMessage, ResponseMessage,
};
use tsrs_vfs::{FS, wrapvfs};
use web_ls::WebExtension;

use crate::lsptestutil::{
    CloseClient, LSPClient, acknowledge_registrations, new_lsp_client, test_server_options,
};

const SOON: Duration = Duration::from_secs(30);

const CONFIG: &str = r#"{"compilerOptions":{"noLib":true,"experimentalDecorators":true}}"#;
const MANIFEST: &str = r#"{"dependencies":{"@angular/core":"20"}}"#;
const CORE: &str =
    "export declare function Component(own: object): any; export declare function Input(): any;";
const CARD: &str = "import { Component, Input } from '@angular/core';
@Component({ selector: 'app-card', template: '' })
export class Card { @Input() size = 1; }
";
const OTHER: &str = "export const other = 1;";

/// What a read of a file does before it returns.
type OnRead = Arc<dyn Fn(&str) + Send + Sync>;

struct Server {
    client: Arc<LSPClient>,
    close: CloseClient,
    on_read: Arc<Mutex<OnRead>>,
}

fn page(number: usize) -> (String, String) {
    let script = format!(
        "import {{ Component, Input }} from '@angular/core'; import {{ Card }} from './card';
@Component({{ selector: 'app-page{number}', templateUrl: './page{number}.html', imports: [Card] }})
export class Page{number} {{ @Input() size = 1; }}
"
    );
    (script, "<app-card [size]=\"1\"></app-card>\n".repeat(number + 1))
}

/// A project with a component that the templates of some pages use.
fn start(pages: usize) -> Server {
    start_with(pages, Vec::new())
}

fn start_with(pages: usize, mut files: Vec<(String, String)>) -> Server {
    files.extend([
        ("/p/tsconfig.json".to_string(), CONFIG.to_string()),
        ("/p/package.json".to_string(), MANIFEST.to_string()),
        (
            "/p/node_modules/@angular/core/package.json".to_string(),
            r#"{"name":"@angular/core","version":"20.0.0","types":"index.d.ts"}"#.to_string(),
        ),
        ("/p/node_modules/@angular/core/index.d.ts".to_string(), CORE.to_string()),
        ("/p/card.ts".to_string(), CARD.to_string()),
        ("/p/other.ts".to_string(), OTHER.to_string()),
    ]);
    for number in 0..pages {
        let (script, template) = page(number);
        files.push((format!("/p/page{number}.ts"), script));
        files.push((format!("/p/page{number}.html"), template));
    }
    let borrowed: Vec<(&str, &str)> =
        files.iter().map(|(path, text)| (path.as_str(), text.as_str())).collect();
    let mut options = test_server_options("/p", &borrowed);
    let fs: &'static Arc<dyn FS> = Box::leak(Box::new(options.fs.take().unwrap()));
    let on_read: Arc<Mutex<OnRead>> = Arc::new(Mutex::new(Arc::new(|_| {})));
    let reads = Arc::clone(&on_read);
    options.fs = Some(Arc::new(wrapvfs::wrap(
        fs,
        wrapvfs::Replacements {
            read_file: Some(Box::new(move |path| {
                let on_read = Arc::clone(&reads.lock().unwrap());
                on_read(path);
                fs.read_file(path)
            })),
            ..Default::default()
        },
    )));
    let extension = WebExtension::new();
    options.extension = Some(Arc::<WebExtension>::clone(&extension));
    let (client, close) = new_lsp_client(options, Some(acknowledge_registrations()));
    let initialized = client.send_raw_request(
        Method::INITIALIZE,
        r#"{"processId":null,"rootUri":"file:///p","capabilities":{}}"#,
    );
    assert!(initialized.error.is_none());
    client.send_notification(lsproto::INITIALIZED_INFO, lsproto::InitializedParams::default());
    client.server.init_complete().wait();
    extension.wait_until_indexed();
    let server = Server { client, close, on_read };
    server.open("card.ts", CARD);
    server.open("other.ts", OTHER);
    server.open("page0.html", &page(0).1);
    server.hover();
    server
}

/// The answer to a request that another thread waits for.
type Answer = mpsc::Receiver<ResponseMessage>;

impl Server {
    fn open(&self, name: &str, text: &str) {
        self.client.send_notification(
            lsproto::TEXT_DOCUMENT_DID_OPEN_INFO,
            lsproto::DidOpenTextDocumentParams {
                text_document: lsproto::TextDocumentItem {
                    uri: lsproto::DocumentUri(format!("file:///p/{name}")),
                    text: text.to_string(),
                    ..Default::default()
                },
            },
        );
    }

    /// Adds a line at the end of a file.
    fn edit(&self, name: &str) {
        let params = format!(
            r#"{{"textDocument":{{"uri":"file:///p/{name}","version":2}},"contentChanges":[{{"range":{{"start":{{"line":0,"character":0}},"end":{{"line":0,"character":0}}}},"text":"\n"}}]}}"#
        );
        self.client.write_msg(
            &RequestMessage {
                method: Method::TEXT_DOCUMENT_DID_CHANGE,
                params: Some(tsrs_core::json::unmarshal(&params).unwrap()),
                ..Default::default()
            }
            .message(),
        );
    }

    fn watched(&self, names: &[&str], kind: FileChangeType) {
        let event = |name: &&str| lsproto::FileEvent {
            uri: lsproto::DocumentUri(format!("file:///p/{name}")),
            type_: kind,
        };
        self.client.send_notification(
            lsproto::WORKSPACE_DID_CHANGE_WATCHED_FILES_INFO,
            lsproto::DidChangeWatchedFilesParams { changes: names.iter().map(event).collect() },
        );
    }

    fn cancel(&self, id: usize) {
        let params = tsrs_core::json::unmarshal(&format!(r#"{{"id":{id}}}"#)).unwrap();
        let method = Method::CANCEL_REQUEST;
        let request = RequestMessage { method, params: Some(params), ..Default::default() };
        self.client.write_msg(&request.message());
    }

    fn request(&self, method: Method, params: String) -> Answer {
        let (send, answer) = mpsc::channel();
        let client = Arc::clone(&self.client);
        std::thread::spawn(move || drop(send.send(client.send_raw_request(method, &params))));
        answer
    }

    /// Asks for something else, and waits for the answer.
    fn hover(&self) {
        let params =
            r#"{"textDocument":{"uri":"file:///p/other.ts"},"position":{"line":0,"character":14}}"#;
        let answer = self.request(Method::TEXT_DOCUMENT_HOVER, params.to_string());
        let answer = answer.recv_timeout(SOON).expect("another request waits for the rename");
        assert!(answer.error.is_none(), "{:?}", answer.error);
    }

    fn rename(&self, from: &str) -> Answer {
        self.ask(Method::TEXT_DOCUMENT_RENAME, from, r#","newName":"width""#)
    }

    fn ask(&self, method: Method, from: &str, more: &str) -> Answer {
        let text = if from == "card.ts" { CARD.to_string() } else { page(0).1 };
        let at = text.find("size").unwrap();
        let line = text[..at].matches('\n').count();
        let character = at - text[..at].rfind('\n').map_or(0, |line| line + 1);
        let params = format!(
            r#"{{"textDocument":{{"uri":"file:///p/{from}"}},"position":{{"line":{line},"character":{character}}}{more}}}"#
        );
        self.request(method, params)
    }

    /// Starts a rename that stops where it reads a file (or the first whose path starts like that), and goes on when the sender is dropped.
    fn rename_until(&self, from: &str, file: &'static str) -> (Answer, mpsc::Sender<()>) {
        self.blocked_at(file, || self.rename(from))
    }

    fn blocked_at(
        &self,
        file: &'static str,
        ask: impl Fn() -> Answer,
    ) -> (Answer, mpsc::Sender<()>) {
        let (reach, reached) = mpsc::channel();
        let (release, released) = mpsc::channel::<()>();
        let released = Mutex::new(released);
        *self.on_read.lock().unwrap() = Arc::new(move |path| {
            if path.starts_with(file) {
                let _ = reach.send(());
                let _ = released.lock().unwrap().recv();
            }
        });
        let answer = ask();
        reached.recv_timeout(SOON).expect("the rename does not read the file");
        (answer, release)
    }
}

fn error_of(answer: &Answer) -> Option<i32> {
    answer.recv_timeout(SOON).expect("the rename has no answer").error.map(|error| error.code)
}

#[test]
fn others_do_not_wait_for_a_rename() {
    // The first one is read after the language service is done, the other to find out what the name is.
    for (from, file) in [("card.ts", "/p/page1.html"), ("page0.html", "/p/page1.ts")] {
        let server = start(3);
        let (answer, release) = server.rename_until(from, file);
        server.hover();
        drop(release);
        let answer = answer.recv_timeout(SOON).expect("the rename has no answer");
        let edit = lsproto::RenameResponse::from_json(&answer.result.unwrap()).unwrap();
        let changes = edit.workspace_edit.unwrap().changes.unwrap();
        let mut counts: Vec<(&str, usize)> = changes
            .iter()
            .map(|(uri, edits)| (uri.0.trim_start_matches("file:///p/"), edits.len()))
            .collect();
        counts.sort_unstable();
        let expected = [("card.ts", 1), ("page0.html", 1), ("page1.html", 2), ("page2.html", 3)];
        assert_eq!(counts, expected, "from {from}");
        server.close.close().unwrap();
    }
}

#[test]
fn a_rename_is_not_made_for_text_that_changed() {
    for (from, file) in [("card.ts", "/p/page1.html"), ("page0.html", "/p/page1.ts")] {
        for edited in ["card.ts", "page0.html", "other.ts"] {
            let server = start(3);
            let (answer, release) = server.rename_until(from, file);
            server.edit(edited);
            server.hover();
            drop(release);
            assert_eq!(error_of(&answer), Some(ErrorCode::CONTENT_MODIFIED.0), "{from} {edited}");
            // The next one is about the new text.
            *server.on_read.lock().unwrap() = Arc::new(|_| {});
            server.close.close().unwrap();
        }
    }
}

/// The position is one of the old text.
#[test]
fn a_rename_is_not_prepared_for_text_that_changed() {
    let server = start(3);
    let (answer, release) = server.blocked_at("/p/page1.ts", || {
        server.ask(Method::TEXT_DOCUMENT_PREPARE_RENAME, "page0.html", "")
    });
    server.edit("page0.html");
    server.hover();
    drop(release);
    assert_eq!(error_of(&answer), Some(ErrorCode::CONTENT_MODIFIED.0));
    server.close.close().unwrap();
}

/// Clients report a save as a change on disk. The text of an open file is the one the client sent.
#[test]
fn saving_an_open_file_does_not_end_a_rename() {
    for method in [Method::TEXT_DOCUMENT_RENAME, Method::TEXT_DOCUMENT_PREPARE_RENAME] {
        for (from, file) in [("card.ts", "/p/page1.html"), ("page0.html", "/p/page1.ts")] {
            let server = start(3);
            let (answer, release) =
                server.blocked_at(file, || server.ask(method, from, r#","newName":"width""#));
            server.watched(&["card.ts", "page0.html", "other.ts"], FileChangeType::CHANGED);
            server.hover();
            drop(release);
            assert_eq!(error_of(&answer), None, "{from}");
            server.close.close().unwrap();
        }
    }
}

#[test]
fn other_changes_on_disk_end_a_rename() {
    let cases: [(&[&str], _); 5] = [
        (&["page2.ts"], FileChangeType::CHANGED),
        (&["page0.html", "page2.ts"], FileChangeType::CHANGED),
        (&["page0.html"], FileChangeType::CREATED),
        (&["page0.html"], FileChangeType::DELETED),
        // It is open, but its text is read from the disk.
        (&["package.json"], FileChangeType::CHANGED),
    ];
    for (names, kind) in cases {
        let server = start(3);
        server.open("package.json", MANIFEST);
        let (answer, release) = server.rename_until("page0.html", "/p/page1.ts");
        server.watched(names, kind);
        server.hover();
        drop(release);
        assert_eq!(error_of(&answer), Some(ErrorCode::CONTENT_MODIFIED.0), "{names:?} {kind:?}");
        server.close.close().unwrap();
    }
}

/// The answer is a range in the open document. The edits are found by the rename that follows.
#[test]
fn changes_on_disk_do_not_end_preparing_a_rename() {
    for (from, file) in [("card.ts", "/p/page1.html"), ("page0.html", "/p/page1.ts")] {
        let server = start(3);
        let (answer, release) =
            server.blocked_at(file, || server.ask(Method::TEXT_DOCUMENT_PREPARE_RENAME, from, ""));
        server.watched(&["page2.ts"], FileChangeType::CHANGED);
        server.hover();
        drop(release);
        assert_eq!(error_of(&answer), None, "{from}");
        server.close.close().unwrap();
    }
}

#[test]
fn opening_a_file_does_not_end_a_rename() {
    let server = start(3);
    let (answer, release) = server.rename_until("card.ts", "/p/page1.html");
    server.open("page2.ts", &page(2).0);
    server.hover();
    drop(release);
    assert_eq!(error_of(&answer), None);
    server.close.close().unwrap();
}

#[test]
fn a_cancelled_rename_stops() {
    for (from, file) in [("card.ts", "/p/page1.html"), ("page0.html", "/p/page1.ts")] {
        let server = start(30);
        let (answer, release) = server.rename_until(from, file);
        // One of them is the rename's.
        for id in 0..10 {
            server.cancel(id);
        }
        server.hover();
        let count = Arc::new(AtomicUsize::new(0));
        let reads = Arc::clone(&count);
        *server.on_read.lock().unwrap() = Arc::new(move |path| {
            if path.starts_with("/p/page") {
                reads.fetch_add(1, Ordering::SeqCst);
            }
        });
        drop(release);
        assert_eq!(error_of(&answer), Some(ErrorCode::REQUEST_CANCELLED.0));
        assert!(count.load(Ordering::SeqCst) < 5, "{from}: it read {count:?} more files");
        server.close.close().unwrap();
    }
}

/// Who uses the class that tests have in place of a component is looked up in all scripts.
#[test]
fn a_cancelled_rename_stops_to_look_for_stand_ins() {
    let mut files = vec![(
        "/p/stubs.ts".to_string(),
        "import { Component, Input } from '@angular/core';
@Component({ selector: 'app-card', template: '' })
export class CardStub { @Input() size = 1; }
"
        .to_string(),
    )];
    let mut all = Vec::new();
    for number in 0..30 {
        files.push((
            format!("/p/via{number}.d.ts"),
            "export { CardStub } from './stubs';".to_string(),
        ));
        files.push((
            format!("/p/use{number}.spec.ts"),
            format!("import {{ CardStub }} from './via{number}'; new CardStub().size;\n"),
        ));
        files.push((format!("/p/part{number}.d.ts"), "export declare const a: 1;".to_string()));
        all.push(format!("import * as part{number} from './part{number}';\n"));
    }
    all.push("import { CardStub } from './stubs'; new CardStub().size;\n".to_string());
    files.push(("/p/all.spec.ts".to_string(), all.concat()));
    // The first ones are read to find out whether only tests use the class, the others to rename what they use of it.
    for file in ["/p/via", "/p/part"] {
        let server = start_with(3, files.clone());
        let (answer, release) = server.rename_until("page0.html", file);
        for id in 0..10 {
            server.cancel(id);
        }
        // The texts are not kept then, so whoever goes on reads them again.
        server.watched(&["gone"], FileChangeType::DELETED);
        server.hover();
        let count = Arc::new(AtomicUsize::new(0));
        let reads = Arc::clone(&count);
        *server.on_read.lock().unwrap() = Arc::new(move |_| {
            reads.fetch_add(1, Ordering::SeqCst);
        });
        drop(release);
        assert!(error_of(&answer).is_some());
        assert!(count.load(Ordering::SeqCst) < 15, "{file}: it read {count:?} more files");
        server.close.close().unwrap();
    }
}

/// The names of a project are looked up class by class, and most classes have an input with a common name.
#[test]
fn a_rename_reads_a_file_only_a_few_times() {
    for from in ["card.ts", "page0.html"] {
        let server = start(30);
        let counts = Arc::new(Mutex::new(BTreeMap::<String, usize>::new()));
        let reads = Arc::clone(&counts);
        *server.on_read.lock().unwrap() = Arc::new(move |path| {
            *reads.lock().unwrap().entry(path.to_string()).or_default() += 1;
        });
        assert_eq!(error_of(&server.rename(from)), None);
        let counts = counts.lock().unwrap();
        let most = counts.iter().max_by_key(|(_, count)| **count).unwrap();
        assert!(*most.1 <= 3, "{from}: it read {} {} times", most.0, most.1);
        server.close.close().unwrap();
    }
}

#[test]
fn the_server_ends_during_a_rename() {
    let mut server = start(3);
    let (_answer, release) = server.rename_until("card.ts", "/p/page1.html");
    let (response, _) = server.client.send_request(lsproto::SHUTDOWN_INFO, lsproto::NoParams);
    assert!(response.error.is_none(), "{:?}", response.error);
    server.client.write_msg(
        &RequestMessage { method: lsproto::EXIT_INFO.method, ..Default::default() }.message(),
    );
    let (ended, has_ended) = mpsc::channel();
    let run = server.close.threads.remove(0);
    std::thread::spawn(move || ended.send(run.join().unwrap()));
    has_ended.recv_timeout(SOON).expect("the server does not end").unwrap();
    drop(release);
    server.close.close().unwrap();
}
