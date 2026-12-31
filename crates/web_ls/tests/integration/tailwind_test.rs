use tsrs_lsproto::{self as lsproto, Json, Method, Value};

use crate::harness::Project;

const PACKAGE: (&str, &str) = ("package.json", r#"{ "devDependencies": { "tailwindcss": "4" } }"#);
const THEME: (&str, &str) =
    ("app.css", "@import \"tailwindcss\";\n@theme { --color-brand: #123456 }\n");

fn complete(files: &[(&str, &str)]) -> Vec<(String, String)> {
    let project = Project::new(files);
    let response: lsproto::CompletionResponse = project.typed(Method::TEXT_DOCUMENT_COMPLETION, "");
    project.close();
    let items = response.list.unwrap().items.into_iter();
    items.map(|item| (item.label, item.detail.unwrap_or_default())).collect()
}

#[test]
fn completion() {
    for (class, expected, css) in [
        ("p-/*|*/", "p-4", "padding: 1rem;"),
        ("p-1./*|*/", "p-1.5", "padding: 0.375rem;"),
        ("[&_[a='b']]:p-/*|*/", "[&_[a='b']]:p-4", "padding: 1rem;"),
        ("bg-br/*|*/", "bg-brand", "background-color: var(--color-brand);"),
        ("text-red-5/*|*/", "text-red-500", "color: var(--color-red-500);"),
        ("md:hover:-mt-/*|*/", "md:hover:-mt-2", "margin-top: -0.5rem;"),
        ("flex it/*|*/", "items-center", "align-items: center;"),
        ("ho/*|*/", "hover:", ""),
        ("gap/*|*/", "gap-", "gap: …;"),
        ("flex /*|*/", "gap-", "gap: …;"),
        (
            "conta/*|*/",
            "container",
            "width: 100%; @media (width >= 40rem) { max-width: 40rem;} @media (width >= 48rem) { max-width: 48rem;} \
             @media (width >= 64rem) { max-width: 64rem;} @media (width >= 80rem) { max-width: 80rem;} \
             @media (width >= 96rem) { max-width: 96rem;}",
        ),
    ] {
        let expected = (expected.to_string(), css.to_string());
        for (name, source) in [
            ("a.html", format!("<p class=\"{class}\"></p>\n")),
            ("a.tsx", format!("const a = <p className=\"{class}\" />;\n")),
            ("b.css", format!(".b {{ @apply {class}; }}\n")),
        ] {
            let found = complete(&[PACKAGE, THEME, (name, &source)]);
            assert!(found.contains(&expected), "{source}: {found:?}");
        }
    }
    let other = complete(&[("a.html", "<p class=\"p-/*|*/\"></p>\n")]);
    assert!(other.is_empty(), "{other:?}");
}

#[test]
fn hover() {
    for (class, expected) in [
        ("p-/*|*/4", Some("padding: 1rem;\n")),
        ("p-1/*|*/3", Some("padding: 3.25rem;\n")),
        ("w-1/*|*//2", Some("width: 50%;\n")),
        (
            "md:hover:bg-red-/*|*/500/50",
            Some(
                "@variant md {\n  @variant hover {\n    background-color: color-mix(in oklab, var(--color-red-500) 50%, transparent);\n  }\n}\n",
            ),
        ),
        ("tex/*|*/t-[#fff]", Some("color: #fff;\n")),
        ("text-/*|*/[13px]", Some("font-size: 13px;\n")),
        ("size-/*|*/4", Some("width: 1rem;\nheight: 1rem;\n")),
        ("unkn/*|*/own", None),
    ] {
        for (name, source) in [
            ("a.html", format!("<p class=\"a {class}\"></p>\n")),
            ("a.tsx", format!("const a = <p className=\"a {class}\" />;\n")),
        ] {
            let project = Project::new(&[PACKAGE, THEME, (name, &source)]);
            let response: lsproto::HoverResponse = project.typed(Method::TEXT_DOCUMENT_HOVER, "");
            project.close();
            let text =
                response.hover.and_then(|hover| hover.contents.markup_content).map(|c| c.value);
            let expected = expected.map(|css| format!("```css\n{css}```\n"));
            assert_eq!(text, expected, "{source}");
        }
    }
}

const THEMED: (&str, &str) = (
    "app.css",
    "@import \"tailwindcss\";\n@import \"./theme.css\";\n@theme inline { --color-surface: var(--surface); }\n\
     @theme { --breakpoint-3xl: 120rem; --color-mint: oklch(72% 0.11 178); }\n\
     @utility card { padding: 1rem; color: red }\n@custom-variant dark (&:is(.dark *));\n",
);
const IMPORTED: (&str, &str) =
    ("theme.css", "@theme { --color-leaf: #00ff00; --shadow-card: 0 1px 2px red }\n");

fn hover_of(file: (&str, &str)) -> Option<String> {
    let project = Project::new(&[PACKAGE, THEMED, IMPORTED, file]);
    let response: lsproto::HoverResponse = project.typed(Method::TEXT_DOCUMENT_HOVER, "");
    project.close();
    let text = response.hover?.contents.markup_content?.value;
    Some(text.strip_prefix("```css\n")?.strip_suffix("```\n")?.to_string())
}

#[test]
fn lists() {
    let expected = Some("padding: 1rem;\n".to_string());
    for (name, source) in [
        ("a.html", "<p [class]=\"b ? 'p-/*|*/4' : ''\"></p>\n"),
        ("a.html", "<p [ngClass]=\"{ 'a p-/*|*/4': b }\"></p>\n"),
        ("a.html", "<p ngClass=\"p-/*|*/4\"></p>\n"),
        ("a.html", "<p class=\"{{ b ? 'p-/*|*/4' : '' }}\"></p>\n"),
        ("a.vue", "<template><p :class=\"[b && 'p-/*|*/4']\" /></template>\n"),
        ("a.vue", "<template><p :class=\"`a ${b} p-/*|*/4`\" /></template>\n"),
        ("a.svelte", "<p class={b ? 'p-/*|*/4' : ''}></p>\n"),
        ("a.astro", "<p class:list={['a', { 'p-/*|*/4': b }]}></p>\n"),
        ("a.tsx", "const a = <p className={'p-/*|*/4'} />;\n"),
        ("a.tsx", "const a = <p className={cx('b', c && 'p-/*|*/4')} />;\n"),
        ("a.tsx", "const a = <p className={`b ${c ? 'p-/*|*/4' : ''}`} />;\n"),
        (
            "a.ts",
            "@Component({ template: `<p [class]=\"b ? 'p-/*|*/4' : ''\"></p>` })\nexport class A {}\n",
        ),
        ("b.css", ".b { @apply a p-/*|*/4 !important; }\n"),
    ] {
        assert_eq!(hover_of((name, source)), expected, "{source}");
    }
    for (name, source) in [
        ("a.html", "<!-- <p class=\"p-/*|*/4\"></p> -->\n"),
        ("a.html", "<p title=\"p-/*|*/4\"></p>\n"),
        ("a.tsx", "const a = cx('p-/*|*/4');\n"),
    ] {
        assert_eq!(hover_of((name, source)), None, "{source}");
    }
}

#[test]
fn generated() {
    for (class, expected) in [
        ("bg-/*|*/(--primary)", "background-color: var(--primary);"),
        ("text-/*|*/(length:--size)", "font-size: var(--size);"),
        ("border-/*|*/surface", "border-color: var(--surface);"),
        ("bg-/*|*/leaf", "background-color: var(--color-leaf);"),
        ("[scrollbar-gutter:/*|*/stable]", "scrollbar-gutter: stable;"),
        ("[color:/*|*/var(--a_b)]", "color: var(--a_b);"),
        ("ca/*|*/rd", "padding: 1rem;\ncolor: red;"),
        ("w-/*|*/[calc(1px+2px)]", "width: 3px;"),
        ("min-[992px]:p-/*|*/4", "@variant min-[992px] {\n  padding: 1rem;\n}"),
        ("[&_input]:p-/*|*/4", "@variant [&_input] {\n  padding: 1rem;\n}"),
        ("3xl:p-/*|*/4", "@variant 3xl {\n  padding: 1rem;\n}"),
        ("group-hover/a:p-/*|*/4", "@variant group-hover/a {\n  padding: 1rem;\n}"),
    ] {
        let source = format!("<p class=\"{class}\"></p>\n");
        assert_eq!(hover_of(("a.html", &source)), Some(format!("{expected}\n")), "{class}");
    }
    for class in ["hovr:p-/*|*/4", "p-/*|*/foo", "p-/*|*/1.3", "w-/*|*/[a(]", "bg-/*|*/red-500/x"] {
        assert_eq!(hover_of(("a.html", &format!("<p class=\"{class}\"></p>\n"))), None, "{class}");
    }
}

#[test]
fn names_of_the_project() {
    for (source, expected) in [
        ("<p class=\"border-su/*|*/\"></p>\n", "border-surface"),
        ("<p class=\"ca/*|*/\"></p>\n", "card"),
        ("<p class=\"3x/*|*/\"></p>\n", "3xl:"),
        ("<p class=\"group-ho/*|*/\"></p>\n", "group-hover:"),
        ("<p [ngClass]=\"{ 'bg-le/*|*/': b }\"></p>\n", "bg-leaf"),
        ("<p [class]=\"b ? 'shadow-ca/*|*/' : ''\"></p>\n", "shadow-card"),
    ] {
        let found = complete(&[PACKAGE, THEMED, IMPORTED, ("a.html", source)]);
        assert!(found.iter().any(|(name, _)| name == expected), "{source}: {found:?}");
    }
}

/// The colors as the text they are of and their channels.
fn colors(files: &[(&str, &str)]) -> Vec<String> {
    let project = Project::new(files);
    let value = project.request(lsproto::TEXT_DOCUMENT_DOCUMENT_COLOR_INFO.method, "").unwrap();
    let Value::Array(found) = value else { panic!("not a list") };
    let shown = found.iter().map(|found| {
        let part = |value: &Value, name: &str| {
            let Value::Object(members) = value else { panic!("not an object") };
            members.get(name).unwrap().clone()
        };
        let range = lsproto::Range::from_json(&part(found, "range")).unwrap();
        let channel = |name: &str| {
            let Value::Number(channel) = part(&part(found, "color"), name) else {
                panic!("{name}")
            };
            channel
        };
        let [red, green, blue] =
            ["red", "green", "blue"].map(|name| (channel(name) * 255.0).round());
        format!("{} {red} {green} {blue} {}", project.marked(range), channel("alpha"))
    });
    let shown = shown.collect();
    project.close();
    shown
}

#[test]
fn swatches() {
    let classes = "text-red-500 md:bg-leaf/50 bg-[#fff] border-mint p-4 text-transparent bg-surface [color:blue]";
    let expected = [
        "text-red-500 251 44 54 1",
        "md:bg-leaf/50 0 255 0 0.5",
        "bg-[#fff] 255 255 255 1",
        "border-mint 70 187 165 1",
        "[color:blue] 0 0 255 1",
    ];
    for (name, source) in [
        ("a.html", format!("/*|*/<p class=\"{classes}\"></p>\n")),
        ("a.tsx", format!("/*|*/const a = <p className=\"{classes}\" />;\n")),
    ] {
        assert_eq!(colors(&[PACKAGE, THEMED, IMPORTED, (name, &source)]), expected, "{source}");
        // Nothing without Tailwind or the stylesheet that loads it.
        assert!(colors(&[(name, &source)]).is_empty(), "{source}");
        assert!(colors(&[PACKAGE, (name, &source)]).is_empty(), "{source}");
    }
}

#[test]
fn families() {
    let theme = (
        "app.css",
        "@import \"tailwindcss\";\n@theme { --step-few: 2; --color-brand: #123456 }\n\
         @utility pace-* { --pace: --value(--step-*, integer, 'big', [integer]); }\n\
         @utility glow-* { --glow: --value(--color, [color]); --glow: color-mix(in oklch, --value(--color) calc(--modifier(integer) * 1%), red) }\n\
         @utility slide-* { left: --spacing(--value(number)); left: calc(--value(ratio) * 100%) }\n",
    );
    for (class, expected) in [
        ("pace-4", Some("--pace: 4;")),
        ("pace-few", Some("--pace: 2;")),
        ("pace-big", Some("--pace: big;")),
        ("pace-[8]", Some("--pace: 8;")),
        ("pace-1.5", None),
        ("pace-small", None),
        ("pace-[red]", None),
        ("pace", None),
        ("pace-4/2", None),
        ("glow-brand", Some("--glow: var(--color-brand);")),
        ("glow-[#fff]", Some("--glow: #fff;")),
        ("slide-2", Some("left: 0.5rem;")),
        ("slide-1/2", Some("left: 50%;")),
    ] {
        let source = format!("<p class=\"/*|*/{class}\"></p>\n");
        let project = Project::new(&[PACKAGE, theme, ("a.html", &source)]);
        let response: lsproto::HoverResponse = project.typed(Method::TEXT_DOCUMENT_HOVER, "");
        project.close();
        let found = response.hover.and_then(|hover| hover.contents.markup_content);
        let expected = expected.map(|css| format!("```css\n{css}\n```\n"));
        assert_eq!(found.map(|content| content.value), expected, "{class}");
    }
    for (typed, expected) in [
        ("shado", "shadow"),
        ("pace-f", "pace-few"),
        ("pace-b", "pace-big"),
        ("slide-1", "slide-1.5"),
        ("glow-br", "glow-brand"),
        ("bg-brand/5", "bg-brand/50"),
        ("text-sm/ti", "text-sm/tight"),
    ] {
        let source = format!("<p class=\"{typed}/*|*/\"></p>\n");
        let found = complete(&[PACKAGE, theme, ("a.html", &source)]);
        assert!(found.iter().any(|(name, _)| name == expected), "{typed}: {found:?}");
    }
}

#[test]
fn hover_of_own_classes() {
    let theme = (
        "app.css",
        "@import \"tailwindcss\";\n@utility page { @apply mx-auto w-full; }\n@utility touch {\n  top: 0;\n  &:hover {\n    left: 0; right: 0;\n  }\n}\n.dark .flex { color: red }\n\
         @utility hidden { top: 0 }\n@utility twice { top: 0 }\n@utility twice { left: 0 }\n\
         @utility tab-* { tab-size: --value(integer, --default(4)) }\n",
    );
    for (class, expected) in [
        ("page", "```css\n@apply mx-auto w-full;\n```\n"),
        ("hidden", "```css\ndisplay: none;\ntop: 0;\n```\n"),
        ("twice", "```css\ntop: 0;\nleft: 0;\n```\n"),
        ("tab", "```css\ntab-size: 4;\n```\n"),
        ("touch", "```css\ntop: 0;\n&:hover { left: 0; right: 0; }\n```\n"),
        (
            "flex",
            "```css\ndisplay: flex;\n```\napp.css\n```scss\n.dark .flex { color: red }\n```\n",
        ),
    ] {
        let source = format!("<p class=\"/*|*/{class}\"></p>\n");
        let project = Project::new(&[PACKAGE, theme, ("a.html", &source)]);
        let response: lsproto::HoverResponse = project.typed(Method::TEXT_DOCUMENT_HOVER, "");
        project.close();
        let found = response.hover.and_then(|hover| hover.contents.markup_content);
        assert_eq!(found.map(|content| content.value).as_deref(), Some(expected), "{class}");
    }
}

#[test]
fn color_presentations() {
    let color = r#"{"red":1,"green":0,"blue":0,"alpha":1}"#;
    for (class, expected) in [
        (
            "text-[#fff]",
            r#"[{"label":"text-[#ff0000]"},{"label":"text-[rgb(255_0_0)]"},{"label":"text-[hsl(0_100%_50%)]"}]"#,
        ),
        (
            "data-[a=b]:bg-[#fff]",
            r#"[{"label":"data-[a=b]:bg-[#ff0000]"},{"label":"data-[a=b]:bg-[rgb(255_0_0)]"},{"label":"data-[a=b]:bg-[hsl(0_100%_50%)]"}]"#,
        ),
        ("text-red-500", "[]"),
        ("bg-[light-dark(#fff,#000)]", "[]"),
        ("shadow-[0_0_4px_#fff]", "[]"),
        ("bg-[oklch(44%_0.16_303)]", "[]"),
    ] {
        let source = format!("<p class=\"/*<*/{class}/*>*/\"></p>\n");
        let project = Project::new(&[PACKAGE, THEME, ("a.html", &source)]);
        let extra = format!(",\"color\":{color}");
        let value =
            project.request(lsproto::TEXT_DOCUMENT_COLOR_PRESENTATION_INFO.method, &extra).unwrap();
        assert_eq!(tsrs_core::json::marshal(&value).unwrap(), expected);
        project.close();
    }
}

#[test]
fn old_version() {
    let old = ("package.json", r#"{ "devDependencies": { "tailwindcss": "^3.4.0" } }"#);
    let found = complete(&[old, ("a.html", "<p class=\"p-/*|*/\"></p>\n")]);
    assert!(found.is_empty(), "{found:?}");
}

/// Each stylesheet that loads Tailwind is for the files around it.
#[test]
fn several_stylesheets() {
    let one = ("one/app.css", "@import \"tailwindcss\";\n@theme { --color-one: #111111 }\n");
    let two = ("two/app.css", "@import \"tailwindcss\";\n@theme { --color-two: #222222 }\n");
    let html = "/*|*/<p class=\"bg-one bg-two\"></p>\n";
    for (name, expected) in [
        ("one/a.html", vec!["bg-one 17 17 17 1"]),
        ("two/a/b.html", vec!["bg-two 34 34 34 1"]),
        // Which one it is for is not known.
        ("a.html", vec![]),
    ] {
        assert_eq!(colors(&[PACKAGE, one, two, (name, html)]), expected, "{name}");
    }
    // What loads Tailwind can be in a file of its own.
    let load = ("one/tw.css", "@import \"tailwindcss\";\n");
    let theme = ("one/ui.css", "@theme { --color-one: #111111 }\n");
    let entry = ("one/app.css", "@import \"./tw.css\";\n@import \"./ui.css\";\n");
    let html = ("one/a.html", html);
    assert_eq!(colors(&[PACKAGE, load, theme, entry, two, html]), ["bg-one 17 17 17 1"]);
    // Without one that loads it, all are for all.
    let a = ("a.css", "@theme { --color-one: #111111 }\n");
    let b = ("b.css", "@theme { --color-two: #222222 }\n");
    for (typed, expected) in [("bg-on", "bg-one"), ("bg-tw", "bg-two"), ("p-", "p-4")] {
        let source = format!("<p class=\"{typed}/*|*/\"></p>\n");
        let found = complete(&[PACKAGE, a, b, ("a.html", &source)]);
        assert!(found.iter().any(|(name, _)| name == expected), "{typed}: {found:?}");
    }
}

#[test]
fn changes_on_disk() {
    let tokens = "node_modules/tokens/theme.css";
    let project = Project::new(&[
        ("package.json", "{}"),
        ("app.css", "@import \"tailwindcss\";\n@import \"tokens\";\n"),
        ("node_modules/tokens/package.json", r#"{ "style": "theme.css" }"#),
        (tokens, "@theme { --color-brand: #ff0000 }\n"),
        ("a.html", "/*|*/<p class=\"bg-brand\"></p>\n"),
    ]);
    let colors = || {
        let method = lsproto::TEXT_DOCUMENT_DOCUMENT_COLOR_INFO.method;
        tsrs_core::json::marshal(&project.request(method, "").unwrap()).unwrap()
    };
    assert_eq!(colors(), "[]");
    project.change_on_disk("package.json", Some(PACKAGE.1));
    assert!(colors().contains(r#""red":1"#), "{}", colors());
    project.change_on_disk(tokens, Some("@theme { --color-brand: #0000ff }\n"));
    assert!(colors().contains(r#""red":0"#), "{}", colors());
    project.close();
}

#[test]
fn completion_with_a_prefix() {
    let theme =
        ("app.css", "@import \"tailwindcss\" prefix(tw);\n@source not inline(\"tw:flex\");\n");
    for (typed, expected, missing) in [("t", "tw:", "text-"), ("tw:fl", "tw:flex-row", "tw:flex")] {
        let source = format!("<p class=\"{typed}/*|*/\"></p>\n");
        let found = complete(&[PACKAGE, theme, ("a.html", &source)]);
        let has = |name: &str| found.iter().any(|(own, _)| own == name);
        assert!(has(expected) && !has(missing), "{typed}: {found:?}");
    }
}

/// Without Tailwind other languages answer as before.
#[test]
fn projects_without_tailwind() {
    let script = "let className: 'small' | 'large'; className = \"/*|*/\";\n";
    let found = complete(&[("a.tsx", script), ("b.css", ".card { top: 0 }\n")]);
    assert!(found.iter().any(|(name, _)| name == "small"), "{found:?}");
    let html = "<input placeholder='Try class=\"ca/*|*/\"'>\n";
    let found = complete(&[("a.html", html), ("b.css", ".card { top: 0 }\n")]);
    assert!(found.is_empty(), "{found:?}");
    let html = "<script></SCRIPT><p class=\"ca/*|*/\"></p>\n";
    let found = complete(&[("a.html", html), ("b.css", ".card { top: 0 }\n")]);
    assert!(found.iter().any(|(name, _)| name == "card"), "{found:?}");
    let html = "<style-card><p class=\"ca/*|*/\"></p></style-card>\n";
    let found = complete(&[("a.html", html), ("b.css", ".card { top: 0 }\n")]);
    assert!(found.iter().any(|(name, _)| name == "card"), "{found:?}");
    let css = "/*|*/.x { color: oklch(50% 0.1 1e999); background: red }\n";
    assert_eq!(colors(&[("a.css", css)]), ["red 255 0 0 1"]);
}

/// Text that nobody writes has to be answered too, and soon.
#[test]
fn unusual_text() {
    let theme = format!(
        "@import \"tailwindcss\";\n@theme {{ --color-loop: {}; --color-deep: {}red{} }}\n",
        "var(--color-loop) ".repeat(10),
        "(".repeat(50_000),
        ")".repeat(50_000),
    );
    let steps = (1..6).map(|i| format!("; --x{i}: ") + &format!("var(--x{})", i + 1).repeat(100));
    let steps = steps.collect::<String>();
    let stall = "var(--x1)".repeat(100);
    let theme =
        format!("{theme}@theme {{ --color-stall: {stall}{steps}; --x6: var(--missing,) }}\n");
    let many = |text: &str| text.repeat(20_000);
    let conflicts = (0..2_000).map(|i| format!("data-k{i}:p-2 data-k{i}:p-4 "));
    for (name, source) in [
        ("a.html", "<p class=\"content-['var(--x']\"></p>".to_string()),
        ("a.html", "<p class=\"bg-loop bg-deep bg-stall bg-red-500/[1e999%]\"></p>".to_string()),
        ("a.html", format!("<p class=\"{}\"></p>", conflicts.collect::<String>())),
        ("a.html", format!("<p class=\"{}\"></p>", "flex ".repeat(5_000))),
        ("a.html", format!("<p class=\"{}hover:flex\"></p>", many("group-"))),
        ("a.html", format!("<p class=\"w-[calc({}1px{})]\"></p>", many("("), many(")"))),
        ("a.html", format!("<p class=\"w-[calc({}1px{})]\"></p>", "(".repeat(90), ")".repeat(90))),
        ("a.html", many("<style ")),
        ("a.tsx", format!("const a = <p{}", many(" className={\"a\""))),
        ("a.css", many("@apply p-1 ")),
        ("a.css", " @source".repeat(2_000)),
        ("a.css", format!("a {{ color: {}", "theme(".repeat(2_000))),
        ("a.html", "<p class=\"日本 bg-[日本] [日:本] 日-[#fff]/日 -\u{301}-[x\"></p>".to_string()),
    ] {
        let source = format!("/*|*/{source}\n");
        let start = std::time::Instant::now();
        let files = [PACKAGE, ("app.css", &*theme), (name, &*source)];
        colors(&files);
        let time = start.elapsed();
        assert!(time.as_secs() < 20, "{}: {time:?}", source.chars().take(60).collect::<String>());
    }
}

#[test]
fn css_of_the_project() {
    let theme = (
        "app.css",
        "@import \"tailwindcss\";\n@theme { --shadow: 0 0 8px red; --breakpoint-*: initial; --breakpoint-md: 48rem; --size-sm: 1rem; --size-lg: 2rem }\n\
         @source not inline(\"flex\");\n.flex { display: grid }\n\
         @utility cell-* { & > * { order: --value(integer); z-index: --modifier(integer); } }\n\
         @utility slide-* { & > * { left: calc(--value(ratio) * 100%); left: --spacing(--value(number)); } }\n\
         @utility panel-* { width: --value(--size-*); height: --modifier(--size-*); }\n",
    );
    for (class, expected, other) in [
        ("shadow", "0 0 8px var(--tw-shadow-color, red)", "3px"),
        ("container", "@media (width >= 48rem) { max-width: 48rem; }", "40rem"),
        ("flex", "display: grid", "display: flex"),
        ("cell-2", "order: 2;", "z-index"),
        ("cell-2/3", "z-index: 3;", "--modifier"),
        ("slide-1/2", "1 / 2 * 100%", "0.25rem"),
        ("drop-shadow", ") drop-shadow(", "none"),
        ("p-4!", "padding: 1rem !important;", "1rem;"),
        ("cell-2!", "order: 2 !important;", "order: 2;"),
    ] {
        let source = format!("<p class=\"/*|*/{class}\"></p>\n");
        let project = Project::new(&[PACKAGE, theme, ("a.html", &source)]);
        let response: lsproto::HoverResponse = project.typed(Method::TEXT_DOCUMENT_HOVER, "");
        project.close();
        let found = response.hover.and_then(|hover| hover.contents.markup_content);
        let text = found.unwrap().value;
        assert!(text.contains(expected) && !text.contains(other), "{class}: {text}");
    }
    for (typed, expected, missing) in [
        ("panel-sm/l", "panel-sm/lg", "panel-sm/loose"),
        ("group-", "group-last:", "group-md:"),
        ("", "md:", "lg:"),
        ("ma", "max-md:", "max-lg:"),
    ] {
        let source = format!("<p class=\"{typed}/*|*/\"></p>\n");
        let found = complete(&[PACKAGE, theme, ("a.html", &source)]);
        let has = |name: &str| found.iter().any(|(own, _)| own == name);
        assert!(has(expected) && !has(missing), "{typed}: {found:?}");
    }
}

#[test]
fn colors_of_variables() {
    let steps = (1..20).map(|i| format!("--c{i}: var(--c{}, red); ", i + 1)).collect::<Vec<_>>();
    let theme = format!(
        "@import \"tailwindcss\";\n@theme {{ --color-ink: var(--c1); {}--c20: #0000ff; --color-a-1\\.5: #123456; --color-card: var(--color-a-1\\.5, #fff) }}\n",
        steps.concat(),
    );
    let html = ("a.html", "/*|*/<p class=\"bg-ink bg-card\"></p>\n");
    let expected = ["bg-ink 0 0 255 1", "bg-card 18 52 86 1"];
    assert_eq!(colors(&[PACKAGE, ("app.css", &theme), html]), expected);
}

/// A class of Tailwind to which a stylesheet adds has a color only if it still sets nothing else.
#[test]
fn colors_of_own_classes() {
    let theme = (
        "app.css",
        "@import \"tailwindcss\";\n@theme { --color-brand: #ff0000 }\n@utility card { border-color: red }\n\
         @utility applied { @apply p-4; border-color: red }\n@utility nested { border-color: red; &:hover{margin:0} }\n\
         @utility text-brand { @apply p-4 }\n@utility fill-brand { fill: #ff0000 }\n\
         @utility bg-* { outline-style: --value(--color-*); padding: 4px }\n",
    );
    let html = "/*|*/<p class=\"card applied nested text-brand fill-brand bg-brand\"></p>\n";
    let expected = ["card 255 0 0 1", "fill-brand 255 0 0 1"];
    assert_eq!(colors(&[PACKAGE, theme, ("a.html", html)]), expected);
}

#[test]
fn colors_of_inline_styles() {
    let source = "/*|*/@Component({ template: '', styles: `a { color: #ff0000 }` })\nclass A {}\n";
    assert_eq!(colors(&[("a.ts", source)]), ["#ff0000 255 0 0 1"]);
}

/// The ranges of the colors of a template in a script lead back to its classes.
#[test]
fn colors_of_templates() {
    for (class, expected) in [("bg-red-500", "[]"), ("bg-[#fff]", "bg-[#ff0000]")] {
        let source = format!(
            "@Component({{ template: '<p class=/*<*/{class}/*>*/></p>' }})\nclass A {{}}\n"
        );
        let project = Project::new(&[PACKAGE, THEME, ("a.ts", &source)]);
        let color = ",\"color\":{\"red\":1,\"green\":0,\"blue\":0,\"alpha\":1}";
        let value =
            project.request(lsproto::TEXT_DOCUMENT_COLOR_PRESENTATION_INFO.method, color).unwrap();
        project.close();
        let text = tsrs_core::json::marshal(&value).unwrap();
        assert!(text.contains(expected), "{class}: {text}");
    }
}
