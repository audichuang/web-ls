// A client for language servers that talk over stdio.
import { spawn } from "node:child_process";
import { pathToFileURL } from "node:url";

/** Where the lines start: after `\n`, `\r\n` and `\r`. */
function lineStarts(text) {
  return [0, ...Array.from(text.matchAll(/\r\n|\n|\r/g), (end) => end.index + end[0].length)];
}

/** The offset of a position; columns count UTF-16 units, as strings here do. */
export function offsetAt(text, { line, character }) {
  const starts = lineStarts(text);
  return line >= starts.length ? text.length : Math.min(starts[line] + character, text.length);
}

export function positionAt(text, offset) {
  const starts = lineStarts(text);
  const line = starts.findLastIndex((start) => start <= offset);
  return { line, character: offset - starts[line] };
}

const CAPABILITIES = {
  general: { positionEncodings: ["utf-16"] },
  workspace: {
    applyEdit: true,
    configuration: true,
    workspaceFolders: true,
    didChangeConfiguration: { dynamicRegistration: true },
    workspaceEdit: { documentChanges: true, resourceOperations: ["create", "rename", "delete"] },
    fileOperations: { willRename: true },
  },
  textDocument: {
    synchronization: { didSave: true },
    publishDiagnostics: {},
    diagnostic: {},
    completion: {
      contextSupport: true,
      completionItem: { snippetSupport: true, documentationFormat: ["markdown"], labelDetailsSupport: true },
    },
    hover: { contentFormat: ["markdown", "plaintext"] },
    definition: { linkSupport: true },
    documentSymbol: { hierarchicalDocumentSymbolSupport: true },
    codeAction: {
      codeActionLiteralSupport: { codeActionKind: { valueSet: ["", "quickfix", "refactor", "source"] } },
      resolveSupport: { properties: ["edit"] },
    },
    rename: { prepareSupport: true },
    foldingRange: { lineFoldingOnly: true },
    semanticTokens: {
      requests: { full: true },
      tokenTypes: ["class", "interface", "enum", "type", "parameter", "variable", "property", "function", "method"],
      tokenModifiers: [],
      formats: ["relative"],
    },
  },
};

export class Client {
  #process;
  #buffer = Buffer.alloc(0);
  #id = 0;
  #waiting = new Map();
  #listeners = new Map();
  /** The last diagnostics a server sent by itself. */
  published = new Map();
  stderr = "";
  /** The errors a server logged. */
  errors = [];
  exited = false;

  constructor(name, argv, { settings = {}, timeout = 20000, cwd } = {}) {
    this.name = name;
    this.settings = settings;
    this.timeout = timeout;
    this.#process = spawn(argv[0], argv.slice(1), { stdio: "pipe", cwd });
    this.#process.stdout.on("data", (data) => this.#read(data));
    this.#process.stderr.on("data", (data) => (this.stderr = (this.stderr + data).slice(-20000)));
    this.#process.stdin.on("error", () => {});
    this.#process.on("exit", () => {
      this.exited = true;
      for (const answer of this.#waiting.values()) answer({ error: { message: "the server exited" } });
      this.#waiting.clear();
    });
  }

  #read(data) {
    this.#buffer = Buffer.concat([this.#buffer, data]);
    for (;;) {
      const head = this.#buffer.indexOf("\r\n\r\n");
      if (head < 0) return;
      const length = Number(/Content-Length: (\d+)/i.exec(this.#buffer.subarray(0, head).toString())[1]);
      if (this.#buffer.length < head + 4 + length) return;
      const message = JSON.parse(this.#buffer.subarray(head + 4, head + 4 + length).toString());
      this.#buffer = this.#buffer.subarray(head + 4 + length);
      this.#receive(message);
    }
  }

  async #receive(message) {
    if (message.method === undefined) {
      this.#waiting.get(message.id)?.(message);
      this.#waiting.delete(message.id);
      return;
    }
    if (message.method === "textDocument/publishDiagnostics") {
      this.published.set(message.params.uri, message.params.diagnostics);
    }
    if (message.method === "window/logMessage" && message.params.type === 1) this.errors.push(message.params.message);
    const listener = this.#listeners.get(message.method);
    const own = listener ? await listener(message.params) : undefined;
    if (message.id === undefined) return;
    let result = own ?? null;
    if (message.method === "workspace/configuration") {
      result = message.params.items.map(({ section }) => this.#setting(section));
    } else if (message.method === "workspace/applyEdit") {
      result = { applied: true };
    }
    this.#send({ id: message.id, result });
  }

  #setting(section) {
    let value = this.settings;
    for (const part of section?.split(".") ?? []) value = value?.[part];
    return value ?? null;
  }

  #send(message) {
    const body = Buffer.from(JSON.stringify({ jsonrpc: "2.0", ...message }));
    this.#process.stdin.write(`Content-Length: ${body.length}\r\n\r\n`);
    this.#process.stdin.write(body);
  }

  on(method, listener) {
    this.#listeners.set(method, listener);
  }

  notify(method, params) {
    this.#send({ method, params });
  }

  request(method, params) {
    const id = ++this.#id;
    return new Promise((resolve) => {
      if (this.exited) return resolve({ error: { message: "the server exited" } });
      const timer = setTimeout(() => {
        this.#waiting.delete(id);
        resolve({ error: { message: "timeout" } });
      }, this.timeout);
      this.#waiting.set(id, (message) => {
        clearTimeout(timer);
        resolve(message);
      });
      this.#send({ id, method, params });
    });
  }

  async initialize(root, initializationOptions = {}) {
    const rootUri = pathToFileURL(root).href;
    const response = await this.request("initialize", {
      processId: process.pid,
      rootPath: root,
      rootUri,
      workspaceFolders: [{ uri: rootUri, name: "project" }],
      capabilities: CAPABILITIES,
      initializationOptions,
    });
    if (response.error) throw new Error(`${this.name}: ${response.error.message}\n${this.stderr}`);
    this.capabilities = response.result.capabilities;
    this.notify("initialized", {});
    this.notify("workspace/didChangeConfiguration", { settings: this.settings });
  }

  open(uri, languageId, text, version = 1) {
    this.notify("textDocument/didOpen", { textDocument: { uri, languageId, version, text } });
  }

  close(uri) {
    this.notify("textDocument/didClose", { textDocument: { uri } });
  }

  kill() {
    this.#process.kill("SIGKILL");
  }
}
