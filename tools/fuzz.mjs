#!/usr/bin/env node
// Edits files at random and checks that the server neither fails nor falls behind: after the edits it has to answer
// as a server does that opens the result. What a rename or a quick fix would change has to be in the text. A failure is
// written to a file with the edits that lead to it.
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { pathToFileURL } from "node:url";
import { languageOf } from "./compare/languages.mjs";
import { ROOT, args, main, requireValue } from "./lib/cli.mjs";
import { Client, offsetAt, positionAt } from "./lib/lsp.mjs";

const PROJECT = path.join(ROOT, "tools/compare/project");

const FILES = Object.fromEntries(
  fs
    .readdirSync(path.join(PROJECT, "src"))
    .filter((file) => file.startsWith("a."))
    .map((file) => `src/${file}`)
    .concat("package.json")
    .map((file) => [file, fs.readFileSync(path.join(PROJECT, file), "utf8")]),
);

/** What people type, and what breaks parsers. */
const PIECES = [
  ..."{}[]()<>\"'`;:,.=/\\#@$&|!?*+-_ \n\t0aZé日😀",
  "</", "/>", "<!--", "-->", "/*", "*/", "//", "{{", "}}", "${", "#{", "@{", "<script>", "</script>", "<style>",
  "</style>", "<div", "</div>", "<template>", "---\n", "\r\n", "{#if a}", "{/if}", "{:else}", "@if (a) {", "v-if=\"",
  ":a=\"", "@click=\"", "const ", "import ", "class ", "function ", "=> ", "a.b", "url(", "calc(", ":hover", "@media ",
  "&-", "%", "lang=\"ts\"", "\u2028", "\0", "\ufeff",
];

const POSITIONAL = [
  "hover", "completion", "definition", "typeDefinition", "implementation", "references", "documentHighlight",
  "signatureHelp", "prepareRename", "rename", "linkedEditingRange", "prepareCallHierarchy", "prepareTypeHierarchy",
];
const WHOLE = [
  "diagnostic", "documentSymbol", "foldingRange", "documentLink", "documentColor", "semanticTokens/full", "codeLens",
];
/** Compared with a server that did not see the edits. */
const COMPARED = ["documentSymbol", "foldingRange", "documentLink", "semanticTokens/full", "diagnostic", "rename"];

/** Numbers from 0 to 1 that depend on the seed only. */
function random(seed) {
  let state = seed >>> 0;
  return () => {
    state = (state + 0x6d2b79f5) >>> 0;
    let t = Math.imul(state ^ (state >>> 15), 1 | state);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

/** Not inside of a character that takes two units, or of `\r\n`: an editor has no such position. */
function boundary(text, offset) {
  if (text[offset - 1] === "\r" && text[offset] === "\n") return offset - 1;
  const code = text.charCodeAt(offset);
  return code >= 0xdc00 && code <= 0xdfff ? offset - 1 : offset;
}

const normalize = (result) => {
  const plain = JSON.parse(JSON.stringify(result ?? null));
  if (plain?.items) {
    delete plain.resultId;
    plain.items.sort((a, b) => (JSON.stringify(a) < JSON.stringify(b) ? -1 : 1));
  }
  // The files of an edit are in no order.
  if (plain?.changes) plain.changes = Object.entries(plain.changes).sort(([a], [b]) => (a < b ? -1 : 1));
  return JSON.stringify(plain);
};

/** A failure a user would notice; "you cannot rename this" is an answer. */
const isFailure = (error) => error && (error.code === -32603 || /timeout|exited|panic/i.test(error.message));

/** What is wrong with an edit, if anything: each range has to be in the text, and no two may overlap. */
function wrongEdit(edit, uri, text) {
  const changes = [
    ...Object.entries(edit?.changes ?? {}),
    ...(edit?.documentChanges ?? []).filter(({ edits }) => edits).map(({ textDocument, edits }) => [textDocument.uri, edits]),
  ];
  for (const [file, edits] of changes) {
    const own = file === uri ? text : fs.existsSync(new URL(file)) ? fs.readFileSync(new URL(file), "utf8") : "";
    const same = (position, offset) => {
      const { line, character } = positionAt(own, offset);
      return line === position.line && character === position.character;
    };
    const spans = edits.map(({ range }) => [range, offsetAt(own, range.start), offsetAt(own, range.end)]);
    if (spans.some(([range, start, end]) => start > end || !same(range.start, start) || !same(range.end, end))) return "a range is not in the text";
    spans.sort(([, a, b], [, c, d]) => a - c || b - d);
    if (spans.some(([, start], i) => i > 0 && start < spans[i - 1][2])) return "two edits overlap";
  }
}

async function start(binary, root, timeout) {
  const client = new Client("web-ls", [binary, "--stdio"], { timeout });
  await client.initialize(root);
  return client;
}

async function session(options, servers, root, file, seed, deadline) {
  const next = random(seed);
  const pick = (list) => list[Math.floor(next() * list.length)];
  const uri = pathToFileURL(path.join(root, file)).href;
  const textDocument = { uri };
  const [edited, fresh] = servers;
  let text = FILES[file];
  let version = 1;
  let requests = 0;
  const log = [];
  /** The last requests before the comparison. */
  let last;
  const fail = (reason, detail) => ({ file, seed, reason, detail, text, last, log, errors: edited.errors.slice(-2) });
  try {
    edited.open(uri, languageOf(file), text);
    for (let round = 0; round < Number(options.rounds) && Date.now() < deadline; round++) {
      const count = 1 + Math.floor(next() * 6);
      for (let i = 0; i < count; i++) {
        // Sometimes the original again: from a wreck little can be learned.
        const reset = next() < 0.04;
        let start = reset ? 0 : boundary(text, Math.floor(next() * (text.length + 1)));
        let end = reset ? text.length : start;
        if (!reset && next() < 0.45) end = boundary(text, Math.min(text.length, start + Math.floor(next() ** 3 * 60)));
        if (end < start) end = start;
        const insert = reset ? FILES[file] : next() < 0.75 || start === end ? pick(PIECES) : "";
        const range = { start: positionAt(text, start), end: positionAt(text, end) };
        text = text.slice(0, start) + insert + text.slice(end);
        version++;
        log.push({ start, end, insert });
        edited.notify("textDocument/didChange", {
          textDocument: { uri, version },
          contentChanges: [{ range, text: insert }],
        });
      }
      const position = positionAt(text, boundary(text, Math.floor(next() * (text.length + 1))));
      const asked = [pick(POSITIONAL), pick(POSITIONAL), pick(WHOLE), "codeAction"];
      last = { position, asked };
      const answers = await Promise.all(
        asked.map((name) =>
          edited.request(`textDocument/${name}`, {
            textDocument,
            position,
            range: { start: position, end: position },
            newName: "renamed",
            context: name === "codeAction" ? { diagnostics: [] } : { includeDeclaration: true, triggerKind: 1, isRetrigger: false },
          }),
        ),
      );
      requests += asked.length;
      for (const [i, { error, result }] of answers.entries()) {
        if (isFailure(error)) return { failure: fail(`${asked[i]}: ${error.message.slice(0, 300)}`, position), requests };
        const wrong = asked[i] === "rename" && wrongEdit(result, uri, text);
        if (wrong) return { failure: fail(`rename: ${wrong}`, { position, result }), requests };
      }
      const { result: found } = await edited.request("textDocument/diagnostic", { textDocument });
      requests++;
      if (found?.items?.length > 0) {
        const problem = pick(found.items);
        const context = { diagnostics: [problem], only: ["quickfix"] };
        const fixes = await edited.request("textDocument/codeAction", { textDocument, range: problem.range, context });
        const resolved = await Promise.all(
          (fixes.result ?? []).map((fix) => (fix.edit || !fix.data ? { result: fix } : edited.request("codeAction/resolve", fix))),
        );
        requests += 1 + resolved.length;
        for (const { error, result } of [{ error: fixes.error }, ...resolved]) {
          const wrong = isFailure(error) ? error.message.slice(0, 300) : wrongEdit(result?.edit, uri, text);
          if (wrong) return { failure: fail(`quick fix: ${wrong}`, { problem, result }), requests };
        }
      }
      if (round % 4 === 3) {
        fresh.open(uri, languageOf(file), text);
        const params = { textDocument, position, newName: "renamed" };
        const ask = (server) => Promise.all(COMPARED.map((name) => server.request(`textDocument/${name}`, params)));
        const results = await Promise.all(servers.map(ask));
        // TypeScript too says something else the second time about the type of a name that refers to itself (7022).
        const dependsOnOrder = async (name, answer) =>
          name === "semanticTokens/full" &&
          results[1][COMPARED.indexOf("diagnostic")].result?.items?.some(({ code }) => code === 7022) &&
          normalize((await fresh.request(`textDocument/${name}`, params)).result) === answer;
        requests += COMPARED.length * 2;
        for (const [i, name] of COMPARED.entries()) {
          const [a, b] = results.map((answers) => answers[i]);
          const error = [a.error, b.error].find(isFailure);
          if (error) return { failure: fail(`${name}: ${error.message.slice(0, 300)}`), requests };
          const [old, now] = [normalize(a.result), normalize(b.result)];
          if (old !== now && !(await dependsOnOrder(name, old))) {
            return { failure: fail(`${name} differs from a new server's`, { edited: old, fresh: now }), requests };
          }
        }
        fresh.close(uri);
      }
    }
    return { requests };
  } finally {
    edited.close(uri);
  }
}

main(async () => {
  const name = process.platform === "win32" ? "web-ls.exe" : "web-ls";
  const options = args("Check the server with random edits.", {
    binary: path.join(ROOT, "target/debug", name),
    seed: String(Date.now() % 1000000),
    seconds: "45",
    rounds: "60",
    timeout: "30000",
    file: "",
    jobs: String(Math.max(1, Math.floor(os.availableParallelism() / 3))),
    out: path.join(ROOT, "target/fuzz"),
  });
  requireValue(fs.existsSync(options.binary), `${options.binary} does not exist; build it with cargo build -p web_cli`);
  options.binary = path.resolve(options.binary);
  // The servers read the files; what is edited is only in the editor.
  const root = fs.mkdtempSync(path.join(fs.realpathSync(os.tmpdir()), "web-ls-fuzz-"));
  fs.cpSync(PROJECT, root, { recursive: true });
  const modules = path.join(ROOT, "tools/compare/node_modules");
  if (fs.existsSync(modules)) fs.symlinkSync(modules, path.join(root, "node_modules"));
  const files = Object.keys(FILES).filter((file) => file.includes(options.file));
  const deadline = Date.now() + Number(options.seconds) * 1000;
  let seed = Number(options.seed);
  let [sessions, requests] = [0, 0];
  const failures = new Map();
  console.log(`seed ${seed}`);
  const pair = () => Promise.all([0, 1].map(() => start(options.binary, root, Number(options.timeout))));
  const work = async () => {
    let servers = await pair();
    while (Date.now() < deadline) {
      const own = seed++;
      const result = await session(options, servers, root, files[own % files.length], own, deadline);
      sessions++;
      requests += result.requests;
      if (result.failure) {
        const key = `${result.failure.file} ${result.failure.reason}`;
        if (!failures.has(key)) failures.set(key, []);
        failures.get(key).push(result.failure);
        // What a failed server says after that proves nothing.
        for (const server of servers) server.kill();
        servers = await pair();
      }
    }
    for (const server of servers) server.kill();
  };
  try {
    await Promise.all(Array.from({ length: Number(options.jobs) }, work));
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
  console.log(`${sessions} sessions, ${requests} requests, ${failures.size} kinds of failures`);
  if (failures.size === 0) return;
  fs.mkdirSync(options.out, { recursive: true });
  for (const [key, list] of failures) {
    const shortest = list.sort((a, b) => a.text.length - b.text.length)[0];
    const file = path.join(options.out, `${shortest.file.replaceAll("/", "_")}-${shortest.seed}.json`);
    fs.writeFileSync(file, JSON.stringify(shortest, null, 2));
    console.log(`${list.length} x ${key}\n    ${file}`);
  }
  process.exitCode = 1;
});
