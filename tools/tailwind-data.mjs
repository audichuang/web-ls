// Writes what Tailwind CSS makes of a class, for crates/web_ls/src/tailwind: asks Tailwind itself about every utility and
// each kind of value, with a value of its own that the answer then has a placeholder for.
// Usage: node tools/tailwind-data.mjs, after npm ci --ignore-scripts --prefix tools/compare
//
// Each line is a record with fields separated by tabs. The first one says what it is:
//   V  the version
//   t  a value of the default theme: name, value
//   s  what a class sets and where, to compare two: the rules, each as its context and properties
//   l  values that completion offers
//   c  a class: name, declarations, s, flags
//   f  a utility with a value: root, kinds of value, declarations with $ for the value, s, flags,
//      l. The kinds are namespaces of the theme, of which the first with the value counts; numbers; [ with
//      letters of SHAPES; and ( with letters of HINTS. $1 is the line height of a text size and $2 the modifier. Flags:
//      c its only color is the value, s the value is a shadow, o the modifier is an opacity, l it is a line height
//   o  paths of the theme that version 3 had, for theme(colors.red.500): the first names, and what can follow them
//   v  a variant: name, kinds of value, the compound variants that take it, values
import fs from "node:fs";
import { createRequire } from "node:module";
import path from "node:path";
import { ROOT, main } from "./lib/cli.mjs";

const require = createRequire(path.join(ROOT, "tools/compare/package.json"));
const base = path.dirname(require.resolve("tailwindcss/package.json"));

/** Values in brackets by what they look like. */
const SHAPES = {
  color: "#abcdef",
  url: "url(zz.png)",
  image: "linear-gradient(red,blue)",
  length: "97px",
  percentage: "97%",
  integer: "97",
  number: "97.3",
  math: "calc(97px*2)",
  ratio: "97/89",
  angle: "97deg",
  vector: "97_89_83",
  position: "center",
  lengths: "97px_89px",
  size: "cover",
  width: "thin",
  generic: "serif",
  absolute: "large",
  relative: "larger",
  var: "var(--zed)",
  other: "zed",
};
/** Types that can be written before a value: `[length:var(--size)]`. */
const HINTS = "color length percentage ratio number integer url position bg-size line-width image family-name generic-name absolute-size relative-size angle vector size shadow weight family".split(" ");
const COLOR_PROPERTIES = new Set("accent-color caret-color color column-rule-color background-color border-color border-top-color border-right-color border-bottom-color border-left-color border-inline-color border-inline-start-color border-inline-end-color border-block-color border-block-start-color border-block-end-color fill outline-color stop-color stroke text-decoration-color".split(" "));
/** Classes whose colors the language server of Tailwind does not look for. */
const COLORLESS = /^-|^((min-|max-)?[wh]|z|start|indent|flex|columns|order|rounded|row|col|size|basis|end|delay|duration|ease|font|top|left|bottom|right|leading|cursor|(backdrop-)?(opacity|brightness|sepia|saturate|hue-rotate|grayscale|contrast|blur)|(space|scale|skew|rotate|translate|border-spacing|gap)(-[xyz])?|(scroll-)?[pm][trblxyse]?)-|^mask-/;

async function load(css) {
  const module = await import(require.resolve("tailwindcss"));
  const design = module.__unstable__loadDesignSystem ?? module.default.__unstable__loadDesignSystem;
  return design(css, {
    base,
    loadStylesheet: async (id) => {
      const file = path.join(base, id === "tailwindcss" ? "index.css" : id.replace(/^tailwindcss\//, ""));
      return { path: file, base, content: fs.readFileSync(file, "utf8") };
    },
  });
}

const letter = (i) => String.fromCharCode(97 + i);
const DEFAULT = '@import "tailwindcss";';

/** The rules of a class with properties: the context of each and the names. */
function rules(nodes, name, context = []) {
  const selector = "." + CSS.escape(name);
  return nodes.flatMap((node) => {
    if (node.kind !== "rule" && node.kind !== "at-rule") return node.nodes ? rules(node.nodes, name, context) : [];
    const own = node.kind === "rule" ? node.selector.replaceAll(selector, "&") : node.name + " " + node.params;
    const inner = own === "&" ? context : [...context, own];
    const properties = (node.nodes ?? []).filter((child) => child.kind === "declaration").map((child) => child.property);
    return [...(properties.length > 0 ? [[...inner, properties.join(",")].join("|")] : []), ...rules(node.nodes ?? [], name, inner)];
  });
}

/** The declarations of the first rule, without what the browser needs to animate them. */
function declarations(nodes) {
  const found = new Map();
  const visit = (list) => {
    for (const node of list ?? []) {
      if (node.kind === "at-rule" && (node.name === "@property" || node.name === "@media")) continue;
      if (node.kind === "declaration") found.set(node.property, (node.value ?? "").replace(/\s+/g, " "));
      else visit(node.nodes);
    }
  };
  visit(nodes);
  // What only puts the parts together, such as "filter: var(--tw-blur, ) var(--tw-invert, )", says nothing.
  const own = [...found].filter(([, value]) => value.split("var(--tw-").length < 3);
  return (own.length > 0 ? own : [...found]).map(([name, value]) => name + ": " + value).join("; ");
}

/** Whether the only color of the declarations is the value. As the language server of Tailwind decides it. */
function isColor(nodes, name, placeholder) {
  if (COLORLESS.test(name)) return false;
  const found = [];
  const visit = (list) => {
    for (const node of list ?? []) {
      if (node.kind === "at-rule" && node.name === "@property") continue;
      if (node.kind === "declaration") found.push([node.property, node.value ?? ""]);
      else visit(node.nodes);
    }
  };
  visit(nodes);
  const own = found.filter(([name]) => !["mask-image", "mask-composite", "--tw-drop-shadow", "content"].includes(name));
  const plain = own.filter(([name]) => !name.startsWith("--"));
  if (plain.some(([name]) => !COLOR_PROPERTIES.has(name))) return false;
  return (plain.length > 0 ? plain : own).some(([, value]) => value.includes(placeholder));
}

main(async () => {
  globalThis.CSS ??= {};
  globalThis.CSS.escape ??= (text) => text.replace(/[^\w-]/g, "\\$&").replace(/^(-?)(\d)/, (_, dash, digit) => dash + "\\3" + digit + " ");
  const design = await load(DEFAULT);
  const roots = design.utilities.keys("functional");
  const bundle = fs.readdirSync(path.join(base, "dist")).filter((name) => /\.m?js$/.test(name)).map((name) => fs.readFileSync(path.join(base, "dist", name), "utf8")).join("\n");
  const namespaces = [...new Set([...bundle.matchAll(/"(--[a-z]+(?:-[a-z]+)*)"/g)].map(([, name]) => name))].filter((name) => !name.startsWith("--tw-"));

  const lines = [];
  const tables = { s: new Map(), l: new Map() };
  const number = (table, text) => {
    if (!tables[table].has(text)) tables[table].set(text, tables[table].size);
    return tables[table].get(text);
  };
  const ast = (design, names) => design.candidatesToAst(names).map((nodes) => (nodes?.length > 0 ? nodes : undefined));

  // Classes without a value of the theme.
  const suggested = design.getClassList().map(([name]) => name);
  const offeredNames = new Set(suggested);
  const bare = await load('@import "tailwindcss/utilities.css";');
  const isNumber = /-(\d[\d.]*(\/\d+)?%?)$/;
  const names = [...new Set([...bare.getClassList().map(([name]) => name), ...design.utilities.keys("static")])].filter((name) => {
    const found = isNumber.exec(name);
    return !(found && roots.includes(name.slice(0, found.index))) && name !== "container";
  });
  const found = ast(design, names);
  names.forEach((name, i) => {
    if (!found[i]) return;
    lines.push(["c", name, declarations(found[i]), number("s", rules(found[i], name).join("\n")), offeredNames.has(name) ? "" : "-"]);
  });

  // Utilities with a value.
  const offered = new Map();
  for (const name of suggested) {
    const value = isNumber.exec(name);
    if (value && roots.includes(name.slice(0, value.index))) {
      const root = name.slice(0, value.index);
      offered.set(root, [...(offered.get(root) ?? []), value[1]]);
    }
  }
  const theme = namespaces.map((name, i) => name + "-zz" + i + ": 97q;").join(" ");
  const probed = await load(DEFAULT + "@theme {" + theme + " --text-zy: 97q; --text-zy--line-height: 89q; --leading-zx: 97q; --radius: 97q; }");
  const modifiers = [["", undefined], ["o", "/50", "50%"], ["l", "/6", "calc(var(--spacing) * 6)"]];
  const records = new Map();
  const probes = [];
  for (const root of roots) {
    const add = (kind, value, written) => {
      for (const [suffix, modifier, text] of modifiers) {
        probes.push({ root, kind, suffix, name: root + value + (modifier ?? ""), written, modifier: text });
      }
    };
    probes.push({ root, kind: "none", suffix: "", name: root, written: "\0" });
    namespaces.forEach((name, i) => add(name, "-zz" + i, "var(" + name + "-zz" + i + ")"));
    if (root === "text") add("--text+", "-zy", "var(--text-zy)");
    for (const [kind, value] of [["int", "97"], ["zero", "0"], ["quarter", "97.25"], ["int%", "97%"], ["quarter%", "97.25%"], ["ratio", "97/89"], ["ratio.", "97.25/89"]]) {
      probes.push({ root, kind, suffix: "", name: root + "-" + value, written: value });
    }
    Object.values(SHAPES).forEach((value, i) => add("[" + letter(i), "-[" + value + "]", value.replaceAll("_", " ")));
    HINTS.forEach((hint, i) => add("(" + letter(i), "-[" + hint + ":var(--zed)]", "var(--zed)"));
  }
  const answers = ast(probed, probes.map(({ name }) => name));
  probes.forEach((probe, i) => {
    const nodes = answers[i];
    if (!nodes) return;
    const { root, suffix, name, written, modifier } = probe;
    let { kind } = probe;
    if (modifier && !JSON.stringify(nodes).includes(modifier)) return;
    const isShadow = root.endsWith("shadow");
    const fill = (text) => {
      if (kind === "--text+") text = text.replaceAll("var(--text-zy--line-height)", "$1");
      if (modifier) text = text.replaceAll(modifier, "$2");
      if (isShadow) text = text.replaceAll(/97q|var\(--tw-(inset-|drop-|text-)?shadow-color, (zed|var\(--zed\))\)/g, "$");
      if (written.startsWith("var(") || !/^\d/.test(written)) return text.replaceAll(written, "$");
      const spaced = written.replace(/\//g, " ?/ ?").replace(/\./g, "\\.");
      return text.replace(new RegExp("(?<![\\w.])" + spaced + "(?![\\d.])", "g"), "$");
    };
    let text = fill(declarations(nodes));
    if (written.startsWith("calc(")) text = text.replaceAll("calc(97px * 2)", "$");
    // What Tailwind does with the parts of a value is not a template.
    if (kind.startsWith("ratio") && !text.includes("$")) return;
    if (isShadow && /^\[[ikm]/.test(kind)) return;
    if (kind === "none") kind = /var\((--(?!tw-)[\w-]+)\)/.exec(text)?.[1].replace("--", "=--") ?? kind;
    const set = number("s", rules(nodes, name).join("\n"));
    const color = (isColor(nodes, name, written) ? "c" : "") + (isShadow && !/-color:/.test(text) ? "s" : "") + suffix;
    const values = /^(int|quarter)$/.test(kind) ? offered.get(root) : undefined;
    const key = [root, text, set, color].join("\t");
    const record = records.get(key) ?? { root, kinds: [], text, set, color, values };
    record.kinds.push(kind);
    record.values ??= values;
    records.set(key, record);
  });
  // The order in which a utility looks for its value in the theme.
  const byRoot = Map.groupBy([...records.values()], ({ root }) => root);
  const pairs = [];
  for (const [root, own] of byRoot) {
    const taken = own.flatMap(({ kinds }) => kinds).filter((kind) => /^--[\w-]+$/.test(kind));
    for (const a of taken) for (const b of taken) if (a < b) pairs.push([root, a, b]);
  }
  const names2 = [...new Set(pairs.map(([, a, b]) => a + " " + b))];
  const both = await load(DEFAULT + "@theme {" + names2.map((pair, i) => pair.split(" ").map((name) => name + "-zz" + i + ": 97q;").join(" ")).join(" ") + "}");
  const winners = ast(both, pairs.map(([root, a, b]) => root + "-zz" + names2.indexOf(a + " " + b)));
  const order = new Map();
  pairs.forEach(([root, a, b], i) => {
    const text = JSON.stringify(winners[i]);
    const wins = text.includes("var(" + a + "-zz") ? a : b;
    order.set(root + wins, (order.get(root + wins) ?? 0) + 1);
  });
  for (const [root, own] of byRoot) {
    const rank = ({ kinds }) => Math.max(...kinds.map((kind) => (kind.startsWith("--") ? (order.get(root + kind.replace("+", "")) ?? 0) + (kind.includes("+") ? 0.5 : 0) + 1 : 0)));
    // The parts of a shadow are found when its color is.
    for (const { color, kinds } of own) if (color.includes("s") && kinds.includes("[t")) kinds.push("[i", "[k", "[m");
    for (const record of own.sort((a, b) => rank(b) - rank(a))) {
      const kinds = record.kinds.sort((a, b) => rank({ kinds: [b] }) - rank({ kinds: [a] }));
      const values = record.values ? number("l", record.values.join(" ")) : "";
      const written = ["[", "("].map((open) => open + kinds.filter((kind) => kind[0] === open).map((kind) => kind[1]).join("")).filter((text) => text.length > 1);
      lines.push(["f", root, [...new Set([...kinds.filter((kind) => !/^[[(]/.test(kind)), ...written])].join(" "), record.text, record.set, record.color, values]);
    }
  }

  // Variants.
  const compounds = ["group", "peer", "not", "has", "in"];
  const exists = (names) => ast(probed, names.map((name) => name + ":flex")).map((nodes) => nodes !== undefined);
  // The rule of a variant that has only one.
  const onlyRule = (name) => {
    const [outer, ...more] = ast(probed, [name + ":flex"])[0];
    if (more.length > 0) return "";
    const selector = outer.selector?.replace("." + CSS.escape(name + ":flex"), "&");
    const isPlain = ({ nodes }) => nodes?.length === 1 && nodes[0].kind === "declaration";
    if (isPlain(outer)) return selector ?? "";
    const [inner, ...others] = outer.nodes;
    const isQuery = others.length === 0 && [outer.kind, inner.kind].includes("at-rule") && isPlain(inner);
    const query = outer.kind === "at-rule" ? outer : inner;
    return isQuery && (selector ?? inner.selector.replace("." + CSS.escape(name + ":flex"), "&")) === "&" ? query.name + " " + query.params : "";
  };
  // The values that others have too come from these functions.
  const none = { theme: () => ({}), colors: {}, breakpoints: () => ({}) };
  const old = require("tailwindcss/defaultTheme");
  const pathsOf = (value, start) => typeof value !== "object" || value === null || Array.isArray(value) ? [start]
    : [start, ...Object.entries(value).flatMap(([key, inner]) => pathsOf(inner, [start, key.includes(".") ? "[" + key + "]" : key].filter(Boolean).join(".")))];
  const plain = Object.entries(old).filter(([name]) => name !== "keyframes").map(([, value]) => (typeof value === "function" ? value(none) : value));
  const paths = [...new Set([...plain, { ...require("tailwindcss/colors") }].flatMap((value) => pathsOf(value, "")))];
  const groups = Map.groupBy(Object.keys(old), (name) => paths.filter((rest) => design.resolveThemeValue([name, rest].filter(Boolean).join("."))).join(" "));
  for (const [rests, names] of groups) if (rests) lines.push(["o", names.join(" "), rests]);

  for (const variant of design.getVariants()) {
    const { name, values, hasDash } = variant;
    if (compounds.some((prefix) => name.startsWith(prefix + "-") || name === prefix)) continue;
    const dash = hasDash === false ? "" : "-";
    const kinds = [["s", name], ["i", name + dash + "97"], ["w", name + dash + "zed"], ["a", name + dash + "[zed]"], ["b", name + dash + "zz" + namespaces.indexOf("--breakpoint")], ["c", name + dash + "zz" + namespaces.indexOf("--container")]];
    const known = kinds.filter((_, i) => exists([kinds[i][1]])[0]);
    const takes = compounds.filter((prefix) => known.length > 0 && exists([prefix + "-" + known[0][1]])[0]);
    lines.push(["v", name, known.map(([kind]) => kind).join(""), takes.map((name) => name[0]).join(""), values.join(" "), dash, known[0]?.[0] === "s" ? onlyRule(name) : ""]);
  }
  const arbitrary = compounds.filter((prefix) => exists([prefix + "-[&_p]"])[0]);
  lines.push(["v", "[", "", arbitrary.map((name) => name[0]).join(""), "", ""]);

  const defaults = [...design.theme.entries()].filter(([, { value }]) => value).map(([name, { value }]) => ["t", name, value.replace(/\s+/g, " ")]);
  const version = JSON.parse(fs.readFileSync(path.join(base, "package.json"), "utf8")).version;
  const shared = ["s", "l"].flatMap((table) => [...tables[table].keys()].map((text) => [table, text.replaceAll("\n", "\r")]));
  const target = path.join(ROOT, "crates/web_ls/data/tailwind.tsv");
  const text = [["V", version], ...defaults, ...shared, ...lines].map((fields) => fields.join("\t") + "\n").join("");
  fs.writeFileSync(target, text);
  console.log(lines.length + " records, " + text.length + " bytes");
});
