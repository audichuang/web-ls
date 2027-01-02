// The servers and services web-ls is compared with, behind one interface: `open`, `ask` and `kill`.
import fs from "node:fs";
import { createRequire } from "node:module";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { Client } from "../lib/lsp.mjs";
import { languageOf } from "./languages.mjs";

const require = createRequire(import.meta.url);
const HERE = path.dirname(fileURLToPath(import.meta.url));
const MODULES = path.join(HERE, "node_modules");
const TSDK = path.join(MODULES, "typescript/lib");
const bin = (file) => [process.execPath, path.join(MODULES, file)];
const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/** One or more servers whose answers are taken together. */
export class Servers {
  #version = 1;
  #open = new Set();

  constructor(clients, { settle = 2500, before } = {}) {
    this.clients = clients;
    this.settle = settle;
    this.before = before;
  }

  async open(uri, text) {
    this.#version++;
    for (const client of this.clients) {
      client.published.delete(uri);
      if (this.#open.has(uri)) {
        client.notify("textDocument/didChange", {
          textDocument: { uri, version: this.#version },
          contentChanges: [{ text }],
        });
      } else {
        client.open(uri, languageOf(uri), text, this.#version);
      }
    }
    this.#open.add(uri);
  }

  /** The answers of the servers that have one. */
  async ask(method, params) {
    const uri = params.textDocument.uri;
    const answers = await Promise.all(
      this.clients.map(async (client) => {
        if (method === "diagnostic" && client.diagnose && !/\.(vue|html)$/.test(uri)) return { items: await client.diagnose(uri) };
        if (method === "diagnostic" && !client.capabilities.diagnosticProvider) {
          for (let waited = 0; waited < 8000 && !client.published.has(uri); waited += 100) await wait(100);
          // Some send the problems of the syntax first.
          await wait(this.settle);
          return { items: client.published.get(uri) ?? [] };
        }
        const { result, error } = await client.request(`textDocument/${method}`, params);
        if (error && /timeout|exited/.test(error.message)) throw new Error(`${client.name}: ${method}: ${error.message}`);
        return result;
      }),
    );
    return answers.filter((answer) => answer !== null && answer !== undefined);
  }

  kill() {
    for (const client of this.clients) client.kill();
  }
}

export async function webLs(binary, root) {
  const client = new Client("web-ls", [binary, "--stdio"], { timeout: 30000 });
  await client.initialize(root);
  return new Servers([client]);
}

async function vtsls(root, plugins = []) {
  const settings = {
    vtsls: { tsserver: { globalPlugins: plugins } },
    // Another server would answer while the project loads, and that one knows only the open files.
    typescript: { tsserver: { useSyntaxServer: "never" } },
  };
  const client = new Client("vtsls", [...bin("@vtsls/language-server/bin/vtsls.js"), "--stdio"], {
    settings,
    timeout: 60000,
  });
  await client.initialize(root, settings);
  // It publishes nothing for a file without problems, so they are asked for.
  client.diagnose = async (uri) => {
    if (!/\.[jt]sx?$/.test(uri)) return [];
    const answers = ["syntacticDiagnosticsSync", "semanticDiagnosticsSync"].map(async (command) => {
      const { result, error } = await client.request("workspace/executeCommand", {
        command: "typescript.tsserverRequest",
        arguments: [command, { file: fileURLToPath(uri) }],
      });
      if (!result?.body) throw new Error(`vtsls: ${command}: ${error?.message ?? result?.message ?? "no answer"}`);
      return result.body;
    });
    const position = ({ line, offset }) => ({ line: line - 1, character: offset - 1 });
    return (await Promise.all(answers)).flat().map(({ start, end, text, category }) => ({
      range: { start: position(start), end: position(end) },
      message: text,
      severity: category === "error" ? 1 : 3,
    }));
  };
  return client;
}

/** The services of VS Code for stylesheets, HTML and JSON: libraries, not servers. */
class Services {
  constructor(language) {
    this.language = language;
    this.texts = new Map();
    if (language === "html") {
      this.service = require("vscode-html-languageservice").getLanguageService();
    } else {
      const css = require("vscode-css-languageservice");
      const create = { css: css.getCSSLanguageService, scss: css.getSCSSLanguageService, less: css.getLESSLanguageService };
      this.service = create[language]();
    }
  }

  async open(uri, text) {
    const { TextDocument } = require("vscode-languageserver-textdocument");
    const document = TextDocument.create(uri, this.language, 1, text);
    const parse = this.service.parseHTMLDocument ?? this.service.parseStylesheet;
    this.texts.set(uri, { document, tree: parse.call(this.service, document) });
  }

  async ask(method, { textDocument: { uri }, position, newName }) {
    const { document, tree } = this.texts.get(uri);
    const { service } = this;
    const isHtml = this.language === "html";
    const context = { resolveReference: (ref, base) => new URL(ref, base).href };
    const answers = {
      completion: () => service.doComplete(document, position, tree),
      hover: () => (isHtml ? service.doHover(document, position, tree) : service.doHover(document, position, tree)),
      definition: () => (isHtml ? null : service.findDefinition(document, position, tree)),
      references: () => (isHtml ? null : service.findReferences(document, position, tree)),
      documentHighlight: () => service.findDocumentHighlights(document, position, tree),
      rename: () => service.doRename(document, position, newName, tree),
      documentSymbol: () => (service.findDocumentSymbols2 ?? service.findDocumentSymbols).call(service, document, tree),
      documentLink: () =>
        isHtml ? service.findDocumentLinks(document, context) : service.findDocumentLinks(document, tree, context),
      diagnostic: () => ({ items: isHtml ? [] : service.doValidation(document, tree) }),
      foldingRange: () => service.getFoldingRanges(document),
    };
    const result = await answers[method]?.();
    return result ? [result] : [];
  }

  kill() {}
}

/** The JSON service with the schemas of the two files that web-ls knows. */
class Json {
  constructor(getLanguageService) {
    this.texts = new Map();
    this.service = getLanguageService({ schemaRequestService: async () => "{}" });
    const schema = (name) => JSON.parse(fs.readFileSync(path.join(HERE, `schemas/${name}.json`), "utf8"));
    const schemas = ["package", "tsconfig"].map((name) => ({ uri: `schema:${name}`, fileMatch: [`${name}.json`], schema: schema(name) }));
    this.service.configure({ schemas });
  }

  async open(uri, text) {
    const { TextDocument } = require("vscode-languageserver-textdocument");
    const document = TextDocument.create(uri, "json", 1, text);
    this.texts.set(uri, { document, tree: this.service.parseJSONDocument(document) });
  }

  async ask(method, { textDocument: { uri }, position }) {
    const { document, tree } = this.texts.get(uri);
    const answers = {
      completion: () => this.service.doComplete(document, position, tree),
      hover: () => this.service.doHover(document, position, tree),
    };
    const result = await answers[method]?.();
    return result ? [result] : [];
  }

  kill() {}
}

const client = async (name, argv, root, { options, settings, before } = {}) => {
  const started = new Client(name, argv, { settings, timeout: 60000, cwd: root });
  before?.(started);
  await started.initialize(root, options);
  return started;
};

export const REFERENCES = {
  async vue(root) {
    const typescript = await vtsls(root, [
      {
        name: "@vue/typescript-plugin",
        location: path.join(MODULES, "@vue/language-server"),
        languages: ["vue"],
        configNamespace: "typescript",
        enableForWorkspaceTypeScriptVersions: true,
      },
    ]);
    const argv = [...bin("@vue/language-server/bin/vue-language-server.js"), "--stdio", `--tsdk=${TSDK}`];
    const vue = await client("vue", argv, root, {
      // The server asks the client to ask the TypeScript server.
      before: (own) =>
        own.on("tsserver/request", async (params) => {
          const [id, command, payload] = params.flat();
          const { result } = await typescript.request("workspace/executeCommand", {
            command: "typescript.tsserverRequest",
            arguments: [command, payload],
          });
          own.notify("tsserver/response", [[id, result?.body]]);
        }),
    });
    return new Servers([vue, typescript]);
  },
  /** Later versions do not know Vue 2. This one has TypeScript in it. */
  async vue2(root) {
    const modules = path.join(HERE, "vue2/node_modules");
    const argv = [process.execPath, path.join(modules, "@vue/language-server/bin/vue-language-server.js"), "--stdio"];
    const options = { typescript: { tsdk: path.join(modules, "typescript/lib") }, vue: { hybridMode: false } };
    return new Servers([await client("vue2", argv, root, { options })]);
  },
  async svelte(root) {
    return new Servers([await client("svelte", [...bin("svelte-language-server/bin/server.js"), "--stdio"], root)]);
  },
  async astro(root) {
    const options = { typescript: { tsdk: TSDK } };
    return new Servers([
      await client("astro", [...bin("@astrojs/language-server/bin/nodeServer.js"), "--stdio"], root, { options }),
    ]);
  },
  async angular(root) {
    const argv = [...bin("@angular/language-server/bin/ngserver"), "--stdio"];
    argv.push("--tsProbeLocations", HERE, "--ngProbeLocations", HERE);
    return new Servers(await Promise.all([client("angular", argv, root), vtsls(root)]));
  },
  async typescript(root) {
    return new Servers([await vtsls(root)]);
  },
  async tailwind(root) {
    const argv = [...bin("@tailwindcss/language-server/bin/tailwindcss-language-server"), "--stdio"];
    return new Servers([await client("tailwind", argv, root, { settings: { tailwindCSS: {}, editor: {} } })]);
  },
  css: async () => new Services("css"),
  scss: async () => new Services("scss"),
  less: async () => new Services("less"),
  html: async () => new Services("html"),
  json: async () => new Json((await import("vscode-json-languageservice")).getLanguageService),
};

