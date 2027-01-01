use std::fmt::Write as _;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

struct Server {
    process: Child,
    messages: mpsc::Receiver<String>,
    last_id: usize,
}

impl Server {
    fn start(root: &Path) -> Server {
        let mut process = Command::new(env!("CARGO_BIN_EXE_web-ls"))
            .arg("--stdio")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut output = BufReader::new(process.stdout.take().unwrap());
        let (sender, messages) = mpsc::channel();
        std::thread::spawn(move || {
            let mut length = 0;
            let mut line = String::new();
            while output.read_line(&mut line).unwrap() > 0 {
                if let Some(value) = line.strip_prefix("Content-Length: ") {
                    length = value.trim().parse().unwrap();
                } else if line.trim().is_empty() {
                    let mut message = vec![0; length];
                    output.read_exact(&mut message).unwrap();
                    let _ = sender.send(String::from_utf8(message).unwrap());
                }
                line.clear();
            }
        });
        let mut server = Server { process, messages, last_id: 0 };
        let uri = format!("file://{}", root.display());
        server.request(
            "initialize",
            &format!(r#"{{"processId":null,"rootUri":"{uri}","capabilities":{{}}}}"#),
        );
        server.notify("initialized", "{}");
        server
    }

    fn send(&mut self, message: &str) {
        let input = self.process.stdin.as_mut().unwrap();
        write!(input, "Content-Length: {}\r\n\r\n{message}", message.len()).unwrap();
        input.flush().unwrap();
    }

    fn notify(&mut self, method: &str, params: &str) {
        self.send(&format!(r#"{{"jsonrpc":"2.0","method":"{method}","params":{params}}}"#));
    }

    fn request(&mut self, method: &str, params: &str) {
        self.last_id += 1;
        let id = self.last_id;
        self.send(&format!(
            r#"{{"jsonrpc":"2.0","id":{id},"method":"{method}","params":{params}}}"#
        ));
        let answer = format!(r#"{{"jsonrpc":"2.0","id":{id},"#);
        loop {
            let message = self.messages.recv_timeout(Duration::from_secs(120)).unwrap();
            if message.starts_with(&answer) {
                assert!(message[answer.len()..].starts_with(r#""result""#), "{method}: {message}");
                break;
            }
            if let Some(rest) = message.strip_prefix(r#"{"jsonrpc":"2.0","id":"#) {
                let (id, _) = rest.split_once(',').unwrap();
                self.send(&format!(r#"{{"jsonrpc":"2.0","id":{id},"result":null}}"#));
            }
        }
    }

    /// Opens the file and waits until its project is checked.
    fn open(&mut self, path: &Path) {
        let uri = format!("file://{}", path.display());
        let text = std::fs::read_to_string(path).unwrap().replace('\n', "\\n").replace('"', "\\\"");
        self.notify(
            "textDocument/didOpen",
            &format!(r#"{{"textDocument":{{"uri":"{uri}","languageId":"typescript","version":1,"text":"{text}"}}}}"#),
        );
        self.diagnose(path);
    }

    fn diagnose(&mut self, path: &Path) {
        let uri = format!("file://{}", path.display());
        self.request(
            "textDocument/diagnostic",
            &format!(r#"{{"textDocument":{{"uri":"{uri}"}}}}"#),
        );
    }

    fn close(&mut self, path: &Path) {
        let uri = format!("file://{}", path.display());
        self.notify("textDocument/didClose", &format!(r#"{{"textDocument":{{"uri":"{uri}"}}}}"#));
    }

    /// Megabytes of memory that are not of the executable.
    fn memory(&self) -> usize {
        let status =
            std::fs::read_to_string(format!("/proc/{}/status", self.process.id())).unwrap();
        let line = status.lines().find_map(|line| line.strip_prefix("RssAnon:")).unwrap();
        line.trim().trim_end_matches(" kB").parse::<usize>().unwrap() / 1024
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

/// Writes a project whose `index.ts` imports `count` files with the text, and returns the path of it.
fn write_project(directory: &Path, count: usize, text: &str) -> std::path::PathBuf {
    std::fs::create_dir_all(directory).unwrap();
    std::fs::write(directory.join("tsconfig.json"), r#"{"files":["index.ts"]}"#).unwrap();
    let mut index = String::new();
    for i in 0..count {
        writeln!(index, "import './file{i}';").unwrap();
        std::fs::write(directory.join(format!("file{i}.ts")), text).unwrap();
    }
    index.push_str("export const value = 1;\n");
    let path = directory.join("index.ts");
    std::fs::write(&path, index).unwrap();
    path
}

#[test]
fn a_closed_project_does_not_keep_memory() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("idle_memory");
    let text = format!("export {{}};\n/* {} */\n", "text ".repeat(200_000));
    let large = write_project(&root.join("large"), 100, &text);
    let small = write_project(&root.join("small"), 1, "export {};\n");
    let mut server = Server::start(&root);
    server.open(&large);
    // The small project stays open. It was built while the files of the large one were cached, and so was the program
    // that the edit copies.
    server.open(&small);
    let uri = format!("file://{}", small.display());
    server.notify(
        "textDocument/didChange",
        &format!(r#"{{"textDocument":{{"uri":"{uri}","version":2}},"contentChanges":[{{"text":"import './file0';\\nexport const value = 2;\\n"}}]}}"#),
    );
    server.diagnose(&small);
    let open = server.memory();
    assert!(
        (100..180).contains(&open),
        "the files of the large project have 100 MB of text, but {open} MB are in use"
    );
    server.close(&large);
    // The server cleans its caches after 30 seconds without a change.
    let mut closed = open;
    for _ in 0..120 {
        std::thread::sleep(Duration::from_secs(1));
        closed = server.memory();
        if closed * 3 < open {
            return;
        }
    }
    panic!("{open} MB with the project, {closed} MB after it was closed");
}
