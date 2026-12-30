// Writes the utility classes of Tailwind CSS that `crates/web_ls/src/tailwind.rs` does not list itself, with their CSS.
// Usage: node tools/tailwind-data.mjs, after npm ci --ignore-scripts --prefix tools/compare
//
// Each line is a record with fields separated by tabs: `c` is a class, `g` a group whose values are on a scale, and `v`
// the variants.
import fs from "node:fs";
import { createRequire } from "node:module";
import path from "node:path";
import { ROOT, main } from "./lib/cli.mjs";

const require = createRequire(path.join(ROOT, "tools/compare/package.json"));
const HUE = /-(slate|gray|zinc|neutral|stone|red|orange|amber|yellow|lime|green|emerald|teal|cyan|sky|blue|indigo|violet|purple|fuchsia|pink|rose|mauve|olive|mist|taupe)-\d+$/;
const PLAIN_COLOR = /-(black|white|transparent|current|inherit)$/;
const NUMBER = /-(\d[\d.]*(\/\d+)?|px)$/;

/** The declarations of the first rule, without what the browser needs to animate them. */
function declarations(css) {
  const rule = css.replace(/@property[\s\S]*/, "").replace(/@supports[\s\S]*?\{/g, "");
  const found = [...rule.matchAll(/^\s*([\w-]+): ([^;{}]+);/gm)].map(([, name, value]) => [name, value.replace(/\s+/g, " ")]);
  // What only puts the parts together, such as `filter: var(--tw-blur, ) var(--tw-invert, )`, says nothing.
  const own = [...new Map(found)].filter(([, value]) => value.split("var(--tw-").length < 3);
  return (own.length > 0 ? own : found).map(([name, value]) => `${name}: ${value}`).join("; ");
}

/** The scale of a group by the value of one of its classes, and the CSS with `$` for that value. */
function scale(css, name, hasFractions) {
  const spacing = `calc(var(--spacing) * ${name})`;
  if (css.includes(spacing)) return [hasFractions ? "size" : "spacing", css.replaceAll(spacing, "$")];
  for (const [unit, kind] of [["px", "pixels"], ["%", "percent"], ["deg", "degrees"], ["ms", "milliseconds"]]) {
    const value = new RegExp(`(?<![\\w.])${name}${unit}`, "g");
    if (value.test(css)) return [kind, css.replace(value, "$")];
  }
  const plain = new RegExp(`(?<![\\w.-])${name}(?![\\w.%])`, "g");
  return plain.test(css) ? ["number", css.replace(plain, "$")] : undefined;
}

main(async () => {
  const module = await import(require.resolve("tailwindcss"));
  const load = module.__unstable__loadDesignSystem ?? module.default.__unstable__loadDesignSystem;
  const base = path.dirname(require.resolve("tailwindcss/package.json"));
  const design = await load('@import "tailwindcss";', {
    base,
    loadStylesheet: async (id) => {
      const file = path.join(base, id === "tailwindcss" ? "index.css" : id);
      return { path: file, base, content: fs.readFileSync(file, "utf8") };
    },
  });
  const source = fs.readFileSync(path.join(ROOT, "crates/web_ls/src/tailwind.rs"), "utf8");
  const listed = new Set([...source.matchAll(/^\s+\(?\s*"([\w./-]+)",/gm)].map(([, name]) => name));
  const groups = new Set([...source.matchAll(/^    \("([\w-]+)", "[^"]*\$[^"]*", Scale/gm)].map(([, name]) => name));
  const names = design.getClassList().map(([name]) => name).filter((name) => !name.startsWith("-"));
  const css = new Map(design.candidatesToCss(names).map((text, i) => [names[i], declarations(text ?? "")]));
  const lines = [];
  const seen = new Set();
  for (const name of names) {
    const text = css.get(name);
    const color = HUE.exec(name);
    const number = NUMBER.exec(name);
    if (!color && !number) {
      const root = name.replace(PLAIN_COLOR, "");
      const isColor = root !== name && css.has(`${root}-red-500`);
      if (!isColor && !listed.has(name) && text) lines.push(["c", name, text]);
      continue;
    }
    const root = name.slice(0, (color ?? number).index);
    const key = `${root} ${color ? "color" : "number"}`;
    if (seen.has(key)) continue;
    if (color) {
      seen.add(key);
      const value = `var(--color${color[0]})`;
      const isKnown = source.includes(`("${root}", `) && new RegExp(`\\("${root}", "[^"]*", Scale::Color`).test(source);
      if (!isKnown && text.includes(value)) lines.push(["g", root, "color", text.replaceAll(value, "$")]);
    } else if (/^\d+$/.test(number[1]) && Number(number[1]) > 2) {
      seen.add(key);
      const isKnown = [...source.matchAll(new RegExp(`\\("${root}", "[^"]*", Scale::(\\w+)`, "g"))].some(([, kind]) => kind !== "Color");
      const found = scale(text, number[1], css.has(`${root}-1/2`));
      if (!isKnown && !groups.has(`${root} `) && found) lines.push(["g", root, found[0], found[1]]);
    }
  }
  const variants = design.getVariants().flatMap(({ name, values, hasDash }) =>
    /^[*@]/.test(name) || ["supports", "nth", "nth-last", "nth-of-type", "nth-last-of-type"].includes(name)
      ? []
      : values.length > 0
        ? values.map((value) => (hasDash === false ? name + value : `${name}-${value}`))
        : [name],
  );
  // `group-` and the like take most of the others.
  lines.push(["v", variants.filter((name) => !/^(not|in|has|group|peer)-/.test(name)).join(" ")]);
  const target = path.join(ROOT, "crates/web_ls/data/tailwind.tsv");
  fs.writeFileSync(target, `${lines.map((fields) => fields.join("\t")).join("\n")}\n`);
  console.log(`${lines.length} records, ${fs.statSync(target).size} bytes`);
});
