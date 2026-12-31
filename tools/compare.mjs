#!/usr/bin/env node
// Asks web-ls and the language server made for a language the same questions, and prints what only the other one
// answers. `tools/compare/known.json` says why differences are accepted, and `tools/compare/accepted.json` which they
// are: anything else that is missing is a failure. After a change that is right, look at the output and write the second
// file with `--update yes`; it only takes what the first one has a reason for.
//
// Needs the other servers: `npm ci --ignore-scripts --prefix tools/compare`.
import { AsyncLocalStorage } from "node:async_hooks";
import { createHash } from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";
import { CASES } from "./compare/cases.mjs";
import { REFERENCES, webLs } from "./compare/servers.mjs";
import { ROOT, args, json, main, requireValue } from "./lib/cli.mjs";
import { positionAt } from "./lib/lsp.mjs";

const HERE = path.join(ROOT, "tools/compare");
const PROJECT = path.join(HERE, "project");
const KNOWN = path.join(HERE, "known.json");
const ACCEPTED = path.join(HERE, "accepted.json");

/** The files whose names are asked about, and the file the cases of a language replace. */
const LANGUAGES = {
  vue: { files: ["a.vue", "Child.vue"], cases: CASES.vue, file: "b.vue" },
  svelte: { files: ["a.svelte", "Child.svelte"], cases: CASES.svelte, file: "b.svelte" },
  astro: { files: ["a.astro", "Child.astro"], cases: CASES.astro, file: "b.astro" },
  angular: { files: ["a.component.ts", "d.component.ts", "d.component.html"], cases: CASES.ts, file: "b.component.ts" },
  react: { files: ["a.list.tsx", "Child.tsx"], cases: CASES.react, file: "b.view.tsx", service: "typescript" },
  typescript: { files: ["a.ts"], cases: CASES.typescript, file: "b.ts" },
  javascript: { files: ["a.counter.js", "a.page.jsx"], cases: CASES.javascript, file: "b.script.js", service: "typescript" },
  css: { files: ["a.css", "styles.css"], cases: CASES.css, file: "c.css" },
  scss: { files: ["a.scss"], cases: CASES.scss, file: "c.scss" },
  less: { files: ["a.less"], cases: CASES.less, file: "c.less" },
  html: { files: ["a.html"], cases: CASES.html, file: "c.html" },
  package: { files: ["../package.json"], cases: CASES.package, file: "../package.json", only: ["hover"], service: "json" },
  tsconfig: { files: ["../tsconfig.json"], cases: CASES.tsconfig, file: "../tsconfig.json", only: ["hover"], service: "json" },
  tailwind: { files: ["a.html"], cases: CASES.tailwind, file: "c.html", only: ["hover"] },
};

const AT_NAMES = ["hover", "definition", "references", "documentHighlight", "rename"];
const OF_FILES = ["diagnostic", "documentSymbol", "documentLink"];

const shown = (uri) => {
  const file = decodeURIComponent(uri).replace(/^file:\/\//, "");
  // Where a library is installed, and which file of it, is up to the server.
  return file.startsWith(PROJECT) && !file.includes("node_modules") ? path.relative(PROJECT, file) : "(library)";
};
/** The texts asked about, which can differ from the files. Each language has its own: they are compared at the same time. */
const textsOf = new AsyncLocalStorage();
function place(uri, { start }) {
  const file = shown(uri);
  if (file === "(library)") return file;
  const texts = textsOf.getStore();
  // Some include the mark of a name: `.card`, `{#each`.
  if (!texts.has(uri)) texts.set(uri, fs.readFileSync(path.join(PROJECT, file), "utf8"));
  const line = texts.get(uri).split("\n")[start.line] ?? "";
  // The TypeScript server also finds the string that has the template.
  if (file.endsWith(".ts") && line.slice(Math.max(0, start.character - 1), start.character + 1).includes("`")) return "";
  const skipped = /^[.#%@:&{</]*/.exec(line.slice(start.character))[0].length;
  return `${file}:${start.line + 1}:${start.character + skipped + 1}`;
}
const lineOf = (uri, { start }) => (shown(uri) === "(library)" ? "(library)" : `${shown(uri)}:${start.line + 1}`);
const flat = (symbols) => symbols.flatMap((symbol) => [symbol, ...flat(symbol.children ?? [])]);

/** What an answer says, without what may differ: wording, order and the exact extent of ranges. */
const FACTS = {
  hover: (answer) => (answer.contents && JSON.stringify(answer.contents).length > 12 ? ["(an explanation)"] : []),
  definition: (answer) =>
    [answer].flat().map((to) => lineOf(to.targetUri ?? to.uri, to.targetSelectionRange ?? to.range)),
  references: (answer) => answer.map((to) => place(to.uri, to.range)),
  documentHighlight: (answer, uri) => answer.map((to) => place(uri, to.range)),
  rename: (answer) => [
    ...Object.entries(answer.changes ?? {}).flatMap(([uri, edits]) => edits.map((edit) => place(uri, edit.range))),
    ...(answer.documentChanges ?? []).flatMap(({ textDocument, edits = [] }) =>
      edits.map((edit) => place(textDocument.uri, edit.range)),
    ),
  ],
  completion: (answer) =>
    (answer.items ?? answer)
      .map(({ label }) => label)
      // What few write by hand: prefixed names, a number for each unit, and variants of one function.
      .filter((label) => !/^:*-(moz|ms|o|webkit|khtml)-|^\d+[a-z%]+$| (relative|hue)$/.test(label)),
  diagnostic: (answer) =>
    answer.items.filter((item) => item.severity === 1).map((item) => `line ${item.range.start.line + 1}: ${item.message.split("\n")[0]}`),
  documentSymbol: (answer) => flat(answer).map((symbol) => symbol.name.trim().replace(/^<(.*)>$/, "$1")),
  documentLink: (answer, uri) => answer.map((link) => lineOf(uri, link.range)),
};

function factsOf(name, answers, uri) {
  return new Set(answers.flatMap((answer) => FACTS[name](answer, uri)).filter(Boolean));
}

/** A label without its marks and arguments, which some have in the label and others only in the text. */
const plain = (label) =>
  label
    .replace(/\(.*$/, "")
    .replace(/^[@:<\/&.#$%[(*"']+|[>;:?="'\])]+$/g, "")
    .replace(/^.*:(?=.)/, "")
    .trim();

/** Whether an editor shows the label after the typed text, such as `@me`. */
function continues(label, typed) {
  const own = label.toLowerCase();
  const word = typed.replace(/^[^\p{L}\d_]+/u, "");
  const mark = typed.slice(0, typed.length - word.length);
  const labelMark = /^[@:.#$%]*/.exec(own)[0];
  if (labelMark && mark && !own.startsWith(mark[mark.length - 1])) return false;
  return own.slice(labelMark.length).startsWith(word.toLowerCase());
}

function names(text, file) {
  const word = /\.(css|scss|less|html)$/.test(file) ? /[\p{L}_$@-][\p{L}\d_$-]*/gu : /[\p{L}_$][\p{L}\d_$]*/gu;
  const seen = new Map();
  return [...text.matchAll(word)].map((match) => {
    const count = (seen.get(match[0]) ?? 0) + 1;
    seen.set(match[0], count);
    const inside = match.index + (match[0].length > 1 ? 1 : 0);
    return { name: count > 1 ? `${match[0]}#${count}` : match[0], position: positionAt(text, inside) };
  });
}

/**
 * The accepted differences: `question` and `fact` are regular expressions. An entry without `fact` is for all that is
 * missing in the answer.
 */
const known = json(KNOWN).map((entry) => ({
  ...entry,
  question: new RegExp(`^(?:${entry.question})$`, "u"),
  fact: new RegExp(`^(?:${entry.fact ?? ".*"})$`, "u"),
  used: false,
}));

function isKnown(question, fact) {
  const entry = known.find((entry) => entry.question.test(question) && entry.fact.test(fact));
  if (entry) entry.used = true;
  return entry !== undefined;
}

/** What is missing in an answer, short enough to keep: long lists as their length and a checksum. */
function summary(missing) {
  const sorted = [...missing].sort();
  if (sorted.length <= 60) return sorted;
  return `${sorted.length} ${createHash("sha1").update(sorted.join("\n")).digest("hex").slice(0, 12)}`;
}

/** Asks both and returns the differences, as `[key, details]`. */
async function compare(language, binary, { filter, extra, update }, accepted) {
  const { files, cases, file: caseFile, only, service = language } = LANGUAGES[language];
  const [own, other] = await Promise.all([webLs(binary, PROJECT), REFERENCES[service](PROJECT)]);
  const texts = textsOf.getStore();
  const found = [];
  let asked = 0;
  // Without answers of the other one a comparison says nothing.
  let unanswered = 0;
  const now = {};
  const check = async (key, name, params, uri, typed) => {
    if (filter && !`${language} ${key}`.includes(filter)) return;
    asked++;
    const [mine, theirs] = await Promise.all([own, other].map((server) => server.ask(name, params)));
    const [a, b] = [mine, theirs].map((answers) => factsOf(name, answers, uri));
    // Some send everything and leave it to the editor to filter.
    if (name === "completion") {
      for (const fact of b) if (!continues(fact, typed)) b.delete(fact);
      const labels = new Set([...a].map(plain));
      // `border-b-` stands for the classes that start with it.
      const groups = [...a].filter((label) => /\w-$/.test(label)).map(plain);
      for (const fact of b) {
        const name = plain(fact);
        if (labels.has(name) || groups.some((group) => name.startsWith(group))) a.add(fact);
      }
    }
    // The services for styles find each word at least where it is.
    const self = `${shown(uri)}:${params.position?.line + 1}:`;
    if (["references", "documentHighlight", "rename"].includes(name) && b.size === 1 && [...b][0].startsWith(self)) b.clear();
    if (name === "completion" && b.size === 0) unanswered++;
    let missing = [...b].filter((fact) => !a.has(fact));
    if (name === "diagnostic") {
      // The words differ, the lines should not.
      const lines = new Set([...a].map((fact) => fact.split(":")[0]));
      missing = missing.filter((fact) => !lines.has(fact.split(":")[0]));
    }
    // Another place is fine if there is one: a component's name can lead to its file or to its import.
    if (name === "definition" && a.size > 0 && b.has("(library)")) missing = missing.filter((fact) => fact !== "(library)");
    const question = `${language} ${key}`;
    const unexplained = missing.filter((fact) => !isKnown(question, fact));
    if (unexplained.length === 0 && missing.length > 0) {
      const own = summary(missing);
      now[question] = own;
      const before = accepted[question];
      const isAccepted = Array.isArray(before) ? missing.every((fact) => before.includes(fact)) : before === own;
      if (update || isAccepted) missing = [];
      else if (Array.isArray(before)) missing = missing.filter((fact) => !before.includes(fact));
    } else {
      missing = unexplained;
    }
    if (missing.length > 0) found.push([`${language} ${key}`, { missing, of: b.size, own: a.size, sample: [...a].slice(0, 8) }]);
    if (extra) {
      const more = [...a].filter((fact) => !b.has(fact));
      if (more.length > 0) console.log(`  + ${language} ${key}: ${more.slice(0, 12).join(", ")}`);
    }
  };
  try {
    for (const file of files) {
      const uri = pathToFileURL(path.join(PROJECT, "src", file)).href;
      const text = fs.readFileSync(path.join(PROJECT, "src", file), "utf8");
      const textDocument = { uri };
      texts.set(uri, text);
      await Promise.all([own.open(uri, text), other.open(uri, text)]);
      if (!only) for (const name of OF_FILES) await check(`${file} ${name}`, name, { textDocument }, uri);
      for (const { name: word, position } of names(text, file)) {
        const params = { textDocument, position, newName: "renamed", context: { includeDeclaration: true } };
        await Promise.all((only ?? AT_NAMES).map((name) => check(`${file} ${name} ${word}`, name, params, uri)));
      }
    }
    const uri = pathToFileURL(path.join(PROJECT, "src", caseFile)).href;
    const counts = new Map();
    for (const marked of cases) {
      const text = marked.replace("¦", "");
      texts.set(uri, text);
      await Promise.all([own.open(uri, text), other.open(uri, text)]);
      const position = positionAt(text, marked.indexOf("¦"));
      const line = marked.split("\n").find((part) => part.includes("¦")).trim();
      const params = { textDocument: { uri }, position, context: { triggerKind: 1 } };
      const typed = /[@:.#$%]*[\p{L}\d_-]*$/u.exec(marked.slice(0, marked.indexOf("¦")))[0];
      const count = (counts.get(line) ?? 0) + 1;
      counts.set(line, count);
      await check(`completion ${line}${count > 1 ? ` #${count}` : ""}`, "completion", params, uri, typed);
    }
  } finally {
    own.kill();
    other.kill();
  }
  return { found, asked, accepted: now, unanswered };
}

main(async () => {
  const options = args("Compare web-ls with other language servers.", {
    binary: path.join(ROOT, "target/debug/web-ls"),
    language: Object.keys(LANGUAGES).join(","),
    filter: "",
    extra: "",
    update: "",
    out: path.join(ROOT, "target/compare.json"),
  });
  requireValue(fs.existsSync(path.join(HERE, "node_modules")), "run npm ci --ignore-scripts --prefix tools/compare first");
  requireValue(fs.existsSync(options.binary), `${options.binary} does not exist; build it with cargo build -p web_cli`);
  const languages = options.language.split(",");
  const accepted = json(ACCEPTED);
  const results = [];
  // Each takes two or three servers, so not all at once.
  const queue = [...languages];
  await Promise.all(
    Array.from({ length: 3 }, async () => {
      for (let language; (language = queue.shift()); ) {
        requireValue(LANGUAGES[language], `unknown language ${language}`);
        const answers = textsOf.run(new Map(), () => compare(language, path.resolve(options.binary), options, accepted));
        results.push([language, await answers]);
      }
    }),
  );
  if (options.update) {
    requireValue(!options.filter, "--update takes whole languages");
    const kept = Object.entries(accepted).filter(([key]) => !languages.includes(key.split(" ")[0]));
    const entries = [...kept, ...results.flatMap(([, result]) => Object.entries(result.accepted))];
    entries.sort(([a], [b]) => (a < b ? -1 : 1));
    const lines = entries.map(([key, value]) => `  ${JSON.stringify(key)}: ${JSON.stringify(value)}`);
    fs.writeFileSync(ACCEPTED, `{\n${lines.join(",\n")}\n}\n`);
  }
  const all = results.flatMap(([, { found }]) => found);
  fs.mkdirSync(path.dirname(options.out), { recursive: true });
  fs.writeFileSync(options.out, JSON.stringify(Object.fromEntries(all), null, 2));
  for (const [key, { missing, of, own }] of all) {
    console.log(`${key}\n    missing ${missing.length} of ${of} (has ${own}): ${missing.slice(0, 15).join(", ")}`);
  }
  for (const [language, { found, asked, accepted, unanswered }] of results) {
    console.log(`${language}: ${asked} questions, ${found.length} differences, ${Object.keys(accepted).length} accepted, ${unanswered} completions unanswered by the other`);
  }
  console.log(`${all.length} differences are not accepted`);
  for (const [language, { unanswered }] of results) {
    const count = LANGUAGES[language].cases.length;
    requireValue(options.filter || unanswered <= count / 2, `${language}: the other server answers too little`);
  }
  if (!options.filter && languages.length === Object.keys(LANGUAGES).length) {
    for (const { used, question } of known) if (!used) console.log(`not needed any more: ${question.source}`);
  }
  if (all.length > 0) process.exitCode = 1;
});
