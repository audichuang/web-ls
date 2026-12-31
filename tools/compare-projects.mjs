#!/usr/bin/env node
// Compares web-ls with the language server made for a language on real projects: the problems of each file, and where
// names lead to. Prints what only one of them reports. `tools/compare/projects.json` has the accepted differences;
// write it with `--update yes` after looking at the output, and give each new one a reason.
//
// Needs `npm ci --ignore-scripts --prefix tools/compare`, the same for `tools/compare/vue2`, `pnpm`, and the network the
// first time: the projects are kept in `target/projects`.
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";
import { PROJECTS } from "./compare/projects.mjs";
import { REFERENCES, webLs } from "./compare/servers.mjs";
import { ROOT, args, json, main, requireValue } from "./lib/cli.mjs";
import { positionAt } from "./lib/lsp.mjs";

const ACCEPTED = path.join(ROOT, "tools/compare/projects.json");
const DIRECTORY = path.join(ROOT, "target/projects");

function checkOut(name, { repository, commit, directory = "", prepare, lock = "--frozen-lockfile" }, registry) {
  const root = path.join(DIRECTORY, name);
  const project = path.join(root, directory);
  const run = (command, ...argv) => execFileSync(command, argv, { cwd: root, encoding: "utf8", stdio: ["ignore", "pipe", "inherit"] });
  if (!fs.existsSync(path.join(root, ".git"))) {
    fs.mkdirSync(root, { recursive: true });
    run("git", "init", "--quiet");
    run("git", "remote", "add", "origin", repository);
  }
  let head = "";
  try {
    head = execFileSync("git", ["rev-parse", "HEAD"], { cwd: root, encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] }).trim();
  } catch {
    // Nothing is checked out yet.
  }
  if (head !== commit) {
    run("git", "fetch", "--quiet", "--depth", "1", "origin", commit);
    run("git", "checkout", "--quiet", "--force", "FETCH_HEAD");
  }
  const done = path.join(project, "node_modules/.compared");
  if (!fs.existsSync(done) || fs.readFileSync(done, "utf8") !== commit) {
    const from = registry ? ["--registry", registry] : [];
    run("pnpm", "--dir", project, "install", "--ignore-scripts", lock, "--config.manage-package-manager-versions=false", ...from);
    if (prepare) run(path.join(project, "node_modules/.bin", prepare[0]), ...prepare.slice(1));
    fs.writeFileSync(done, commit);
  }
  return project;
}

/** Up to `count` names spread over the text, outside of comments and strings as far as a line tells. */
function names(text, count) {
  const seen = new Set();
  const all = [...text.matchAll(/(?<![\p{L}\d_$'"/#-])[\p{L}_$][\p{L}\d_$]{2,}/gu)].filter((match) => {
    const line = text.slice(text.lastIndexOf("\n", match.index) + 1, match.index);
    if (/^\s*(\/\/|\*|<!--)/.test(line) || seen.has(match[0])) return false;
    seen.add(match[0]);
    return true;
  });
  const step = Math.max(1, all.length / count);
  return Array.from({ length: Math.min(count, all.length) }, (_, i) => all[Math.floor(i * step)]);
}

async function compare(language, root, binary, { names: count }) {
  const { files: wanted, server = language } = PROJECTS[language];
  const files = execFileSync("git", ["ls-files"], { cwd: root, encoding: "utf8" }).split("\n").filter((file) => wanted.test(file));
  const [own, other] = await Promise.all([webLs(binary, root), REFERENCES[server](root)]);
  const found = [];
  const totals = { files: files.length, problems: 0, definitions: 0, answered: 0 };
  const targets = (answers) => {
    const all = answers.flat().map((to) => ({ uri: to.targetUri ?? to.uri, line: (to.targetSelectionRange ?? to.range).start.line + 1 }));
    return new Set(
      all.map(({ uri, line }) => {
        const file = decodeURIComponent(uri).replace(/^file:\/\//, "");
        const isOwn = file.startsWith(`${root}/`) && !file.includes("node_modules");
        return isOwn ? `${path.relative(root, file)}:${line}` : "(library)";
      }),
    );
  };
  try {
    const check = async (file) => {
      const uri = pathToFileURL(path.join(root, file)).href;
      const text = fs.readFileSync(path.join(root, file), "utf8");
      const textDocument = { uri };
      await Promise.all([own.open(uri, text), other.open(uri, text)]);
      const problems = await Promise.all(
        [own, other].map(async (server) => {
          const answers = await server.ask("diagnostic", { textDocument });
          // Rules of style are not the compiler's.
          const errors = answers.flatMap((answer) => answer.items).filter((item) => item.severity === 1);
          return new Map(errors.map((item) => [item.range.start.line + 1, String(item.message.value ?? item.message).split("\n")[0]]));
        }),
      );
      totals.problems += problems[1].size;
      const isMarkup = /\.(vue|svelte|astro|html|tsx)$/.test(file);
      for (const [line, message] of problems[0]) if (!problems[1].has(line)) found.push(`${file}:${line} only web-ls: ${message}`);
      for (const [line, message] of problems[1]) if (!problems[0].has(line)) found.push(`${file}:${line} only the other: ${message}`);
      await Promise.all(
        names(text, Number(count)).map(async (match) => {
          const position = positionAt(text, match.index + 1);
          const [a, b] = (await Promise.all([own, other].map((server) => server.ask("definition", { textDocument, position })))).map(targets);
          totals.definitions++;
          if (b.size > 0) totals.answered++;
          // One target in common is enough: some add the import or the file.
          const isSame = [...b].some((target) => a.has(target)) || b.size === 0;
          // Libraries declare the elements of HTML; to go there helps nobody.
          const isElement = isMarkup && b.has("(library)") && a.size === 0 && /<\/?$/.test(text.slice(0, match.index)) && /^[a-z]/.test(match[0]);
          // The other one goes from `<script>` and `export default` to itself.
          const isItself = b.has(`${file}:${position.line + 1}`) && /^(script|style|export|default)$/.test(match[0]);
          if (!isSame && !isElement && !isItself) found.push(`${file}:${position.line + 1} definition of ${match[0]}: ${[...a].join(", ") || "none"} instead of ${[...b].join(", ")}`);
        }),
      );
    };
    // The servers wait more than they work.
    const queue = [...files];
    await Promise.all(
      Array.from({ length: 6 }, async () => {
        for (let file; (file = queue.shift()); ) await check(file);
      }),
    );
  } finally {
    own.kill();
    other.kill();
  }
  return { found: found.sort(), totals };
}

main(async () => {
  const options = args("Compare web-ls with other language servers on real projects.", {
    binary: path.join(ROOT, "target/debug/web-ls"),
    language: Object.keys(PROJECTS).join(","),
    names: "12",
    registry: "",
    update: "",
  });
  requireValue(fs.existsSync(options.binary), `${options.binary} does not exist; build it with cargo build -p web_cli`);
  const accepted = fs.existsSync(ACCEPTED) ? json(ACCEPTED) : {};
  let failures = 0;
  const languages = options.language.split(",");
  const roots = new Map();
  for (const language of languages) {
    requireValue(PROJECTS[language], `unknown project ${language}`);
    roots.set(language, checkOut(language, PROJECTS[language], options.registry));
  }
  await Promise.all(
    languages.map(async (language) => {
      const { found, totals } = await compare(language, roots.get(language), path.resolve(options.binary), options);
      const known = Object.fromEntries((accepted[language] ?? []).map((entry) => [entry.difference, entry.reason]));
      const fresh = found.filter((difference) => !known[difference]);
      if (options.update) accepted[language] = found.map((difference) => ({ difference, reason: known[difference] ?? "" }));
      failures += options.update ? 0 : fresh.length;
      console.log(
        [
          `${language}: ${totals.files} files, ${totals.problems} problems and ${totals.answered} of ${totals.definitions} definitions of the other, ${found.length} differences, ${fresh.length} new`,
          ...fresh.map((difference) => `  ${difference}`),
        ].join("\n"),
      );
      requireValue(totals.answered > totals.definitions / 4, `${language}: the other server answers too little`);
    }),
  );
  if (options.update) fs.writeFileSync(ACCEPTED, `${JSON.stringify(accepted, null, 2)}\n`);
  if (failures > 0) process.exitCode = 1;
});
