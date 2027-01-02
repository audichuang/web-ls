use tsrs_lsproto::{self as lsproto, Json, Method};

use crate::harness::Project;

/// Applies the fix called \`title\` for the file's own problems.
fn fix(files: &[(&str, &str)], title: &str) -> Option<String> {
    let project = Project::new(files);
    let report: lsproto::RelatedFullDocumentDiagnosticReport =
        project.typed(Method::TEXT_DOCUMENT_DIAGNOSTIC, "");
    let diagnostics = tsrs_core::json::marshal(&report.items.to_json()).unwrap();
    let action = project
        .code_actions("quickfix", &diagnostics)
        .into_iter()
        .find(|action| action.title.starts_with(title));
    let result = action.map(|action| project.apply(action.edit.unwrap()).pop().unwrap().1);
    project.close();
    result
}

/// An editor sends the problems of the text before the last change until it has the new ones.
#[test]
fn problems_of_an_older_text() {
    let project = Project::new(&[("a.ts", "export type A = { [/*|*/K in string]: 1 };\n")]);
    let problem = r#"[{"range":{"start":{"line":0,"character":19},"end":{"line":0,"character":20}},
        "code":6196,"severity":1,"source":"ts","message":"'K' is declared but never used."}]"#;
    assert_eq!(project.code_actions("quickfix", problem).len(), 1);
    project.close();
    // Nothing follows the comment at the top of the file.
    let project =
        Project::new(&[("a.ts", "/** {@link /*|*/a}. @param "), ("b.ts", "export const a = 1;\n")]);
    let problem = r#"[{"range":{"start":{"line":0,"character":11},"end":{"line":0,"character":12}},
        "code":2304,"severity":1,"source":"ts","message":"Cannot find name 'a'."}]"#;
    assert_eq!(project.code_actions("quickfix", problem).len(), 2);
    project.close();
}

#[test]
fn fixes() {
    for (title, source, expected) in [
        (
            "Change 'lenght'",
            "const a = { length: 1 };\na.lenght;",
            "const a = { length: 1 };\na.length;",
        ),
        ("Remove unused 'a'", "import { a, b } from './m';\nb;", "import { b } from './m';\nb;"),
        ("Remove unused 'd'", "import d, { b } from './m';\nb;", "import { b } from './m';\nb;"),
        ("Remove unused import", "import { a, b } from './m';\nexport {};", "export {};"),
        ("Remove unused 'x'", "export {};\nconst x = 1;\n", "export {};\n"),
        (
            "Remove unused 'x'",
            "export {};\ndeclare function f(): number;\nconst x = f();\n",
            "export {};\ndeclare function f(): number;\nf();\n",
        ),
        (
            "Remove unused 'x'",
            "export {};\nconst { x, y } = { x: 1, y: 2 };\ny;\n",
            "export {};\nconst { y } = { x: 1, y: 2 };\ny;\n",
        ),
        ("Prefix 'x'", "export function f(x: number) {}\n", "export function f(_x: number) {}\n"),
        ("Remove unused 'T'", "export function f<T>() {}\n", "export function f() {}\n"),
        (
            "Replace 'infer U' with 'unknown'",
            "export type A<T> = T extends (infer U)[] ? 1 : 2;\n",
            "export type A<T> = T extends (unknown)[] ? 1 : 2;\n",
        ),
        (
            "Make the containing",
            "export function f(): number {\n  await 1;\n  return 1;\n}\n",
            "export async function f(): Promise<number> {\n  await 1;\n  return 1;\n}\n",
        ),
        (
            "Make the containing",
            "export const f = () => { await 1; };\n",
            "export const f = async () => { await 1; };\n",
        ),
        (
            "Use optional",
            "export function f(a?: { b: number }) { return a.b; }\n",
            "export function f(a?: { b: number }) { return a?.b; }\n",
        ),
        (
            "Assert that it is not null",
            "export function f(a?: { b: number }) { return a.b; }\n",
            "export function f(a?: { b: number }) { return a!.b; }\n",
        ),
        (
            "Add 'undefined'",
            "export class A { a: number; }\n",
            "export class A { a: number | undefined; }\n",
        ),
        (
            "Assert that it is assigned",
            "export class A { a: number; }\n",
            "export class A { a!: number; }\n",
        ),
        (
            "Remove 'override'",
            "export class A { override a() {} }\n",
            "export class A { a() {} }\n",
        ),
        ("Change 'const' to 'let'", "const a = 1;\na = 2;\n", "let a = 1;\na = 2;\n"),
        ("Remove the unused label", "x: for (;;) {}\n", "for (;;) {}\n"),
        (
            "Convert to 'unknown'",
            "export const a = 1 as string;\n",
            "export const a = 1 as unknown as string;\n",
        ),
        (
            "Remove the unused directive",
            "// @ts-expect-error\nexport const a = 1;\n",
            "export const a = 1;\n",
        ),
        (
            "Declare property 'b'",
            "export class A {\n  a = 1;\n  m() { this.b = 'x'; }\n}\n",
            "export class A {\n  b: string;\n  a = 1;\n  m() { this.b = 'x'; }\n}\n",
        ),
        (
            "Create function 'g'",
            "const a = 1;\ng(a, 'x');\n",
            "const a = 1;\ng(a, 'x');\n\nfunction g(a: number, arg1: string) {\n  throw new Error(\"Not implemented\");\n}\n",
        ),
        (
            "Ignore this error",
            "{\n  const a: string = 1;\n}\n",
            "{\n  // @ts-expect-error\n  const a: string = 1;\n}\n",
        ),
    ] {
        let marked = format!("/*|*/{source}");
        let module = "export const a = 1, b = 2;\nexport default 1;\n";
        assert_eq!(
            fix(&[("a.ts", &marked), ("m.ts", module)], title).as_deref(),
            Some(expected),
            "{title}: {source}"
        );
    }
}

#[test]
fn lint_reports_and_fixes() {
    const SOURCE: &str =
        "/*|*/declare function f(): Promise<number>;\nexport async function g() {\n  f();\n}\n";
    let config = ("tsconfig.json", r#"{"compilerOptions":{"lib":["es2020"],"strict":true}}"#);
    let messages = |oxlintrc: Option<&str>| -> Vec<String> {
        let mut files = vec![config, ("a.ts", SOURCE)];
        files.extend(oxlintrc.map(|text| (".oxlintrc.json", text)));
        let project = Project::new(&files);
        let report: lsproto::RelatedFullDocumentDiagnosticReport =
            project.typed(Method::TEXT_DOCUMENT_DIAGNOSTIC, "");
        project.close();
        report
            .items
            .into_iter()
            .filter(|item| item.source.as_deref() == Some("lint"))
            .map(|item| {
                let is_error = item.severity == Some(lsproto::DiagnosticSeverity::ERROR);
                let level = if is_error { "error" } else { "warning" };
                format!("{level} {}", item.code.unwrap().string.unwrap())
            })
            .collect()
    };
    assert_eq!(messages(None), ["warning no-floating-promises"]);
    let off = "{ // comment\n  \"rules\": { \"typescript/no-floating-promises\": \"off\", },\n}";
    assert_eq!(messages(Some(off)), Vec::<String>::new());
    let error = r#"{ "rules": { "typescript/no-floating-promises": ["error", {}] } }"#;
    assert_eq!(messages(Some(error)), ["error no-floating-promises"]);

    // The project chose its rules in a configuration that only its own linter reads.
    for (name, text) in [
        ("eslint.config.mjs", ""),
        (".eslintrc.json", ""),
        ("oxlint.config.ts", ""),
        ("package.json", r#"{"eslintConfig": {"root": true}}"#),
    ] {
        let files = [config, ("a.ts", SOURCE), (name, text)];
        let project = Project::new(&files);
        let report: lsproto::RelatedFullDocumentDiagnosticReport =
            project.typed(Method::TEXT_DOCUMENT_DIAGNOSTIC, "");
        project.close();
        assert!(report.items.iter().all(|item| item.source.as_deref() != Some("lint")), "{name}");
    }
    let project = Project::new(&[
        config,
        ("a.ts", SOURCE),
        ("eslint.config.mjs.bak", ""),
        ("package.json", r#"{"devDependencies": {"eslint": "9"}}"#),
    ]);
    let report: lsproto::RelatedFullDocumentDiagnosticReport =
        project.typed(Method::TEXT_DOCUMENT_DIAGNOSTIC, "");
    project.close();
    assert!(report.items.iter().any(|item| item.source.as_deref() == Some("lint")), "a backup");

    let project = Project::new(&[config, ("a.ts", SOURCE)]);
    let report: lsproto::RelatedFullDocumentDiagnosticReport =
        project.typed(Method::TEXT_DOCUMENT_DIAGNOSTIC, "");
    let diagnostics = tsrs_core::json::marshal(&report.items.to_json()).unwrap();
    let fixed: Vec<String> = project
        .code_actions("quickfix", &diagnostics)
        .into_iter()
        .map(|action| project.apply(action.edit.unwrap()).pop().unwrap().1)
        .collect();
    project.close();
    assert!(fixed.iter().any(|text| text.contains("  await f();")), "{fixed:?}");
}

/// Checks the fixes for the problems of a file, and that none is left out where `expected` has none.
fn assert_fixes(cases: &[(&str, &str, Option<&str>)]) {
    for &(title, source, expected) in cases {
        let marked = format!("/*|*/{source}");
        let array = "interface Array<T> { length: number; [index: number]: T }\n";
        let module = "export interface Item { id: number }\nexport abstract class Base {\n  abstract load(item: Item): Item;\n}\n";
        assert_eq!(
            fix(&[("a.ts", &marked), ("m.ts", module), ("lib.d.ts", array)], title).as_deref(),
            expected,
            "{title}: {source}"
        );
    }
}

#[test]
fn implements_abstract_members() {
    const TITLE: &str = "Implement inherited abstract class";
    assert_fixes(&[
        (
            TITLE,
            "abstract class A { abstract set a({ b }: { b: number }); }\nclass B extends A {\n}\n",
            Some(
                "abstract class A { abstract set a({ b }: { b: number }); }\nclass B extends A {\n    set a(value: { b: number; }) {\n        throw new Error(\"Method not implemented.\");\n    }\n}\n",
            ),
        ),
        (
            TITLE,
            "abstract class A { abstract run(): this; }\nclass B extends A {\n}\n",
            Some(
                "abstract class A { abstract run(): this; }\nclass B extends A {\n    run(): this {\n        throw new Error(\"Method not implemented.\");\n    }\n}\n",
            ),
        ),
        (
            TITLE,
            "const key = 'run' as const;\nabstract class A { abstract run(): void; abstract stop(): void; }\nclass B extends A {\n  [key]() {}\n}\n",
            Some(
                "const key = 'run' as const;\nabstract class A { abstract run(): void; abstract stop(): void; }\nclass B extends A {\n  stop(): void {\n      throw new Error(\"Method not implemented.\");\n  }\n  [key]() {}\n}\n",
            ),
        ),
        (
            TITLE,
            "abstract class A {\n  abstract a(b: string): number;\n  protected abstract c: string;\n  abstract get d(): number;\n  e() {}\n}\nclass B extends A {\n}\n",
            Some(
                "abstract class A {\n  abstract a(b: string): number;\n  protected abstract c: string;\n  abstract get d(): number;\n  e() {}\n}\nclass B extends A {\n    a(b: string): number {\n        throw new Error(\"Method not implemented.\");\n    }\n    protected c: string;\n    get d(): number {\n        throw new Error(\"Method not implemented.\");\n    }\n}\n",
            ),
        ),
        // What the class has stays, and the arguments of the base are put in.
        (
            TITLE,
            "abstract class A<T> {\n  abstract a(b: T): T;\n  abstract c(): void;\n}\nconst b = class extends A<number> {\n  c() {}\n};\n",
            Some(
                "abstract class A<T> {\n  abstract a(b: T): T;\n  abstract c(): void;\n}\nconst b = class extends A<number> {\n  a(b: number): number {\n      throw new Error(\"Method not implemented.\");\n  }\n  c() {}\n};\n",
            ),
        ),
        // Types get their imports.
        (
            TITLE,
            "import { Base } from './m';\nexport class B extends Base {\n}\n",
            Some(
                "import { Base, Item } from './m';\nexport class B extends Base {\n    load(item: Item): Item {\n        throw new Error('Method not implemented.');\n    }\n}\n",
            ),
        ),
    ]);
}

#[test]
fn adds_super_call() {
    const TITLE: &str = "Add missing 'super()' call";
    assert_fixes(&[
        (
            TITLE,
            "class A<T> { constructor(a: T[]) {} }\nclass B extends A<string> {\n  constructor(a: string[]) {\n  }\n}\n",
            Some(
                "class A<T> { constructor(a: T[]) {} }\nclass B extends A<string> {\n  constructor(a: string[]) {\n    super(a);\n  }\n}\n",
            ),
        ),
        (
            TITLE,
            "class A<T> { constructor(a: T); constructor(); constructor(a?: T) {} }\nclass B extends A<string> {\n  constructor(a: number) {\n  }\n}\n",
            Some(
                "class A<T> { constructor(a: T); constructor(); constructor(a?: T) {} }\nclass B extends A<string> {\n  constructor(a: number) {\n    super();\n  }\n}\n",
            ),
        ),
        (
            TITLE,
            "class A<T> { constructor(a: T) {} }\nclass B extends A<string> {\n  constructor(a: string) {\n  }\n}\n",
            Some(
                "class A<T> { constructor(a: T) {} }\nclass B extends A<string> {\n  constructor(a: string) {\n    super(a);\n  }\n}\n",
            ),
        ),
        (TITLE, "class A {}\nclass B extends A { constructor() {", None),
        (
            TITLE,
            "class A {}\nclass B extends A {\n  constructor() {}\n}\n",
            Some("class A {}\nclass B extends A {\n  constructor() {\n    super();\n  }\n}\n"),
        ),
        (
            TITLE,
            "class A {}\nclass B extends A {\n  a: number;\n  constructor() {\n    // First.\n    this.a = 1;\n  }\n}\n",
            Some(
                "class A {}\nclass B extends A {\n  a: number;\n  constructor() {\n    super();\n    // First.\n    this.a = 1;\n  }\n}\n",
            ),
        ),
        (
            TITLE,
            "class A {}\nclass B extends A { a: number; constructor() { this.a = 1; } }\n",
            Some(
                "class A {}\nclass B extends A { a: number; constructor() { super(); this.a = 1; } }\n",
            ),
        ),
        // What the base needs is passed on if the constructor has it.
        (
            TITLE,
            "class A { constructor(a: string, b?: number) {} }\nclass B extends A {\n  constructor(c: number, a: string) {\n  }\n}\n",
            Some(
                "class A { constructor(a: string, b?: number) {} }\nclass B extends A {\n  constructor(c: number, a: string) {\n    super(a);\n  }\n}\n",
            ),
        ),
        (
            TITLE,
            "class A { constructor(a: string) {} }\nclass B extends A {\n  constructor(a: number) {\n  }\n}\n",
            Some(
                "class A { constructor(a: string) {} }\nclass B extends A {\n  constructor(a: number) {\n    super();\n  }\n}\n",
            ),
        ),
    ]);
}

#[test]
fn adds_missing_properties() {
    const TITLE: &str = "Add missing properties";
    const TYPES: &str = "enum E { X, Y }\ninterface O { a: number; b: string; c?: number; d: boolean; e: E; f: 'x' | 'y'; g: string | null; h: { i: number }; j: (k: string) => void; 'l-m': number[] }\ninterface P { a: number; b: string }\ndeclare function f(p: P): void;\n";
    let cases = [
        (
            "export const o: O = {\n  a: 1, // One.\n};\n",
            "export const o: O = {\n  a: 1, // One.\n  b: \"\",\n  d: false,\n  e: E.X,\n  f: \"x\",\n  g: \"\",\n  h: {\n    i: 0\n  },\n  j: (k) => {\n    throw new Error(\"Function not implemented.\");\n  },\n  \"l-m\": [],\n};\n",
        ),
        ("export const p: P = { a: 1 };\n", "export const p: P = { a: 1, b: \"\" };\n"),
        ("export const p: P = {};\n", "export const p: P = {\n  a: 0,\n  b: \"\"\n};\n"),
        (
            "export const p: P = {\n  a: 1 // One.\n};\n",
            "export const p: P = {\n  a: 1, // One.\n  b: \"\"\n};\n",
        ),
        ("f({ b: 'x' });\n", "f({ b: 'x', a: 0 });\n"),
        (
            "type Q = { next: Q; '中-文': number };\nexport const q: Q = {};\n",
            "type Q = { next: Q; '中-文': number };\nexport const q: Q = {\n  next: {\n    next: undefined,\n    \"中-文\": 0\n  },\n  \"中-文\": 0\n};\n",
        ),
        (
            "export const q: { p: P } = { p: { a: 1 } };\n",
            "export const q: { p: P } = { p: { a: 1, b: \"\" } };\n",
        ),
        (
            "export function g(): P { return { a: 1 }; }\n",
            "export function g(): P { return { a: 1, b: \"\" }; }\n",
        ),
        (
            "export const g = (): P => ({ a: 1 });\n",
            "export const g = (): P => ({ a: 1, b: \"\" });\n",
        ),
        (
            "export let p: P | undefined;\np = { a: 1 };\n",
            "export let p: P | undefined;\np = { a: 1, b: \"\" };\n",
        ),
        (
            "export const p = { a: 1 } satisfies P;\n",
            "export const p = { a: 1, b: \"\" } satisfies P;\n",
        ),
    ];
    for (source, expected) in cases {
        let expected = format!("{TYPES}{expected}");
        assert_fixes(&[(TITLE, &format!("{TYPES}{source}"), Some(&expected))]);
    }
    assert_fixes(&[
        (TITLE, "export const o: { a: {}; b: number } = {\n  a: {}", None),
        (
            TITLE,
            "class A<T> { a?: T }\nexport const o: { a: A<number> } = {};\n",
            Some("class A<T> { a?: T }\nexport const o: { a: A<number> } = {\n  a: new A()\n};\n"),
        ),
        (
            TITLE,
            "class A { private constructor() {} }\nexport const o: { a: A } = {};\n",
            Some(
                "class A { private constructor() {} }\nexport const o: { a: A } = {\n  a: undefined\n};\n",
            ),
        ),
        (
            TITLE,
            "type U = { k: 'a' } | { k: 'b'; x: number; y: number };\nexport const u: U = { x: 1 };\n",
            Some(
                "type U = { k: 'a' } | { k: 'b'; x: number; y: number };\nexport const u: U = { x: 1, k: \"b\", y: 0 };\n",
            ),
        ),
        (
            TITLE,
            "class A {}\nexport const o: { a: typeof A; b: A } = {};\n",
            Some(
                "class A {}\nexport const o: { a: typeof A; b: A } = {\n  a: undefined,\n  b: new A()\n};\n",
            ),
        ),
        // Nothing is missing in the text: the type of the variable is wrong.
        (
            TITLE,
            &format!("{TYPES}declare const x: {{ a: number }};\nexport const p: P = x;\n"),
            None,
        ),
        (
            TITLE,
            "type U = { k: 'a'; x: number; y: number } | { k: 'b'; z: number };\nexport const u: U = { k: 'a' };\n",
            Some(
                "type U = { k: 'a'; x: number; y: number } | { k: 'b'; z: number };\nexport const u: U = { k: 'a', x: 0, y: 0 };\n",
            ),
        ),
        (
            TITLE,
            "export const o: { a: number; b: { n: number } } = { a: 1, /* c */ };\n",
            Some(
                "export const o: { a: number; b: { n: number } } = {\n  a: 1, /* c */\n  b: {\n    n: 0\n  }\n};\n",
            ),
        ),
        (TITLE, "export const o: { a: number } = { get a(): string { return 'b'; } };\n", None),
        (TITLE, "export const o: { a: number } = {", None),
    ]);
}

#[test]
fn declares_method() {
    const TITLE: &str = "Declare method";
    assert_fixes(&[
        (TITLE, "export class A {\n  m() {\n    this.n<string>(1);\n  }\n}\n", None),
        (
            TITLE,
            "export class A {\n  m(x: number, x2: number) {\n    this.n(x, x2, x);\n  }\n}\n",
            Some(
                "export class A {\n  m(x: number, x2: number) {\n    this.n(x, x2, x);\n  }\n  n(x: number, x2: number, x3: number) {\n    throw new Error(\"Method not implemented.\");\n  }\n}\n",
            ),
        ),
        (
            TITLE,
            "export class A {\n  m() {\n    this.n(eval);\n  }\n}\n",
            Some(
                "export class A {\n  m() {\n    this.n(eval);\n  }\n  n(arg0: any) {\n    throw new Error(\"Method not implemented.\");\n  }\n}\n",
            ),
        ),
        (
            TITLE,
            "export class A {\n  a = 1;\n  m(b: string) {\n    this.n(b, 1);\n  }\n  o() {}\n}\n",
            Some(
                "export class A {\n  a = 1;\n  m(b: string) {\n    this.n(b, 1);\n  }\n  n(b: string, arg1: number) {\n    throw new Error(\"Method not implemented.\");\n  }\n  o() {}\n}\n",
            ),
        ),
        (
            TITLE,
            "export class A {\n  m() {\n    this.n(undefined);\n  }\n}\n",
            Some(
                "export class A {\n  m() {\n    this.n(undefined);\n  }\n  n(arg0: undefined) {\n    throw new Error(\"Method not implemented.\");\n  }\n}\n",
            ),
        ),
        // The value is used.
        (
            TITLE,
            "export class A {\n  a: number = this.n();\n}\n",
            Some(
                "export class A {\n  n(): number {\n    throw new Error(\"Method not implemented.\");\n  }\n  a: number = this.n();\n}\n",
            ),
        ),
        (
            TITLE,
            "export class A {\n  static m() {\n    if (this.n()) {}\n  }\n}\n",
            Some(
                "export class A {\n  static m() {\n    if (this.n()) {}\n  }\n  static n(): any {\n    throw new Error(\"Method not implemented.\");\n  }\n}\n",
            ),
        ),
        // `this` is the object, not the class.
        (TITLE, "export class A {\n  a = { m() { this.n(); } };\n}\n", None),
        ("Declare property", "export class A {\n  a = { m() { this.n = 1; } };\n}\n", None),
        (
            "Declare property",
            "export class A {\n  static m() { this.n = 1; }\n}\n",
            Some("export class A {\n  static n: number;\n  static m() { this.n = 1; }\n}\n"),
        ),
    ]);
}

#[test]
fn removes_unused_parameter() {
    const TITLE: &str = "Remove unused";
    assert_fixes(&[
        (
            TITLE,
            "declare const mark: any;\n@mark class A { constructor(a: number, public b: number) {} }\ndeclare function make(c: new (a: number, b: number) => A): A;\nmake(A);\n",
            None,
        ),
        (
            TITLE,
            "declare const mark: any;\n@mark class A { constructor(a: number) {} }\ndeclare function inject<T>(c: new (...a: any[]) => T): T;\ninject(A);\n",
            Some(
                "declare const mark: any;\n@mark class A { constructor() {} }\ndeclare function inject<T>(c: new (...a: any[]) => T): T;\ninject(A);\n",
            ),
        ),
        (
            TITLE,
            "class A { constructor(a: number, public b: number) {} }\nexport const C = A.bind(null, 0);\n",
            None,
        ),
        (
            TITLE,
            "declare function read<T>(o: { f: (a: T) => void }): T;\nexport const n = read({ f: (a: number) => {} });\n",
            None,
        ),
        (
            TITLE,
            "const f = function g(a: number, b: number): number { return b ? g(0, b - 1) : 0; };\nf(0, 3);\n",
            None,
        ),
        (
            TITLE,
            "function f({ b }: { b: number }, a: number) { return b; }\nf({ b: 1 }, 2);\n",
            Some("function f({ b }: { b: number }) { return b; }\nf({ b: 1 });\n"),
        ),
        (TITLE, "function f(a: number, b = arguments.length) { return b; }\nf(1);\n", None),
        (
            TITLE,
            "declare const mark: any;\n@mark class A { constructor(a: number, public b: number) {} }\nconst C = A;\nnew C(1, 2);\n",
            None,
        ),
        (
            TITLE,
            "declare const mark: any;\n@mark class A { constructor(a: number) {} }\nexport const all = [A];\n",
            Some(
                "declare const mark: any;\n@mark class A { constructor() {} }\nexport const all = [A];\n",
            ),
        ),
        (
            TITLE,
            "declare function read<T>(f: (a: T) => void): T;\nexport const n = read((a: number) => {});\n",
            None,
        ),
        (
            TITLE,
            "declare function read<T>(f: (a: T[]) => void): T;\nexport const n = read((a: number[]) => {});\n",
            None,
        ),
        (
            TITLE,
            "declare function map<T>(f: (a: number, b: number) => T): T;\nmap((a, b: number) => a);\n",
            Some("declare function map<T>(f: (a: number, b: number) => T): T;\nmap((a) => a);\n"),
        ),
        (
            TITLE,
            "export const f: (a: number) => number = a => 1;\n",
            Some("export const f: (a: number) => number = () => 1;\n"),
        ),
        (TITLE, "function f(a: number,) {}\nf(1,);\n", Some("function f() {}\nf();\n")),
        (TITLE, "let n = 0;\nfunction f(a = ++n) {}\nf();\n", None),
        (
            TITLE,
            "declare const mark: any;\nclass A { constructor(@mark a?: number) {} }\nnew A();\n",
            None,
        ),
        (TITLE, "let n = 0;\nfunction f(a: any) {}\nf({ b: ++n });\n", None),
        (
            TITLE,
            "function f(a: any) {}\nf({ b: 1, c: [2], d() {} });\n",
            Some("function f() {}\nf();\n"),
        ),
        (
            TITLE,
            "function f(this: void, a: number, b: number) { return b; }\nf(1, 2);\n",
            Some("function f(this: void, b: number) { return b; }\nf(2);\n"),
        ),
        (TITLE, "function f(a: number) { return arguments[0]; }\nf(1);\n", None),
        (
            TITLE,
            "class A { constructor(a: number, public b: number) {} }\nconst C = A;\nnew C(1, 2);\n",
            None,
        ),
        (TITLE, "const f = ((a: number) => 1) satisfies (a: number) => number;\nf(1);\n", None),
        (
            TITLE,
            "const f = { g: (a: number) => 1 } satisfies { g(a: number): number };\nf.g(1);\n",
            None,
        ),
        (TITLE, "function f<T>(a: T): T[] { return []; }\nf(1);\n", None),
        (
            TITLE,
            "export function f(a: number, b: string) { return b; }\nf(1, 'x');\n",
            Some("export function f(b: string) { return b; }\nf('x');\n"),
        ),
        // Callbacks get their arguments from elsewhere: only the last can go.
        (
            TITLE,
            "declare function each(f: (a: number, b: number) => void): void;\neach((a, b) => { a; });\n",
            Some(
                "declare function each(f: (a: number, b: number) => void): void;\neach((a) => { a; });\n",
            ),
        ),
        (
            TITLE,
            "declare function each(f: (a: number, b: number) => void): void;\neach((a, b) => { b; });\n",
            None,
        ),
        (
            TITLE,
            "declare function each(f: (a: number) => void): void;\nfunction g(a: number) {}\neach(g);\n",
            None,
        ),
        (
            TITLE,
            "const f = (a: number, b: number) => b;\nf(1, 2);\n",
            Some("const f = (b: number) => b;\nf(2);\n"),
        ),
        (
            TITLE,
            "class A { constructor(a: number, private b: string) {} }\nclass B extends A { constructor() { super(1, 'x'); } }\nnew A(2, 'y');\nnew B();\n",
            Some(
                "class A { constructor(private b: string) {} }\nclass B extends A { constructor() { super('x'); } }\nnew A('y');\nnew B();\n",
            ),
        ),
        // Another class decides about the parameters.
        (
            TITLE,
            "class A { m(a: number) { a; } }\nexport class B extends A { m(a: number) {} }\n",
            None,
        ),
        (
            TITLE,
            "class A { m(a: number) {} }\nexport class B extends A { m(a: number) { a; } }\n",
            None,
        ),
        (
            TITLE,
            "interface I { n(): void }\nexport class B implements I { n() {} m(a: number) {} }\n",
            Some("interface I { n(): void }\nexport class B implements I { n() {} m() {} }\n"),
        ),
        // The argument does something.
        (TITLE, "declare function g(): number;\nfunction f(a: number) {}\nf(g());\n", None),
        (TITLE, "function f(...a: number[]) {}\nf(1, 2);\n", None),
        (TITLE, "(function (a: number) {})(1);\n", None),
        (TITLE, "function f(a: number) {}\n(f as any).call(null, 1);\n", None),
        // The result is the callback itself, and called with an argument.
        (
            TITLE,
            "declare function same<T extends (...a: any[]) => any>(f: T): T;\nsame((a: number) => {})(1);\n",
            None,
        ),
        (
            TITLE,
            "declare function same<T extends (...a: any[]) => any>(f: T): T;\nfunction f(a: number) {}\nsame(f)(1);\n",
            None,
        ),
        (
            TITLE,
            "declare function map<T>(f: (a: number, b: number) => T): T;\nmap((a, b) => a);\n",
            Some("declare function map<T>(f: (a: number, b: number) => T): T;\nmap((a) => a);\n"),
        ),
        (TITLE, "export class A { set a(b: number) {} }\n", None),
    ]);
}

/// The value of an attribute is no object literal.
#[test]
fn problem_of_an_attribute() {
    let file = "/*|*/declare namespace JSX { interface Element {} interface IntrinsicElements { p: { a: { b: number } } } }\nexport const p = <p a=\"b\" />;\n";
    let config = r#"{"compilerOptions":{"jsx":"preserve","strict":true}}"#;
    assert_eq!(fix(&[("a.tsx", file), ("tsconfig.json", config)], "Add missing properties"), None);
}

/// A template calls the method, too.
#[test]
fn removes_unused_parameter_of_component() {
    const PAGE: &str = "<button (click)=\"save(1)\">a</button>";
    const CHANGED: &str = "<button (click)=\"save()\">a</button>";
    for option in ["templateUrl: './user.html'".to_string(), format!("template: '{PAGE}'")] {
        let class = format!(
            "import {{ Component }} from '@angular/core'\n@Component({{ {option} }})\nexport class User {{ /*|*/save(a: number) {{}} }}\n"
        );
        let project = Project::new(&[
            ("package.json", r#"{"dependencies":{"@angular/core":"^20.0.0"}}"#),
            (
                "node_modules/@angular/core/index.d.ts",
                "export declare function Component(options: any): (target: any) => any\n",
            ),
            ("user.html", if option.contains("Url") { PAGE } else { "" }),
            ("user.ts", &class),
        ]);
        let report: lsproto::RelatedFullDocumentDiagnosticReport =
            project.typed(Method::TEXT_DOCUMENT_DIAGNOSTIC, "");
        let diagnostics = tsrs_core::json::marshal(&report.items.to_json()).unwrap();
        let actions = project.code_actions("quickfix", &diagnostics);
        let action = actions.into_iter().find(|action| action.title == "Remove unused 'a'");
        let edits = project.apply(action.expect("no fix").edit.unwrap());
        project.close();
        let edited: String = edits.into_iter().map(|(_, text)| text).collect();
        assert!(edited.contains(CHANGED), "{edited}");
        assert!(edited.contains("save() {}"), "{edited}");
    }
}
