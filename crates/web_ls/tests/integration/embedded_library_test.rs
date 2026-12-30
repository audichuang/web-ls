use tsrs_lsproto as lsproto;

use crate::lsptestutil::{acknowledge_registrations, new_lsp_client, test_server_options};

// A definition can be in an embedded library, which is not on disk: the client asks the server for its
// text. Requests in that file work under the URI vscode-uri makes of it, too, and name it as the server does.
#[test]
fn embedded_libraries_can_be_opened() {
    let mut options = test_server_options("/home/projects", &[]);
    options.extension = Some(web_ls::WebExtension::new());
    let (client, close_client) = new_lsp_client(options, Some(acknowledge_registrations()));
    let (init_msg, init) =
        client.send_request(lsproto::INITIALIZE_INFO, lsproto::InitializeParams::default());
    assert!(init_msg.error.is_none(), "Initialize failed");
    let content = init.unwrap().capabilities.workspace.unwrap().text_document_content.unwrap();
    assert_eq!(content.options.unwrap().schemes, ["bundled"]);
    client.send_notification(lsproto::INITIALIZED_INFO, lsproto::InitializedParams::default());
    client.server.init_complete().wait();

    let open = |uri: &str, text: &str| {
        client.send_notification(
            lsproto::TEXT_DOCUMENT_DID_OPEN_INFO,
            lsproto::DidOpenTextDocumentParams {
                text_document: lsproto::TextDocumentItem {
                    uri: uri.into(),
                    language_id: lsproto::LanguageKind::TYPE_SCRIPT,
                    text: text.to_string(),
                    ..Default::default()
                },
            },
        );
    };
    let definition = |uri: &str, position: lsproto::Position| {
        let mut params = lsproto::DefinitionParams::default();
        params.text_document.uri = uri.into();
        params.position = position;
        let (msg, response) = client.send_request(lsproto::TEXT_DOCUMENT_DEFINITION_INFO, params);
        assert!(msg.error.is_none(), "{:?}", msg.error);
        response.unwrap().locations.unwrap()
    };
    let read = |uri: &str| {
        client.send_request(
            lsproto::WORKSPACE_TEXT_DOCUMENT_CONTENT_INFO,
            lsproto::TextDocumentContentParams { uri: uri.into() },
        )
    };

    let index = "file:///home/projects/index.ts";
    open(index, "[1].reduce((a, b) => a + b);\n");
    let found = definition(index, lsproto::Position { line: 0, character: 5 });
    let library = "bundled:///libs/lib.es5.d.ts";
    assert_eq!(*found[0].uri, *library);
    let text = read(library).1.unwrap().text;
    let line = text.lines().nth(found[0].range.start.line as usize).unwrap();
    assert!(line[found[0].range.start.character as usize..].starts_with("reduce("), "{line}");

    let opened = "bundled:/libs/lib.es5.d.ts";
    assert_eq!(read(opened).1.unwrap().text, text);
    open(opened, &text);
    let (line, character) = text
        .lines()
        .enumerate()
        .find_map(|(i, line)| Some((i, line.find("ConcatArray<T>[]")?)))
        .unwrap();
    let position = lsproto::Position {
        line: u32::try_from(line).unwrap(),
        character: u32::try_from(character).unwrap(),
    };
    let found = definition(opened, position);
    assert_eq!(found.iter().map(|l| &*l.uri).collect::<Vec<_>>(), [library]);

    for uri in ["bundled:///libs/lib.none.d.ts", index] {
        let error = read(uri).0.error.expect(uri);
        assert!(error.message.contains("not an embedded library file"), "{}", error.message);
    }
    let _ = close_client.close();
}
