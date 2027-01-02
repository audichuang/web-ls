// Prints the rules that the ESLint of the project in the working directory has on for each path it reads, one JSON line each.
const fs = require("fs");
const path = require("path");
const { createRequire } = require("module");

const root = process.cwd();
// What a configuration prints must not mix with the answers.
const answer = (value) => fs.writeSync(1, JSON.stringify(value) + "\n");
console.log = console.info = console.error;

const eslint = (() => {
  const require = createRequire(path.join(root, "package.json"));
  const { ESLint } = require("eslint");
  const isFlat = fs.readdirSync(root).some((name) => name.startsWith("eslint.config."));
  const { LegacyESLint } = isFlat ? {} : require("eslint/use-at-your-own-risk");
  return new (LegacyESLint ?? ESLint)({ cwd: root });
})();

const plain = (value) => value && typeof value === "object" && !Array.isArray(value);

async function config(file) {
  if (await eslint.isPathIgnored(file)) return null;
  const config = await eslint.calculateConfigForFile(file);
  if (!config) return null;
  const isOn = ([, value]) => ![0, "off"].includes([value].flat()[0]);
  const rules = Object.fromEntries(Object.entries(config.rules ?? {}).filter(isOn));
  const globals = config.languageOptions?.globals ?? config.globals;
  return { rules, globals: plain(globals) ? globals : {}, settings: plain(config.settings) ? config.settings : {} };
}

(async () => {
  // The server starts another one when it has a file to ask about.
  let idle;
  for await (const line of require("readline").createInterface({ input: process.stdin })) {
    clearTimeout(idle);
    answer(await config(line).catch(() => null));
    idle = setTimeout(process.exit, 60000);
  }
  process.exit();
})();
