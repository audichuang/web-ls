use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use tsrs_core::context::{CancelFunc, Context};
use tsrs_lsp::server::{Reader, Writer, new_server};
use tsrs_lsproto::jsonrpc::MessageKind;
use tsrs_lsproto::{self as lsproto, Error, ErrorTag, Message, RequestMessage};
use tsrs_vfs::{Entries, FS, wrapvfs};

use crate::lsptestutil::{acknowledge_registrations, new_lsp_client, test_server_options};

#[test]
fn only_exit_after_shutdown_is_successful() {
    exit_result(true).unwrap();
    assert!(exit_result(false).is_err());
}

fn exit_result(shutdown: bool) -> Result<(), Error> {
    let mut options = test_server_options("/p", &[]);
    options.extension = Some(web_ls::WebExtension::new());
    let (client, mut close) = new_lsp_client(options, Some(acknowledge_registrations()));
    let exit_errors = Arc::new(Mutex::new(Vec::new()));
    let captured = Arc::clone(&exit_errors);
    *client.on_server_notification.lock().unwrap() = Some(Box::new(move |req| {
        if req.method == lsproto::WINDOW_LOG_MESSAGE_INFO.method {
            let log = req.unmarshal_params::<lsproto::LogMessageParams>().unwrap();
            if log.type_ == lsproto::MessageType::ERROR && log.message.contains("exit") {
                captured.lock().unwrap().push(log.message);
            }
        }
    }));
    let init = client.send_raw_request(
        lsproto::Method::INITIALIZE,
        r#"{"processId":null,"rootUri":"file:///p","capabilities":{}}"#,
    );
    assert!(init.error.is_none());
    client.send_notification(lsproto::INITIALIZED_INFO, lsproto::InitializedParams::default());
    client.server.init_complete().wait();
    if shutdown {
        let (response, _) = client.send_request(lsproto::SHUTDOWN_INFO, lsproto::NoParams);
        assert!(response.error.is_none(), "{:?}", response.error);
    }
    client.write_msg(
        &RequestMessage { method: lsproto::EXIT_INFO.method, ..Default::default() }.message(),
    );

    // Keep the input pipe open until the server returns. Closing it would also signal EOF.
    let server = close.threads.remove(0);
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while !server.is_finished() && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(server.is_finished(), "server did not exit");
    let result = server.join().unwrap();
    close.close().unwrap();
    if shutdown {
        assert_eq!(*exit_errors.lock().unwrap(), Vec::<String>::new());
    }
    result
}

#[test]
fn ends_during_work_that_cannot_be_cancelled() {
    let shutdown = r#"{"jsonrpc":"2.0","id":2,"method":"shutdown"}"#;
    let exit = r#"{"jsonrpc":"2.0","method":"exit"}"#;
    // The end of the input.
    ends_while_a_directory_is_read(&[], |input, _| input.send(None).unwrap()).unwrap();
    // A signal.
    assert!(ends_while_a_directory_is_read(&[], |_, cancel| cancel.call()).is_err());
    // The input stays open.
    ends_while_a_directory_is_read(&[], |input, _| {
        input.send(Some(shutdown.to_string())).unwrap();
        input.send(Some(exit.to_string())).unwrap();
    })
    .unwrap();
    // The client answers the server's own requests after it sent `exit`.
    assert!(ends_while_a_directory_is_read(&[exit], |_, _| {}).is_err());
}

/// `None` is the end of the input.
type Input = mpsc::Sender<Option<String>>;

struct Messages(mpsc::Receiver<Option<String>>);

impl Reader for Messages {
    fn read(&mut self) -> (Option<Message>, Option<Error>) {
        match self.0.recv() {
            Ok(Some(text)) => (Some(lsproto::unmarshal_message(text.as_bytes()).unwrap()), None),
            _ => (None, Some(Error::tagged(ErrorTag::EOF, "EOF"))),
        }
    }
}

/// Answers the requests of the server.
struct Client(Input);

impl Writer for Client {
    fn write(&mut self, message: &Message) -> Result<(), Error> {
        if message.kind == MessageKind::Request {
            let id = message.as_request().id.as_ref().unwrap().string();
            let _ = self.0.send(Some(format!(r#"{{"jsonrpc":"2.0","id":"{id}","result":null}}"#)));
        }
        Ok(())
    }
}

fn ends_while_a_directory_is_read(
    last_messages: &[&str],
    end: impl FnOnce(&Input, &CancelFunc),
) -> Result<(), Error> {
    let mut options = test_server_options(
        "/p",
        &[("/p/tsconfig.json", r#"{"include":["/slow/**/*.ts"]}"#), ("/p/a.ts", "")],
    );
    let files: &'static Arc<dyn FS> = Box::leak(Box::new(options.fs.take().unwrap()));
    let (started, has_started) = mpsc::channel();
    let (release, released) = mpsc::channel::<()>();
    let released = Mutex::new(released);
    options.fs = Some(Arc::new(wrapvfs::wrap(
        files,
        wrapvfs::Replacements {
            get_accessible_entries: Some(Box::new(move |path| {
                if path != "/slow" {
                    return files.get_accessible_entries(path);
                }
                let _ = started.send(());
                let _ = released.lock().unwrap().recv();
                Entries::default()
            })),
            ..Default::default()
        },
    )));
    options.extension = Some(web_ls::WebExtension::new());
    let (input, messages) = mpsc::channel();
    options.in_ = Box::new(Messages(messages));
    options.out = Box::new(Client(input.clone()));
    let first_messages = [
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"processId":null,"rootUri":"file:///p","capabilities":{}}}"#,
        r#"{"jsonrpc":"2.0","method":"initialized","params":{}}"#,
        r#"{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":"file:///p/a.ts","languageId":"typescript","version":1,"text":""}}}"#,
    ];
    for message in first_messages.iter().chain(last_messages) {
        input.send(Some((*message).to_string())).unwrap();
    }

    let (ctx, cancel) = Context::background().with_cancel();
    let (ended, has_ended) = mpsc::channel();
    let server = new_server(options);
    std::thread::spawn(move || ended.send(server.run(&ctx)));
    has_started.recv_timeout(Duration::from_secs(60)).expect("the directory is not read");
    end(&input, &cancel);
    let result = has_ended.recv_timeout(Duration::from_secs(20));
    // Lets the threads of the server end.
    drop(release);
    let _ = input.send(None);
    result.expect("the server did not end")
}
