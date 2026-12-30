//! The tests of Angular's own type checker of templates, with what `ngc` 22.4.0-next.2 reports for each.
//!
//! The programs are those of packages/compiler-cli/test/ngtsc (`template_typecheck_spec.ts`, `defer_spec.ts`,
//! `host_bindings_type_check_spec.ts`, `host_directives_spec.ts`, `authoring_*_spec.ts`, `scope_spec.ts` and
//! `standalone_spec.ts`) at commit
//! 712a14a9a12f0ae80bfca94a35e28ce813f2f477, with the classes exported. Left out are those about other output than
//! errors, about mistakes in classes and options, and with more packages.
//!
//! Copyright (c) 2010-2026 Google LLC. See licenses/Angular-LICENSE.

use tsrs_lsproto::{self as lsproto, Method};

use crate::harness::{Project, offset};

struct Case {
    name: &'static str,
    /// `angularCompilerOptions`
    options: &'static str,
    files: &'static [(&'static str, &'static str)],
    /// The file, the line, the column and the length in bytes, and the code with the text it is at, or the start of that.
    errors: &'static [(&'static str, (usize, usize, usize), &'static str)],
}

const STRICT: &str = r#"{"strictTemplates":true}"#;
const COMPILER_OPTIONS: &str = r#"{"strictPropertyInitialization":false,"experimentalDecorators":true,"skipLibCheck":true,"target":"es2015","module":"es2015","moduleResolution":"bundler","lib":["es2015","dom"],"types":[]}"#;
const PARTS: usize = 8;

/// An error in a file: its code and where it is.
type Found = (i32, usize, usize);

fn errors(case: &Case, file: &str) -> Vec<Found> {
    let config = format!(
        r#"{{"compilerOptions":{COMPILER_OPTIONS},"angularCompilerOptions":{}}}"#,
        case.options
    );
    let animations = "export declare class AnimationEvent { element: any }\n";
    let opened = format!("/*|*/{}", case.files.iter().find(|(name, _)| *name == file).unwrap().1);
    let mut files = vec![
        ("package.json", r#"{"dependencies":{"@angular/core":"22.4.0"}}"#),
        ("node_modules/@angular/core/package.json", r#"{"version":"22.4.0"}"#),
        ("node_modules/@angular/core/index.d.ts", include_str!("angular_core.d.ts")),
        ("node_modules/@angular/common/index.d.ts", include_str!("angular_common.d.ts")),
        ("node_modules/@angular/animations/index.d.ts", animations),
        ("tsconfig.json", &config),
    ];
    files.extend(case.files.iter().filter(|(name, _)| *name != file));
    files.push((file, &opened));
    let project = Project::new(&files);
    let report: lsproto::RelatedFullDocumentDiagnosticReport =
        project.typed(Method::TEXT_DOCUMENT_DIAGNOSTIC, "");
    project.close();
    let text = &opened["/*|*/".len()..];
    report
        .items
        .iter()
        .filter(|item| item.severity == Some(lsproto::DiagnosticSeverity::ERROR))
        .map(|item| {
            let code = item.code.as_ref().and_then(|code| code.integer).unwrap_or_default();
            (code, offset(text, item.range.start), offset(text, item.range.end))
        })
        .collect()
}

/// Whether Angular and TypeScript give the same problem these codes: which one it is depends on the code that is
/// generated for a template.
fn is_same(a: i32, b: i32) -> bool {
    let classes: [&[i32]; 3] = [
        &[2322, 2345, 2353, 2559, 2739, 2740, 2741, 2769],
        &[2339, 2551, 2304, 2552],
        &[2531, 2532, 2533, 2721, 2722, 18047, 18048, 18049],
    ];
    a == b || classes.iter().any(|class| class.contains(&a) && class.contains(&b))
}

/// The value of `[name]="value"` whose name is at a range: Angular marks the name of an input where web-ls marks its value.
fn value_of(text: &str, start: usize, end: usize) -> Option<(usize, usize)> {
    let before = text[..start].ends_with(['[', '(']);
    let value = text[end..].trim_start_matches([']', ')']).strip_prefix('=')?;
    let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''))?;
    let from = text.len() - value.len() + 1;
    let is_name = before || text[..start].ends_with(char::is_whitespace);
    is_name.then_some((from, from + text[from..].find(quote)?))
}

/// Where something is, as `line:column-column`.
fn place(text: &str, start: usize, end: usize) -> String {
    let line = text[..start].matches('\n').count() + 1;
    let from = start - text[..start].rfind('\n').map_or(0, |at| at + 1) + 1;
    format!("{line}:{from}-{}", from + (end - start))
}

/// What differs from the errors of Angular, with the places.
fn differences(case: &Case) -> Vec<String> {
    let mut result = Vec::new();
    for &(file, text) in case.files.iter().filter(|(file, _)| !file.contains(".d.")) {
        let mut found = errors(case, file);
        for &(_, (line, column, length), error) in
            case.errors.iter().filter(|(name, ..)| *name == file)
        {
            let (code, marked) = error.split_once(' ').unwrap();
            let code = code.trim_start_matches("NG").parse().unwrap();
            let before: usize = text.split_inclusive('\n').take(line - 1).map(str::len).sum();
            let start = before + column - 1;
            let end = start + length;
            assert!(text[start..].starts_with(marked), "{}", case.name);
            let value = match code {
                // Angular marks the whole tag and the whole attribute where web-ls marks their names.
                8001 | 8002 | 8008 => Some((start, end)),
                _ => value_of(text, start, end),
            };
            let is_at = |&(other, from, to): &Found| {
                is_same(code, other)
                    && ((from, to) == (start, end)
                        || value.is_some_and(|(start, end)| start <= from && to <= end))
            };
            match found.iter().position(is_at) {
                Some(index) => drop(found.remove(index)),
                None => result.push(format!("no {} {error}", place(text, start, end))),
            }
        }
        result.extend(
            found.iter().map(|&(code, start, end)| format!("{} {code}", place(text, start, end))),
        );
    }
    result
}

/// Checks every `PARTS`th case, so that the parts run at the same time.
fn check(part: usize) {
    let mut wrong = Vec::new();
    for case in CASES.iter().skip(part).step_by(PARTS) {
        let differences = differences(case);
        let mut known = KNOWN.iter().flat_map(|(_, cases)| *cases);
        let known = known.find(|(name, _)| *name == case.name).map_or(&[][..], |(_, known)| known);
        if differences != known {
            wrong.push(format!("{}: {differences:?}", case.name));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn known_cases_exist() {
    for (name, _) in KNOWN.iter().flat_map(|(_, cases)| *cases) {
        assert!(CASES.iter().any(|case| case.name == *name), "{name}");
    }
}

#[test]
fn part_1() {
    check(0);
}

#[test]
fn part_2() {
    check(1);
}

#[test]
fn part_3() {
    check(2);
}

#[test]
fn part_4() {
    check(3);
}

#[test]
fn part_5() {
    check(4);
}

#[test]
fn part_6() {
    check(5);
}

#[test]
fn part_7() {
    check(6);
}

#[test]
fn part_8() {
    check(7);
}

type Known = (&'static str, &'static [&'static str]);

/// Why cases are not like Angular yet, and what differs in each. This has to change with what is fixed.
const KNOWN: &[(&str, &[Known])] = &[
    (
        "Templates are not read like Angular reads them in all cases",
        &[
            (
                "should not allow references to the default content of ng-content",
                &["no 10:7-12 2339 input"],
            ),
            (
                "deferred blocks > should check `prefetch when` trigger expression",
                &["no 6:51-65 2339 does_not_exist"],
            ),
            (
                "deferred blocks > should check `hydrate when` trigger expression",
                &["no 6:50-64 2339 does_not_exist"],
            ),
            (
                "deferred blocks > should check that functions are invoked in `when` trigger",
                &["no 5:27-31 2774 flag"],
            ),
            (
                "deferred blocks > should check that functions are invoked in `prefetch when` trigger",
                &["no 5:45-49 2774 flag"],
            ),
            (
                "deferred blocks > should check that functions are invoked in `hydrate when` trigger",
                &["no 5:35-39 2774 flag"],
            ),
        ],
    ),
    (
        "Bindings of the host (`host`, `@HostBinding` and `@HostListener`) are not checked",
        &[
            (
                "should check the value of an attribute host binding",
                &["no 6:33-45 2339 doesNotExist"],
            ),
            ("should check the value of a style host binding", &["no 6:37-49 2339 doesNotExist"]),
            ("should check the value of a class host binding", &["no 6:35-47 2339 doesNotExist"]),
            (
                "should check the value of an animation host binding",
                &["no 6:40-52 2339 doesNotExist"],
            ),
            (
                "should check the value of a property host binding",
                &["no 6:28-40 2339 doesNotExist"],
            ),
            ("should validate host bidings against the schema", &["no 6:11-16 NG8002 [foo]"]),
            (
                "host bindings > should infer the element name from the selector",
                &["no 7:11-16 NG8002 [foo]"],
            ),
            (
                "host bindings > should report if one tag name supports a property, but another one does not",
                &["no 7:11-18 NG8002 [value]"],
            ),
            ("should check host event listeners", &["no 7:34-40 2345 $event"]),
            ("should check host event listeners with a target", &["no 7:43-49 2345 $event"]),
            ("should check @HostListener with a target", &["no 9:37-43 2345 $event"]),
            (
                "should check legacy host animation event listeners",
                &["no 7:36-47 2554 handleEvent"],
            ),
            (
                "should check animation event listeners in `host` object",
                &["no 7:42-48 2345 $event"],
            ),
            (
                "should check animation event listeners in `@HostListener`",
                &["no 9:36-42 2345 $event"],
            ),
            (
                "should not leak @let from the template into the host bindings",
                &["no 5:30-33 2339 bar"],
            ),
            (
                "should not leak local reference from the template into the host bindings",
                &["no 5:30-33 2339 bar"],
            ),
            (
                "should be able to report diagnostics both from a static inline template and host bindings",
                &["no 6:24-40 2339 doesNotExistHost"],
            ),
            (
                "should be able to report diagnostics both from an external template and host bindings",
                &["no 6:24-40 2339 doesNotExistHost"],
            ),
            (
                "should be able to report diagnostics both from a dynamic template and host bindings",
                &["no 7:21-28 2339 doesNot", "no 8:24-40 2339 doesNotExistHost"],
            ),
            ("should check @HostBinding decorator with no arguments", &["no 6:18-21 NG8002 foo"]),
            (
                "should check @HostBinding decorator with a string argument",
                &["no 6:17-20 NG8002 foo"],
            ),
            (
                "should check @HostListener decorator that does not pass enough arguments",
                &["no 6:26-37 2554 handleClick"],
            ),
            (
                "should check @HostListener decorator that passes too many arguments",
                &["no 6:28-34 2554 $event"],
            ),
            ("should infer the type of @HostListener parameters", &["no 6:28-34 2345 $event"]),
            (
                "should ignore @HostListener parameters that are not static",
                &["no 8:32-35 2554 two"],
            ),
            (
                "host bindings > should report diagnostic on the entire expression of property binding if node contains escaped string",
                &["no 6:19-50 2339 prefix + \\'123\\' + doesNotExist"],
            ),
            (
                "host bindings > should report diagnostic on the entire expression of event binding if node contains escaped string",
                &["no 6:17-37 2345 handleClick(\\'foo\\')"],
            ),
            (
                "host bindings > should preserve diagnostic location of nodes that occur before escaped string",
                &["no 6:35-38 2345 123"],
            ),
            (
                "should check host bindings on a directive",
                &[
                    "no 7:28-54 2339 literalBindingDoesNotExist",
                    "no 8:17-44 2339 literalListenerDoesNotExist",
                    "no 17:3-33 2554 directiveDecoratorHostListener",
                    "no 14:17-20 NG8002 foo",
                ],
            ),
            (
                "host bindings > should check component listening to own output",
                &["no 6:42-48 2345 $event"],
            ),
            (
                "should check component listening to output from host directive",
                &["no 11:36-42 2345 $event"],
            ),
            (
                "should check component listening to own output and from host directive",
                &["no 11:42-48 2345 $event", "no 11:42-48 2345 $event"],
            ),
            (
                "host bindings > should check directive listening to own output",
                &["no 5:42-48 2345 $event"],
            ),
            (
                "should check directive listening to output from host directive",
                &["no 10:36-42 2345 $event"],
            ),
            (
                "should check directive listening to own output and from host directive",
                &["no 10:42-48 2345 $event", "no 10:42-48 2345 $event"],
            ),
            ("host bindings > should check generic component", &["no 6:23-35 2339 doesNotExist"]),
        ],
    ),
    (
        "The inputs and outputs of host directives are not known",
        &[
            (
                "input coercion > should type check inputs with a transform function coming from a host directive",
                &["no 15:26-29 2322 val"],
            ),
            (
                "host directives > should check bindings to host directive inputs",
                &["no 19:24-29 2322 input", "no 19:46-51 2322 alias"],
            ),
            (
                "host directives > should check bindings to host directive outputs",
                &["no 24:40-46 2345 $event", "no 25:40-46 2345 $event"],
            ),
            (
                "host directives > should not pick up host directive inputs/outputs that have not been exposed",
                &["no 19:73-79 2345 $event"],
            ),
            (
                "host directives > should check references to host directives",
                &["no 18:52-59 2345 hostDir"],
            ),
            (
                "host directives > should check bindings to inherited host directive inputs",
                &["no 22:24-29 2322 input", "no 22:46-51 2322 alias"],
            ),
            (
                "host directives > should check bindings to inherited host directive outputs",
                &["no 27:40-46 2345 $event", "no 28:40-46 2345 $event"],
            ),
            (
                "host directives > should check bindings to aliased host directive inputs",
                &["no 19:24-37 2322 ownInputAlias", "no 19:54-65 2322 customAlias"],
            ),
            (
                "host directives > should check bindings to aliased host directive outputs",
                &["no 24:46-52 2345 $event", "no 25:43-49 2345 $event"],
            ),
            (
                "host directives > should check bindings to inherited host directive inputs 2",
                &["no 24:24-29 2322 input", "no 24:46-51 2322 alias"],
            ),
            (
                "host directives > should check bindings to inherited host directive outputs 2",
                &["no 29:40-46 2345 $event", "no 30:40-46 2345 $event"],
            ),
            (
                "host directives > generic host directive used by hosts that expose different inputs > should infer the type when the host exposing more inputs comes first",
                &["no 30:64-70 2345 $event"],
            ),
            (
                "ngtsc module scopes > diagnostics > ngtsc host directives compilation > de-duplication > should expose original inputs if a directive matches both as a host directive and through the template",
                &["no 18:42-65 NG8002 [valueAlias]=\"greeting\""],
            ),
            (
                "ngtsc module scopes > diagnostics > ngtsc host directives compilation > de-duplication > should expose original outputs if a directive matches both as a host directive and through the template",
                &["no 18:84-90 2345 $event"],
            ),
            (
                "ngtsc module scopes > diagnostics > ngtsc host directives compilation > de-duplication > should combine inputs configuration if host directive is exposed multiple times with non-conflicting configurations",
                &["no 24:24-29 2322 value", "no 24:43-53 2322 otherAlias"],
            ),
            (
                "ngtsc module scopes > diagnostics > ngtsc host directives compilation > de-duplication > should combine inputs configuration if host directive is exposed multiple times with identical configurations",
                &["no 23:24-29 2322 value"],
            ),
            (
                "ngtsc module scopes > diagnostics > ngtsc host directives compilation > de-duplication > should combine output configuration if host directive is exposed multiple times with non-conflicting configurations",
                &["no 24:48-54 2345 $event", "no 24:85-91 2345 $event"],
            ),
            (
                "ngtsc module scopes > diagnostics > ngtsc host directives compilation > de-duplication > should combine outputs configuration if host directive is exposed multiple times with identical configurations",
                &["no 23:48-54 2345 $event"],
            ),
            (
                "ngtsc module scopes > diagnostics > ngtsc host directives compilation > validations > should produce a diagnostic if an input is exposed under multiple names in a chain of host directives",
                &["no 22:15-18 NG8024 div"],
            ),
            (
                "ngtsc module scopes > diagnostics > ngtsc host directives compilation > validations > should produce a diagnostic if an aliased input is exposed under multiple names in a chain of host directives",
                &["no 19:15-18 NG8024 div"],
            ),
            (
                "ngtsc module scopes > diagnostics > ngtsc host directives compilation > validations > should produce a diagnostic if an output is exposed under multiple names in a chain of host directives",
                &["no 19:15-18 NG8024 div"],
            ),
            (
                "ngtsc module scopes > diagnostics > ngtsc host directives compilation > validations > should produce a diagnostic if an aliased output is exposed under multiple names in a chain of host directives",
                &["no 19:15-18 NG8024 div"],
            ),
        ],
    ),
    (
        "A reference to an `exportAs` that nothing has is not reported",
        &[
            (
                "should report an error with an unknown local ref target",
                &["no 6:25-38 NG8003 unknownTarget"],
            ),
            (
                "should treat an unknown local ref target as type any",
                &["no 6:25-38 NG8003 unknownTarget"],
            ),
        ],
    ),
    (
        "Unknown properties of `<ng-template>` are not reported",
        &[
            (
                "legacy schema checking with the DOM schema > strictNgTemplateTypes > should check for unknown properties on an ng-template",
                &["no 5:27-36 NG8002 [foo]=\"1\""],
            ),
            (
                "legacy schema checking with the DOM schema > strictNgTemplateTypes > should report standard DOM properties on ng-template",
                &["no 5:27-43 NG8002 [id]=\"\\'my-id\\'\""],
            ),
            (
                "legacy schema checking with the DOM schema > strictNgTemplateTypes > should report unknown properties on ng-template even when CUSTOM_ELEMENTS_SCHEMA is present",
                &["no 6:27-36 NG8002 [foo]=\"1\""],
            ),
            (
                "legacy schema checking with the DOM schema > strictNgTemplateTypes > should check nested ng-template schema in template bodies with deep schema checks",
                &["no 5:40-49 NG8002 [foo]=\"1\""],
            ),
            (
                "legacy schema checking with the DOM schema > strictNgTemplateTypes > should check unclaimed inputs on nested ng-template matching a directive with deep schema checks",
                &["no 8:46-55 NG8002 [foo]=\"1\""],
            ),
            (
                "legacy schema checking with the DOM schema > strictNgTemplateTypes > should report unclaimed properties on an ng-template that matches a directive",
                &["no 10:37-46 NG8002 [bar]=\"2\""],
            ),
        ],
    ),
    (
        "An unknown element that a directive matches is not reported",
        &[(
            "legacy schema checking with the DOM schema > should report unknown element error when matched only by an attribute directive",
            &["no 14:14-48 NG8001 <tn-uploader [formControl]=\"ctrl\">"],
        )],
    ),
    (
        "Elements with a namespace are not looked up",
        &[(
            "legacy schema checking with the DOM schema > should check for unknown elements inside an SVG foreignObject",
            &["no 8:9-20 NG8001 <xhtml:foo>"],
        )],
    ),
    (
        "The rules of `@let` are those of `const`",
        &[
            (
                "@let declarations > should not allow multiple @let declarations with the same name within a scope",
                &["no 8:7-26 NG8017 @let value = 'one';", "7:12-17 2451", "8:12-17 2451"],
            ),
            (
                "@let declarations > should not allow @let declaration with the same name as a local reference defined before it",
                &["no 7:5-20 NG8017 @let value = 1;", "6:13-18 2451", "7:10-15 2451"],
            ),
            (
                "@let declarations > should not allow @let declaration with the same name as a local reference defined after it",
                &["no 6:5-20 NG8017 @let value = 1;", "7:13-18 2451", "6:10-15 2451"],
            ),
            (
                "@let declarations > should not allow @let declaration with the same name as a template variable",
                &["no 8:7-22 NG8017 @let value = 1;", "7:22-27 2451", "8:12-17 2451"],
            ),
            (
                "@let declarations > should not allow a let declaration to be referenced before it is defined",
                &["no 6:7-12 NG8016 value", "6:7-12 2448", "6:7-12 2454"],
            ),
            (
                "@let declarations > should not allow a let declaration to be referenced before it is defined inside a child view",
                &["no 7:9-14 NG8016 value", "7:9-14 2448", "7:9-14 2454"],
            ),
            (
                "@let declarations > should not allow a let declaration to refer to itself",
                &["no 6:18-23 NG8016 value", "6:10-15 7022", "6:18-23 2448"],
            ),
            (
                "@let declarations > should produce a single diagnostic if a @let declaration refers to properties on itself",
                &["no 6:18-23 NG8016 value", "6:10-15 7022", "6:18-23 2448"],
            ),
            (
                "@let declarations > should produce a single diagnostic if a @let declaration invokes itself",
                &["no 6:18-23 NG8016 value", "6:10-15 7022", "6:18-23 2448"],
            ),
            (
                "@let declarations > should allow child views to refer to a declaration before it has been defined",
                &["7:9-14 2448", "7:9-14 2454"],
            ),
            (
                "@let declarations > should not allow a let declaration value to be changed",
                &["no 7:22-27 NG8015 value", "7:22-27 2588"],
            ),
            (
                "@let declarations > should not allow a let declaration value to be changed through update operators",
                &[
                    "no 7:22-27 NG8015 value",
                    "no 8:24-29 NG8015 value",
                    "7:22-27 2588",
                    "8:24-29 2588",
                ],
            ),
            (
                "@let declarations > should report @let declaration used in the expression of a @if block before it is defined",
                &["no 6:10-15 NG8016 value", "6:10-15 2448", "6:10-15 2454"],
            ),
            (
                "@let declarations > should report @let declaration used in the expression of a @for block before it is defined",
                &["no 6:22-27 NG8016 value", "6:22-27 2448", "6:22-27 2454"],
            ),
            (
                "@let declarations > should report @let declaration used in the expression of a @switch block before it is defined",
                &["no 6:14-19 NG8016 value", "6:14-19 2448", "6:14-19 2454", "7:14-17 2678"],
            ),
        ],
    ),
    (
        "The type that the `transform` of an input takes is not known",
        &[
            (
                "input coercion > should type check using the first parameter type of a simple transform function",
                &["no 12:26-29 2322 val"],
            ),
            (
                "input coercion > should type check using the transform function specified in the `inputs` array",
                &["no 18:26-29 2322 val"],
            ),
            (
                "input coercion > should type check using the first parameter type of a built-in function",
                &["no 10:26-29 2322 val"],
            ),
            (
                "input coercion > should type check an imported transform function with a complex type",
                &["no 11:26-29 2322 val"],
            ),
            (
                "input coercion > should type check an imported transform function with a complex type from an external library",
                &["no 11:26-29 2322 val"],
            ),
            (
                "input coercion > should type check an input with a generic transform type",
                &["no 17:26-37 2322 importedVal", "no 17:54-62 2322 localVal"],
            ),
            (
                "input coercion > should type check an input with a generic transform union type",
                &["no 11:26-29 2322 val"],
            ),
            (
                "input coercion > should type check an input with a generic transform type from an external library",
                &["no 11:26-29 2322 val"],
            ),
            (
                "input coercion > should type check static inputs against the transform function type",
                &["no 12:25-28 2322 val"],
            ),
            (
                "input coercion > should type check inputs with a transform inherited from a parent class",
                &["no 9:26-29 2322 val"],
            ),
            (
                "input coercion > should type check inputs with transforms referring to an ambient type",
                &["no 20:24-36 2322 expectsInput"],
            ),
            (
                "input coercion > should type check a two-way binding to an input with a transform",
                &["no 13:27-30 2322 val"],
            ),
        ],
    ),
    (
        "The triggers of `@defer` are not checked, other than `when`",
        &[
            (
                "deferred blocks > should report if a deferred trigger reference does not exist",
                &["no 6:13-40 NG8010 on viewport(does_not_exist)"],
            ),
            (
                "deferred blocks > should report if a deferred trigger reference is in a different embedded view",
                &["no 6:13-33 NG8010 on viewport(trigger)"],
            ),
            (
                "deferred blocks > should check the options of the `viewport` trigger",
                &["no 6:85-97 2353 doesNotExist"],
            ),
            (
                "ngtsc @defer block > trigger validation > should report if reference-based trigger has no reference and there is no placeholder block but a hydrate trigger exists",
                &["no 4:32-43 NG8019 on viewport"],
            ),
            (
                "ngtsc @defer block > trigger validation > should report if reference-based trigger has no reference and there is no placeholder block but a hydrate trigger exists and it is also viewport",
                &["no 4:32-43 NG8019 on viewport"],
            ),
            (
                "ngtsc @defer block > trigger validation > should report if reference-based trigger has no reference and the placeholder is empty",
                &["no 4:32-43 NG8020 on viewport"],
            ),
            (
                "ngtsc @defer block > trigger validation > should report if reference-based trigger has no reference and the placeholder with text at the root",
                &["no 4:32-43 NG8020 on viewport"],
            ),
            (
                "ngtsc @defer block > trigger validation > should report if reference-based trigger has no reference and there is no placeholder block",
                &["no 4:32-43 NG8019 on viewport"],
            ),
            (
                "ngtsc @defer block > trigger validation > should report if reference-based trigger has no reference and the placeholder has multiple root elements",
                &["no 4:32-43 NG8020 on viewport"],
            ),
            (
                "ngtsc @defer block > trigger validation > should report if reference-based trigger has no reference and the placeholder has one root element and some text",
                &["no 4:32-43 NG8020 on viewport"],
            ),
            (
                "ngtsc @defer block > trigger validation > should count whitespace as a root node when preserveWhitespaces is enabled",
                &["no 6:22-33 NG8020 on viewport"],
            ),
        ],
    ),
    (
        "What `track` can use, and that `@for` has one, is not checked",
        &[
            (
                "for loop blocks > should not allow usages of loop context variables inside the tracking expression",
                &["no 6:50-56 NG8009 $count"],
            ),
            (
                "for loop blocks > should not allow usages of aliased loop context variables inside the tracking expression",
                &["no 6:66-67 NG8009 c", "6:66-67 2448", "6:66-67 2454"],
            ),
            (
                "for loop blocks > should not allow usages of local references within the same template inside the tracking expression",
                &["no 8:41-44 NG8009 ref"],
            ),
            (
                "for loop blocks > should not allow usages of local references outside of the template in the tracking expression",
                &["no 10:43-46 NG8009 ref"],
            ),
            (
                "for loop blocks > should not allow usages of parent template variables inside the tracking expression",
                &["no 8:43-46 NG8009 foo"],
            ),
            (
                "for loop blocks > should not allow usages of parent loop variables inside the tracking expression",
                &["no 8:41-47 NG8009 parent"],
            ),
            (
                "for loop blocks > should not allow usages of aliased `if` block variables inside the tracking expression",
                &["no 8:43-48 NG8009 alias"],
            ),
            (
                "for loop blocks > should not allow usages of pipes inside the tracking expression",
                &["no 14:35-40 NG5002 track", "14:48-52 2339"],
            ),
            (
                "for loop blocks > should type check a @for loop without a `track` expression",
                &["no 6:5-27 NG5002 @for (item of items) {"],
            ),
        ],
    ),
    (
        "What is in `deferredImports` can be used outside of `@defer`",
        &[
            (
                "ngtsc @defer block > @Component.deferredImports > error handling > should produce an error when components from `deferredImports` are used outside of defer blocks",
                &["no 9:5-23 NG8013 <deferred-cmp-a />"],
            ),
            (
                "ngtsc @defer block > @Component.deferredImports > error handling > should produce an error the same component is referenced in both `deferredImports` and `imports`",
                &["no 3:1-43 NG8014 import {DeferredCmpA} from './deferred-a';"],
            ),
            (
                "ngtsc @defer block > @Component.deferredImports > error handling > should produce an error when pipes from `deferredImports` are used outside of defer blocks",
                &["no 9:18-31 NG8012 deferredPipeA"],
            ),
            (
                "ngtsc @defer block > @Component.deferredImports > block-specific deferredImports mapping > should report exactly one error (no duplicates) when an import is used in deferredImports but also provides eager symbols",
                &["no 3:1-39 NG8014 import {MyCmp, MyDir} from './my-cmp';"],
            ),
            (
                "ngtsc @defer block > block-specific deferredImports type checking > should report an error when a deferred component is used in a defer block that does not include it",
                &["no 14:7-16 NG8013 <cmp-b />"],
            ),
            (
                "ngtsc @defer block > block-specific deferredImports type checking > should report an error in nested defer block when using a component from an unassociated block",
                &["no 16:9-22 NG8013 <other-cmp />"],
            ),
            (
                "ngtsc @defer block > block-specific deferredImports type checking > should report an error when a deferred pipe is used in a defer block that does not include it",
                &["no 16:20-25 NG8012 pipeb"],
            ),
            (
                "ngtsc @defer block > block-specific deferredImports type checking > should report an error when a structural directive from deferredImports is used in an unassociated defer block",
                &["no 14:7-18 NG8013 <div *dirB>"],
            ),
            (
                "ngtsc @defer block > block-specific deferredImports type checking > should report separate diagnostics for multiple deferred directives on the same element",
                &["no 15:7-22 NG8013 <div dirA dirB>", "no 15:7-22 NG8013 <div dirA dirB>"],
            ),
        ],
    ),
    (
        "Unknown events are not reported",
        &[
            (
                "strictUnclaimedEventNames > should report events matching neither an output nor a native DOM event",
                &["no 20:27-37 NG8030 someOutptu"],
            ),
            (
                "strictUnclaimedEventNames > should report unclaimed camelCase events on elements with matched directives",
                &["no 20:29-36 NG8030 myEvent"],
            ),
            (
                "strictUnclaimedEventNames > should report output typos on components even when using CUSTOM_ELEMENTS_SCHEMA",
                &["no 20:27-37 NG8030 someOutptu"],
            ),
            (
                "strictUnclaimedEventNames > should report the internal property name of an aliased output",
                &["no 20:27-39 NG8030 internalProp"],
            ),
            (
                "strictUnclaimedEventNames > should report camelCase bubbling custom events listened to via event delegation",
                &["no 20:29-38 NG8030 cardSwipe"],
            ),
        ],
    ),
    (
        "Inputs that are private, protected or `readonly` are not checked like Angular does",
        &[
            (
                "restricted inputs > with strictInputAccessModifiers > should report invalid type assignment when field name is not a valid JS identifier",
                &["no 6:24-40 2322 private-input.xs"],
            ),
            (
                "restricted inputs > with strict inputs > should produce diagnostics when assigning incorrect type to readonly, private, or protected fields",
                &["no 6:48-62 2322 protectedField", "no 6:73-85 2322 privateField"],
            ),
        ],
    ),
    (
        "Parameters without a type are an error in the arrow functions of templates",
        &[
            (
                "arrow functions > should not report implicit any errors on arrow functions defined in @let",
                &["6:20-21 7006"],
            ),
            (
                "arrow functions > should report arrow functions with more parameters than the callback receives",
                &["no 5:38-45 2345 attempt", "5:37-63 2345", "5:38-45 7006"],
            ),
            (
                "arrow functions > should map errors at an unparenthesized parameter in an interpolation",
                &["no 2:9-16 2345 attempt", "2:9-16 7006", "2:9-33 2345"],
            ),
            (
                "arrow functions > should not report implicit any errors on arrow functions without a contextual type",
                &["5:39-40 7006", "5:42-43 7006"],
            ),
        ],
    ),
    (
        "An attribute that HTML has, too, is not taken for that of a directive, which may not be in scope",
        &[
            ("should check regular attributes that are directive inputs", &["no 6:23-26 2322 foo"]),
            (
                "strictAttributeTypes > should produce an error for text attributes when enabled",
                &["no 6:28-36 2322 disabled", "no 6:37-41 2322 cols"],
            ),
            (
                "strictAttributeTypes > should produce an error for text attributes when overall strictness is enabled",
                &["no 6:28-36 2322 disabled", "no 6:37-41 2322 cols"],
            ),
        ],
    ),
    (
        "A two-way binding whose input and output are of different directives is not reported",
        &[
            ("should check split two way binding", &["no 6:27-32 NG8007 value"]),
            ("when input and output go to different directives", &["no 6:27-32 NG8007 value"]),
        ],
    ),
    (
        "The events of animations have no type",
        &[
            (
                "strictOutputEventTypes and animation event bindings > should check expressions and let $event be of type AnimationEvent when enabled",
                &["no 6:54-60 2345 $event"],
            ),
            (
                "strictOutputEventTypes and animation event bindings > should check expressions and let $event be of type AnimationEvent when overall strictness is enabled",
                &["no 6:54-60 2345 $event"],
            ),
        ],
    ),
    (
        "That a list of `@for` cannot be iterated is not reported",
        &[
            (
                "for loop blocks > should enforce that the loop expression is iterable",
                &["no 6:19-24 2488 items"],
            ),
            (
                "for loop blocks > should report diagnostics when iterating over an un-narrowed async pipe result with empty array fallback",
                &["no 17:16-33 2488 (x | async) || []"],
            ),
        ],
    ),
    (
        "Several components on one element are not reported",
        &[
            (
                "multiple matching components > should report an error when multiple components match the same element",
                &["no 20:15-22 NG8023 my-comp"],
            ),
            (
                "multiple matching components > should report an error when multiple components with attribute selectors match the same element",
                &["no 19:15-21 NG8023 button"],
            ),
        ],
    ),
    (
        "Mistakes in the syntax of a template are not all reported",
        &[
            (
                "ngtsc @defer block > @Component.deferredImports > block-specific deferredImports mapping > should disallow quoted block names in deferred blocks",
                &["no 5:13-26 NG5002 name 'blockA'", "no 8:13-26 NG5002 name \"blockB\""],
            ),
            (
                "initializer-based input() API > initializer-based model() API > should report if a signal getter is invoked in a two-way binding",
                &["no 12:23-42 NG5002 [(value)]=\"value()\""],
            ),
        ],
    ),
    (
        "A class that is not exported is not known to templates",
        &[(
            "should report binding errors on a non-exported dependency from the same file",
            &["no 13:24-33 2322 someInput"],
        )],
    ),
    (
        "Inputs whose names are not identifiers are not checked",
        &[(
            "should support inputs and outputs with names that are not JavaScript identifiers",
            &["no 6:24-37 2322 some-input.xs"],
        )],
    ),
    (
        "`trackBy` of `*ngFor` is not checked",
        &[(
            "should reject NgFor iteration when trackBy is incompatible with item type",
            &["no 15:54-61 2322 trackBy"],
        )],
    ),
    (
        "`@angular/common` has no pipe `index`, and only its own pipes are known",
        &[(
            "should report an error with pipe bindings",
            &[
                "no 9:7-11 2345 user",
                "no 12:26-40 2339 does_not_exist",
                "no 15:22-28 2345 'test'",
                "no 18:24-25 2554 2",
            ],
        )],
    ),
    (
        "A variable that is declared twice in an attribute is not reported",
        &[("should detect a duplicate variable declaration", &["no 8:34-47 NG8006 let i = index"])],
    ),
    (
        "An input that is `readonly` has the type of its first value, `false` and not `boolean`",
        &[(
            "restricted inputs > with strict inputs > should widen the inferred literal type of readonly fields",
            &["6:36-40 2345"],
        )],
    ),
    (
        "A template with escapes in its string is not checked",
        &[(
            "template literals > should check template literals with escaped characters",
            &["no 5:33-37 2345 k(na"],
        )],
    ),
    (
        "A template that is not written in the decorator is not checked",
        &[(
            "error locations [sync] > should be correct for indirect templates",
            &["no 5:10-24 2339 does_not_exist"],
        )],
    ),
    (
        "A class of a package that extends a variable does not have the inputs of its value",
        &[(
            "should report a diagnostic when binding an incompatible type to an input inherited through an intermediate variable declaration in .d.ts",
            &["no 13:28-35 2322 context"],
        )],
    ),
    (
        "A two-way binding of a signal that cannot be written is not reported",
        &[(
            "initializer-based input() API > initializer-based model() API > type checking > should not allow a non-writable signal to be assigned to a model",
            &["no 12:23-40 2322 [(value)]=\"value\""],
        )],
    ),
    (
        "More or less of an expression is marked than Angular marks",
        &[
            (
                "should error on invalid \"in\" binary expressions",
                &["no 5:17-34 2322 'foo' in 'foobar'", "5:26-34 2322"],
            ),
            (
                "should error on invalid instanceof binary expressions",
                &["no 4:17-40 2358 'foo' instanceof String", "4:17-22 2358"],
            ),
            (
                "template literals > should treat template literals as strings",
                &["no 5:24-39 2345 getValue(`foo`)", "5:33-38 2345"],
            ),
            (
                "tagged template literals > should treat tagged template literals as strings",
                &["no 5:34-37 2345 tag", "5:34-42 2345"],
            ),
            (
                "tagged template literals > should produce diagnostics for invalid tag function arguments",
                &["no 5:25-28 2554 tag", "5:25-41 2554"],
            ),
            (
                "conditional blocks > should narrow the switch type based on a field",
                &["no 22:32-35 2345 foo", "22:26-35 2345"],
            ),
            (
                "DOM event target type inference > should infer the type of the event target when bound on a void element",
                &["no 4:59-65 2345 target", "4:52-65 2345"],
            ),
            (
                "DOM event target type inference > should not infer the type of the event target when bound on a non-void element",
                &["no 4:57-63 2345 target", "4:50-63 2345"],
            ),
            (
                "regular expressions > should infer the type of a regular expression literal",
                &["no 5:16-36 2345 acceptsNumber(/123/)", "5:30-35 2345"],
            ),
            (
                "regular expressions > should infer the type of methods on a regular expression literal",
                &["no 5:36-40 2345 test", "5:30-49 2345"],
            ),
            (
                "arrow functions > should report errors that start at an arrow function parameter",
                &["no 5:35-40 2345 value", "5:34-52 2345"],
            ),
            (
                "initializer-based input() API > initializer-based model() API > type checking > should report unwrapped signals assigned to a model in a one-way binding",
                &["no 12:23-38 2322 [value]=\"value\"", "12:32-37 2345"],
            ),
        ],
    ),
];

const CASES: &[Case] = &[
    Case {
        name: "should check a simple component",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component, NgModule} from '@angular/core';

@Component({
  selector: 'test',
  template: 'I am a simple template with no type info',
  standalone: false,
})
export class TestCmp {}

@NgModule({
  declarations: [TestCmp],
})
export class Module {}
",
        )],
        errors: &[],
    },
    Case {
        name: "should have accurate diagnostics in a template using crlf line endings",
        options: STRICT,
        files: &[
            (
                "test.ts",
                r"
import {Component} from '@angular/core';

@Component({
  selector: 'test',
  templateUrl: './test.html',
  standalone: false,
})
export class TestCmp {}
",
            ),
            ("test.html", "<span>\r\n{{does_not_exist}}\r\n</span>"),
        ],
        errors: &[("test.html", (2, 3, 14), "2339 does_not_exist")],
    },
    Case {
        name: "should type check templates using a non-exported dependency from the same file",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, input} from '@angular/core';

@Component({
  selector: 'sub-cmp',
  template: '',
})
class Sub { // intentionally not exported
  someInput = input.required<string>();
}

@Component({
  template: `<sub-cmp [someInput]="''" />`,
  imports: [Sub],
})
export class MyComponent {}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "should report binding errors on a non-exported dependency from the same file",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, input} from '@angular/core';

@Component({
  selector: 'sub-cmp',
  template: '',
})
class Sub { // intentionally not exported
  someInput = input.required<string>();
}

@Component({
  template: `<sub-cmp [someInput]="1" />`,
  imports: [Sub],
})
export class MyComponent {}
"#,
        )],
        errors: &[("test.ts", (13, 24, 9), "2322 someInput")],
    },
    Case {
        name: "should check regular attributes that are directive inputs",
        options: r#"{"strictTemplates":true,"strictInputTypes":true,"strictAttributeTypes":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, NgModule, Input} from '@angular/core';

@Component({
  selector: 'test',
  template: '<div dir foo="2"></div>',
  standalone: false,
})
export class TestCmp {}

@Directive({
  selector: '[dir]',
  standalone: false,
})
export class TestDir {
  @Input() foo: number;
}

@NgModule({
  declarations: [TestCmp, TestDir],
})
export class Module {}
"#,
        )],
        errors: &[("test.ts", (6, 23, 3), "2322 foo")],
    },
    Case {
        name: "should support inputs and outputs with names that are not JavaScript identifiers",
        options: r#"{"strictTemplates":true,"strictInputTypes":true,"strictOutputEventTypes":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, NgModule, EventEmitter} from '@angular/core';

@Component({
  selector: 'test',
  template: '<div dir [some-input.xs]="2" (some-output)="handleEvent($event)"></div>',
  standalone: false,
})
export class TestCmp {
  handleEvent(event: number): void {}
}

@Directive({
  selector: '[dir]',
  inputs: ['some-input.xs'],
  outputs: ['some-output'],
  standalone: false,
})
export class TestDir {
  'some-input.xs': string;
  'some-output': EventEmitter<string>;
}

@NgModule({
  declarations: [TestCmp, TestDir],
})
export class Module {}
"#,
        )],
        errors: &[
            ("test.ts", (6, 24, 13), "2322 some-input.xs"),
            ("test.ts", (6, 70, 6), "2345 $event"),
        ],
    },
    Case {
        name: "should check event bindings",
        options: r#"{"strictTemplates":true,"strictOutputEventTypes":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, EventEmitter, NgModule, Output} from '@angular/core';

@Component({
  selector: 'test',
  template: '<div dir (update)="update($event); updated = true" (focus)="update($event); focused = true"></div>',
  standalone: false,
})
export class TestCmp {
  update(data: string) {}
}

@Directive({
  selector: '[dir]',
  standalone: false,
})
export class TestDir {
  @Output() update = new EventEmitter<number>();
}

@NgModule({
  declarations: [TestCmp, TestDir],
})
export class Module {}
"#,
        )],
        errors: &[
            ("test.ts", (6, 40, 6), "2345 $event"),
            ("test.ts", (6, 49, 7), "2551 updated"),
            ("test.ts", (6, 81, 6), "2345 $event"),
            ("test.ts", (6, 90, 7), "2339 focused"),
        ],
    },
    Case {
        name: "ngIf should narrow on output types",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {CommonModule} from '@angular/common';
import {Component, NgModule} from '@angular/core';

@Component({
  selector: 'test',
  template: '<div *ngIf="person" (click)="handleEvent(person.name)"></div>',
  standalone: false,
})
export class TestCmp {
  person?: { name: string; };
  handleEvent(name: string) {}
}

@NgModule({
  imports: [CommonModule],
  declarations: [TestCmp],
})
export class Module {}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "ngIf should narrow on output types across multiple guards",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {CommonModule} from '@angular/common';
import {Component, NgModule} from '@angular/core';

@Component({
  selector: 'test',
  template: '<div *ngIf="person"><div *ngIf="person.name" (click)="handleEvent(person.name)"></div></div>',
  standalone: false,
})
export class TestCmp {
  person?: { name?: string; };
  handleEvent(name: string) {}
}

@NgModule({
  imports: [CommonModule],
  declarations: [TestCmp],
})
export class Module {}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "should support a directive being used in its own input expression",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, NgModule, Input} from '@angular/core';

@Component({
  selector: 'test',
  template: '<target-cmp #ref [foo]="ref.bar"></target-cmp>',
  standalone: false,
})
export class TestCmp {}

@Component({
  template: '',
  selector: 'target-cmp',
  standalone: false,
})
export class TargetCmp {
  readonly bar = 'test';
  @Input() foo: string;
}

@NgModule({
  declarations: [TestCmp, TargetCmp],
})
export class Module {}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "should support separate write types on inputs",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component, NgModule, Input} from '@angular/core';

@Component({
  selector: 'test',
  template: '<target-cmp disabled></target-cmp>',
  standalone: false,
})
export class TestCmp {}

@Component({
  template: '',
  selector: 'target-cmp',
  standalone: false,
})
export class TargetCmp {
  @Input()
  get disabled(): boolean { return this._disabled; }
  set disabled(value: string|boolean) { this._disabled = value === '' || !!value; }
  private _disabled = false;
}

@NgModule({
  declarations: [TestCmp, TargetCmp],
})
export class Module {}
",
        )],
        errors: &[],
    },
    Case {
        name: "should check split two way binding",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, Input, NgModule} from '@angular/core';

@Component({
  selector: 'test',
  template: '<child-cmp [(value)]="counterValue"></child-cmp>',
  standalone: false,
})

export class TestCmp {
  counterValue = 0;
}

@Component({
  selector: 'child-cmp',
  template: '',
  standalone: false,
})

export class ChildCmp {
  @Input() value = 0;
}

@NgModule({
  declarations: [TestCmp, ChildCmp],
})
export class Module {}
"#,
        )],
        errors: &[("test.ts", (6, 27, 5), "NG8007 value")],
    },
    Case {
        name: "when input and output go to different directives",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, Input, NgModule, Output, Directive} from '@angular/core';

@Component({
  selector: 'test',
  template: '<child-cmp [(value)]="counterValue"></child-cmp>',
  standalone: false,
})
export class TestCmp {
  counterValue = 0;
}

@Directive({
  selector: 'child-cmp',
  standalone: false,
})
export class ChildCmpDir {
  @Output() valueChange: any;
}

@Component({
  selector: 'child-cmp',
  template: '',
  standalone: false,
})
export class ChildCmp {
  @Input() value = 0;
}

@NgModule({
  declarations: [TestCmp, ChildCmp, ChildCmpDir],
})
export class Module {}
"#,
        )],
        errors: &[("test.ts", (6, 27, 5), "NG8007 value")],
    },
    Case {
        name: "should type check a two-way binding to a generic property",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, Input, Output, EventEmitter} from '@angular/core';

@Directive({selector: '[dir]'})
export class Dir<T extends {id: string}> {
  @Input() val!: T;
  @Output() valChange = new EventEmitter<T>();
}

@Component({
  template: '<input dir [(val)]="invalidType">',
  imports: [Dir],
})
export class FooCmp {
  invalidType = {id: 1};
}
"#,
        )],
        errors: &[("test.ts", (11, 27, 3), "2322 val")],
    },
    Case {
        name: "should use the setter type when assigning using a two-way binding to an input with different getter and setter types",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, Input, Output, EventEmitter} from '@angular/core';

@Directive({selector: '[dir]'})
export class Dir {
  @Input()
  set val(value: string | null | undefined) {
    this._val = value as string;
  }
  get val(): string {
    return this._val;
  }
  private _val: string;

  @Output() valChange = new EventEmitter<string>();
}

@Component({
  template: '<input dir [(val)]="nullableType">',
  imports: [Dir],
})
export class FooCmp {
  nullableType: string | null = null;
}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "should type check a two-way binding to a function value",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, Input, Output, EventEmitter} from '@angular/core';

type TestFn = (val: number | null | undefined) => string;

@Directive({selector: '[dir]'})
export class Dir {
  @Input() val!: TestFn;
  @Output() valChange = new EventEmitter<TestFn>();
}

@Component({
  template: '<input dir [(val)]="invalidType">',
            imports: [Dir],
})
export class FooCmp {
  invalidType = (val: string) => 0;
}
"#,
        )],
        errors: &[("test.ts", (13, 27, 3), "2322 val")],
    },
    Case {
        name: "should be able to cast to any in a two-way binding",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, Input, Output, EventEmitter} from '@angular/core';

@Directive({selector: '[dir]'})
export class Dir {
  @Input() val!: number;
  @Output() valChange = new EventEmitter<number>();
}

@Component({
  template: '<input dir [(val)]="$any(invalidType)">',
  imports: [Dir],
})
export class FooCmp {
  invalidType = 'hello';
}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "should check the fallback content of ng-content",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';

@Component({
  template: `
    <ng-content>
      <button (click)="acceptsNumber('hello')"></button>
    </ng-content>
  `,
})
export class TestCmp {
  acceptsNumber(value: number) {}
}
"#,
        )],
        errors: &[("test.ts", (7, 38, 7), "2345 'hello'")],
    },
    Case {
        name: "should not allow references to the default content of ng-content",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    <ng-content>
      <input #input/>
    </ng-content>

    {{input.value}}
  `,
})
export class TestCmp {
}
",
        )],
        errors: &[("test.ts", (10, 7, 5), "2339 input")],
    },
    Case {
        name: "should error on non valid typeof expressions",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: ` {{typeof {} === 'foobar'}} `,
})
export class TestCmp {
}
",
        )],
        errors: &[("test.ts", (5, 17, 22), "2367 typeof {} === 'foobar'")],
    },
    Case {
        name: "should error on misused logical not in typeof expressions",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  // should be !(typeof {} === 'object')
  template: ` {{!typeof {} === 'object'}} `,
})
export class TestCmp {
}
",
        )],
        errors: &[("test.ts", (6, 17, 23), "2367 !typeof {} === 'object'")],
    },
    Case {
        name: r#"should error on invalid "in" binary expressions"#,
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: ` {{'foo' in 'foobar'}} `,
})
export class TestCmp {
}
",
        )],
        errors: &[("test.ts", (5, 17, 17), "2322 'foo' in 'foobar'")],
    },
    Case {
        name: "should error on invalid instanceof binary expressions",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';
@Component({
  template: ` {{'foo' instanceof String}} `,
})
export class TestCmp {
}
",
        )],
        errors: &[
            ("test.ts", (4, 17, 23), "2358 'foo' instanceof String"),
            ("test.ts", (4, 34, 6), "2339 String"),
        ],
    },
    Case {
        name: "strictInputTypes > should check expressions and their type when enabled",
        options: r#"{"strictTemplates":true,"strictInputTypes":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, NgModule, Input} from '@angular/core';

@Component({
  selector: 'test',
  template: '<div dir [foo]="!!invalid"></div>',
  standalone: false,
})
export class TestCmp {}

@Directive({
  selector: '[dir]',
  standalone: false,
})
export class TestDir {
  @Input() foo: string;
}

@NgModule({
  declarations: [TestCmp, TestDir],
})
export class Module {}
"#,
        )],
        errors: &[("test.ts", (6, 24, 3), "2322 foo"), ("test.ts", (6, 32, 7), "2339 invalid")],
    },
    Case {
        name: "strictInputTypes > should check expressions and their type when overall strictness is enabled",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, NgModule, Input} from '@angular/core';

@Component({
  selector: 'test',
  template: '<div dir [foo]="!!invalid"></div>',
  standalone: false,
})
export class TestCmp {}

@Directive({
  selector: '[dir]',
  standalone: false,
})
export class TestDir {
  @Input() foo: string;
}

@NgModule({
  declarations: [TestCmp, TestDir],
})
export class Module {}
"#,
        )],
        errors: &[("test.ts", (6, 24, 3), "2322 foo"), ("test.ts", (6, 32, 7), "2339 invalid")],
    },
    Case {
        name: "strictInputTypes > should check expressions but not their type when not enabled",
        options: r#"{"strictTemplates":true,"strictInputTypes":false}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, NgModule, Input} from '@angular/core';

@Component({
  selector: 'test',
  template: '<div dir [foo]="!!invalid"></div>',
  standalone: false,
})
export class TestCmp {}

@Directive({
  selector: '[dir]',
  standalone: false,
})
export class TestDir {
  @Input() foo: string;
}

@NgModule({
  declarations: [TestCmp, TestDir],
})
export class Module {}
"#,
        )],
        errors: &[("test.ts", (6, 32, 7), "2339 invalid")],
    },
    Case {
        name: "strictNullInputTypes > should check expressions and their nullability when enabled",
        options: r#"{"strictTemplates":true,"strictInputTypes":true,"strictNullInputTypes":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, NgModule, Input} from '@angular/core';

@Component({
  selector: 'test',
  template: '<div dir [foo]="!!invalid && nullable"></div>',
  standalone: false,
})
export class TestCmp {
  nullable: boolean | null | undefined;
}

@Directive({
  selector: '[dir]',
  standalone: false,
})
export class TestDir {
  @Input() foo: boolean;
}

@NgModule({
  declarations: [TestCmp, TestDir],
})
export class Module {}
"#,
        )],
        errors: &[("test.ts", (6, 24, 3), "2322 foo"), ("test.ts", (6, 32, 7), "2339 invalid")],
    },
    Case {
        name: "strictNullInputTypes > should check expressions and their nullability when overall strictness is enabled",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, NgModule, Input} from '@angular/core';

@Component({
  selector: 'test',
  template: '<div dir [foo]="!!invalid && nullable"></div>',
  standalone: false,
})
export class TestCmp {
  nullable: boolean | null | undefined;
}

@Directive({
  selector: '[dir]',
  standalone: false,
})
export class TestDir {
  @Input() foo: boolean;
}

@NgModule({
  declarations: [TestCmp, TestDir],
})
export class Module {}
"#,
        )],
        errors: &[("test.ts", (6, 24, 3), "2322 foo"), ("test.ts", (6, 32, 7), "2339 invalid")],
    },
    Case {
        name: "strictNullInputTypes > should check expressions but not their nullability when not enabled",
        options: r#"{"strictTemplates":true,"strictInputTypes":true,"strictNullInputTypes":false}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, NgModule, Input} from '@angular/core';

@Component({
  selector: 'test',
  template: '<div dir [foo]="!!invalid && nullable"></div>',
  standalone: false,
})
export class TestCmp {
  nullable: boolean | null | undefined;
}

@Directive({
  selector: '[dir]',
  standalone: false,
})
export class TestDir {
  @Input() foo: boolean;
}

@NgModule({
  declarations: [TestCmp, TestDir],
})
export class Module {}
"#,
        )],
        errors: &[("test.ts", (6, 32, 7), "2339 invalid")],
    },
    Case {
        name: "strictSafeNavigationTypes > should infer result type for safe navigation expressions when enabled",
        options: r#"{"strictTemplates":true,"strictInputTypes":true,"strictNullInputTypes":true,"strictSafeNavigationTypes":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, NgModule, Input} from '@angular/core';

@Component({
  selector: 'test',
  template: '<div dir [foo]="!!invalid && user?.isMember"></div>',
  standalone: false,
})
export class TestCmp {
  user?: {isMember: boolean};
}

@Directive({
  selector: '[dir]',
  standalone: false,
})
export class TestDir {
  @Input() foo: boolean;
}

@NgModule({
  declarations: [TestCmp, TestDir],
})
export class Module {}
"#,
        )],
        errors: &[("test.ts", (6, 24, 3), "2322 foo"), ("test.ts", (6, 32, 7), "2339 invalid")],
    },
    Case {
        name: "strictSafeNavigationTypes > should infer result type for safe navigation expressions when overall strictness is enabled",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, NgModule, Input} from '@angular/core';

@Component({
  selector: 'test',
  template: '<div dir [foo]="!!invalid && user?.isMember"></div>',
  standalone: false,
})
export class TestCmp {
  user?: {isMember: boolean};
}

@Directive({
  selector: '[dir]',
  standalone: false,
})
export class TestDir {
  @Input() foo: boolean;
}

@NgModule({
  declarations: [TestCmp, TestDir],
})
export class Module {}
"#,
        )],
        errors: &[("test.ts", (6, 24, 3), "2322 foo"), ("test.ts", (6, 32, 7), "2339 invalid")],
    },
    Case {
        name: "strictSafeNavigationTypes > should not infer result type for safe navigation expressions when not enabled",
        options: r#"{"strictTemplates":true,"strictSafeNavigationTypes":false,"strictInputTypes":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, NgModule, Input} from '@angular/core';

@Component({
  selector: 'test',
  template: '<div dir [foo]="!!invalid && user?.isMember"></div>',
  standalone: false,
})
export class TestCmp {
  user?: {isMember: boolean};
}

@Directive({
  selector: '[dir]',
  standalone: false,
})
export class TestDir {
  @Input() foo: boolean;
}

@NgModule({
  declarations: [TestCmp, TestDir],
})
export class Module {}
"#,
        )],
        errors: &[("test.ts", (6, 32, 7), "2339 invalid")],
    },
    Case {
        name: "strictSafeNavigationTypes > should narrow the type of safe navigation expressions in an if guard when enabled",
        options: r#"{"fullTemplateTypeCheck":true,"strictInputTypes":true,"strictNullInputTypes":true,"strictSafeNavigationTypes":true}"#,
        files: &[(
            "test.ts",
            r"
import {Component, NgModule} from '@angular/core';

@Component({
  selector: 'test',
  template: '@if (user?.isMember) { {{user.isMember}} }',
  standalone: false,
})
export class TestCmp {
  user?: {isMember: boolean};
}

@NgModule({
  declarations: [TestCmp],
})
export class Module {}
",
        )],
        errors: &[],
    },
    Case {
        name: "strictSafeNavigationTypes > should properly short-circuit safe navigation chains",
        options: r#"{"fullTemplateTypeCheck":true,"strictTemplates":true,"strictSafeNavigationTypes":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, NgModule} from '@angular/core';

type MyType = {
  data: {
    foo: {
      bar: () => boolean;
    };
    0: {
      bar: boolean;
    };
  };
};

@Component({
  selector: 'test',
  template: '{{ value?.data.foo.bar() }} {{ value?.data["foo"] }} {{ value?.data[0].bar }}',
  standalone: false,
})
export class TestCmp {
  value: MyType | null = null;
}

@NgModule({
  declarations: [TestCmp],
})
export class Module {}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "strictOutputEventTypes > should expressions and infer type of $event when enabled",
        options: r#"{"strictTemplates":true,"strictOutputEventTypes":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, EventEmitter, NgModule, Output} from '@angular/core';

@Component({
  selector: 'test',
  template: '<div dir (update)="invalid && update($event);"></div>',
  standalone: false,
})
export class TestCmp {
  update(data: string) {}
}

@Directive({
  selector: '[dir]',
  standalone: false,
})
export class TestDir {
  @Output() update = new EventEmitter<number>();
}

@NgModule({
  declarations: [TestCmp, TestDir],
})
export class Module {}
"#,
        )],
        errors: &[("test.ts", (6, 33, 7), "2339 invalid"), ("test.ts", (6, 51, 6), "2345 $event")],
    },
    Case {
        name: "strictOutputEventTypes > should expressions and infer type of $event when overall strictness is enabled",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, EventEmitter, NgModule, Output} from '@angular/core';

@Component({
  selector: 'test',
  template: '<div dir (update)="invalid && update($event);"></div>',
  standalone: false,
})
export class TestCmp {
  update(data: string) {}
}

@Directive({
  selector: '[dir]',
  standalone: false,
})
export class TestDir {
  @Output() update = new EventEmitter<number>();
}

@NgModule({
  declarations: [TestCmp, TestDir],
})
export class Module {}
"#,
        )],
        errors: &[("test.ts", (6, 33, 7), "2339 invalid"), ("test.ts", (6, 51, 6), "2345 $event")],
    },
    Case {
        name: "strictOutputEventTypes > should check expressions but not infer type of $event when not enabled",
        options: r#"{"strictTemplates":true,"strictOutputEventTypes":false}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, EventEmitter, NgModule, Output} from '@angular/core';

@Component({
  selector: 'test',
  template: '<div dir (update)="invalid && update($event);"></div>',
  standalone: false,
})
export class TestCmp {
  update(data: string) {}
}

@Directive({
  selector: '[dir]',
  standalone: false,
})
export class TestDir {
  @Output() update = new EventEmitter<number>();
}

@NgModule({
  declarations: [TestCmp, TestDir],
})
export class Module {}
"#,
        )],
        errors: &[("test.ts", (6, 33, 7), "2339 invalid")],
    },
    Case {
        name: "strictOutputEventTypes and animation event bindings > should check expressions and let $event be of type AnimationEvent when enabled",
        options: r#"{"strictTemplates":true,"strictOutputEventTypes":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, NgModule} from '@angular/core';

@Component({
  selector: 'test',
  template: '<div (@animation.done)="invalid; update($event);"></div>',
  standalone: false,
})
export class TestCmp {
  update(data: string) {}
}

@NgModule({
  declarations: [TestCmp],
})
export class Module {}
"#,
        )],
        errors: &[("test.ts", (6, 38, 7), "2339 invalid"), ("test.ts", (6, 54, 6), "2345 $event")],
    },
    Case {
        name: "strictOutputEventTypes and animation event bindings > should check expressions and let $event be of type AnimationEvent when overall strictness is enabled",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, NgModule} from '@angular/core';

@Component({
  selector: 'test',
  template: '<div (@animation.done)="invalid; update($event);"></div>',
  standalone: false,
})
export class TestCmp {
  update(data: string) {}
}

@NgModule({
  declarations: [TestCmp],
})
export class Module {}
"#,
        )],
        errors: &[("test.ts", (6, 38, 7), "2339 invalid"), ("test.ts", (6, 54, 6), "2345 $event")],
    },
    Case {
        name: "strictOutputEventTypes and animation event bindings > should check expressions and let $event be of type any when not enabled",
        options: r#"{"strictTemplates":true,"strictOutputEventTypes":false}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, NgModule} from '@angular/core';

@Component({
  selector: 'test',
  template: '<div (@animation.done)="invalid; update($event);"></div>',
  standalone: false,
})
export class TestCmp {
  update(data: string) {}
}

@NgModule({
  declarations: [TestCmp],
})
export class Module {}
"#,
        )],
        errors: &[("test.ts", (6, 38, 7), "2339 invalid")],
    },
    Case {
        name: "strictDomLocalRefTypes > should infer the type of DOM references when enabled",
        options: r#"{"strictTemplates":true,"strictDomLocalRefTypes":true}"#,
        files: &[(
            "test.ts",
            r"
import {Component, NgModule} from '@angular/core';

@Component({
  selector: 'test',
  template: '<input #ref>{{ref.does_not_exist}}',
  standalone: false,
})
export class TestCmp {}

@NgModule({
  declarations: [TestCmp],
})
export class Module {}
",
        )],
        errors: &[("test.ts", (6, 32, 14), "2339 does_not_exist")],
    },
    Case {
        name: "strictDomLocalRefTypes > should infer the type of DOM references when overall strictness is enabled",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component, NgModule} from '@angular/core';

@Component({
  selector: 'test',
  template: '<input #ref>{{ref.does_not_exist}}',
  standalone: false,
})
export class TestCmp {}

@NgModule({
  declarations: [TestCmp],
})
export class Module {}
",
        )],
        errors: &[("test.ts", (6, 32, 14), "2339 does_not_exist")],
    },
    Case {
        name: "strictDomLocalRefTypes > should let the type of DOM references be any when not enabled",
        options: r#"{"strictTemplates":true,"strictDomLocalRefTypes":false}"#,
        files: &[(
            "test.ts",
            r"
import {Component, NgModule} from '@angular/core';

@Component({
  selector: 'test',
  template: '<input #ref>{{ref.does_not_exist}}',
  standalone: false,
})
export class TestCmp {}

@NgModule({
  declarations: [TestCmp],
})
export class Module {}
",
        )],
        errors: &[],
    },
    Case {
        name: "strictAttributeTypes > should produce an error for text attributes when enabled",
        options: r#"{"strictTemplates":true,"strictInputTypes":true,"strictAttributeTypes":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, NgModule, Input} from '@angular/core';

@Component({
  selector: 'test',
  template: '<textarea dir disabled cols="3"></textarea>',
  standalone: false,
})
export class TestCmp {}

@Directive({
  selector: '[dir]',
  standalone: false,
})
export class TestDir {
  @Input() disabled: boolean;
  @Input() cols: number;
}

@NgModule({
  declarations: [TestCmp, TestDir],
})
export class Module {}
"#,
        )],
        errors: &[("test.ts", (6, 28, 8), "2322 disabled"), ("test.ts", (6, 37, 4), "2322 cols")],
    },
    Case {
        name: "strictAttributeTypes > should produce an error for text attributes when overall strictness is enabled",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, NgModule, Input} from '@angular/core';

@Component({
  selector: 'test',
  template: '<textarea dir disabled cols="3"></textarea>',
  standalone: false,
})
export class TestCmp {}

@Directive({
  selector: '[dir]',
  standalone: false,
})
export class TestDir {
  @Input() disabled: boolean;
  @Input() cols: number;
}

@NgModule({
  declarations: [TestCmp, TestDir],
})
export class Module {}
"#,
        )],
        errors: &[("test.ts", (6, 28, 8), "2322 disabled"), ("test.ts", (6, 37, 4), "2322 cols")],
    },
    Case {
        name: "strictAttributeTypes > should not produce an error for text attributes when not enabled",
        options: r#"{"strictTemplates":true,"strictAttributeTypes":false,"strictInputTypes":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, NgModule, Input} from '@angular/core';

@Component({
  selector: 'test',
  template: '<textarea dir disabled cols="3"></textarea>',
  standalone: false,
})
export class TestCmp {}

@Directive({
  selector: '[dir]',
  standalone: false,
})
export class TestDir {
  @Input() disabled: boolean;
  @Input() cols: number;
}

@NgModule({
  declarations: [TestCmp, TestDir],
})
export class Module {}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "strictDomEventTypes > should check expressions and infer type of $event when enabled",
        options: r#"{"strictTemplates":true,"strictDomEventTypes":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, NgModule} from '@angular/core';

@Component({
  selector: 'test',
  template: '<div (focus)="invalid; update($event)"></div>',
  standalone: false,
})
export class TestCmp {
  update(data: string) {}
}

@NgModule({
  declarations: [TestCmp],
})
export class Module {}
"#,
        )],
        errors: &[("test.ts", (6, 28, 7), "2339 invalid"), ("test.ts", (6, 44, 6), "2345 $event")],
    },
    Case {
        name: "strictDomEventTypes > should check expressions and infer type of $event when overall strictness is enabled",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, NgModule} from '@angular/core';

@Component({
  selector: 'test',
  template: '<div (focus)="invalid; update($event)"></div>',
  standalone: false,
})
export class TestCmp {
  update(data: string) {}
}

@NgModule({
  declarations: [TestCmp],
})
export class Module {}
"#,
        )],
        errors: &[("test.ts", (6, 28, 7), "2339 invalid"), ("test.ts", (6, 44, 6), "2345 $event")],
    },
    Case {
        name: "strictDomEventTypes > should check expressions but not infer type of $event when not enabled",
        options: r#"{"strictTemplates":true,"strictDomEventTypes":false}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, NgModule} from '@angular/core';

@Component({
  selector: 'test',
  template: '<div (focus)="invalid; update($event)"></div>',
  standalone: false,
})
export class TestCmp {
  update(data: string) {}
}

@NgModule({
  declarations: [TestCmp],
})
export class Module {}
"#,
        )],
        errors: &[("test.ts", (6, 28, 7), "2339 invalid")],
    },
    Case {
        name: "strictUnclaimedEventNames > should report events matching neither an output nor a native DOM event",
        options: r#"{"strictTemplates":true,"strictUnclaimedEventNames":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, CUSTOM_ELEMENTS_SCHEMA, Directive, EventEmitter, NO_ERRORS_SCHEMA, Output} from '@angular/core';

@Component({
  selector: 'target-cmp',
  template: '',
})
export class TargetCmp {
  @Output() someOutput = new EventEmitter<string>();
  @Output('publicName') internalProp = new EventEmitter<string>();
}

@Directive({
  selector: '[some-dir]',
})
export class SomeDir {}

@Component({
  selector: 'test',
  template: '<target-cmp (someOutptu)="handle($event)"></target-cmp>',
  imports: [TargetCmp],

})
export class TestCmp {
  handle(value: unknown) {}
}
"#,
        )],
        errors: &[("test.ts", (20, 27, 10), "NG8030 someOutptu")],
    },
    Case {
        name: "strictUnclaimedEventNames > should report unclaimed camelCase events on elements with matched directives",
        options: r#"{"strictTemplates":true,"strictUnclaimedEventNames":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, CUSTOM_ELEMENTS_SCHEMA, Directive, EventEmitter, NO_ERRORS_SCHEMA, Output} from '@angular/core';

@Component({
  selector: 'target-cmp',
  template: '',
})
export class TargetCmp {
  @Output() someOutput = new EventEmitter<string>();
  @Output('publicName') internalProp = new EventEmitter<string>();
}

@Directive({
  selector: '[some-dir]',
})
export class SomeDir {}

@Component({
  selector: 'test',
  template: '<div some-dir (myEvent)="handle($event)"></div>',
  imports: [SomeDir],

})
export class TestCmp {
  handle(value: unknown) {}
}
"#,
        )],
        errors: &[("test.ts", (20, 29, 7), "NG8030 myEvent")],
    },
    Case {
        name: "strictUnclaimedEventNames > should not report outputs of matched directives",
        options: r#"{"strictTemplates":true,"strictUnclaimedEventNames":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, CUSTOM_ELEMENTS_SCHEMA, Directive, EventEmitter, NO_ERRORS_SCHEMA, Output} from '@angular/core';

@Component({
  selector: 'target-cmp',
  template: '',
})
export class TargetCmp {
  @Output() someOutput = new EventEmitter<string>();
  @Output('publicName') internalProp = new EventEmitter<string>();
}

@Directive({
  selector: '[some-dir]',
})
export class SomeDir {}

@Component({
  selector: 'test',
  template: '<target-cmp (someOutput)="handle($event)"></target-cmp>',
  imports: [TargetCmp],

})
export class TestCmp {
  handle(value: unknown) {}
}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "strictUnclaimedEventNames > should not report native DOM events",
        options: r#"{"strictTemplates":true,"strictUnclaimedEventNames":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, CUSTOM_ELEMENTS_SCHEMA, Directive, EventEmitter, NO_ERRORS_SCHEMA, Output} from '@angular/core';

@Component({
  selector: 'target-cmp',
  template: '',
})
export class TargetCmp {
  @Output() someOutput = new EventEmitter<string>();
  @Output('publicName') internalProp = new EventEmitter<string>();
}

@Directive({
  selector: '[some-dir]',
})
export class SomeDir {}

@Component({
  selector: 'test',
  template: '<target-cmp (click)="handle($event)"></target-cmp>',
  imports: [TargetCmp],

})
export class TestCmp {
  handle(value: unknown) {}
}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "strictUnclaimedEventNames > should not report dash-separated custom events",
        options: r#"{"strictTemplates":true,"strictUnclaimedEventNames":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, CUSTOM_ELEMENTS_SCHEMA, Directive, EventEmitter, NO_ERRORS_SCHEMA, Output} from '@angular/core';

@Component({
  selector: 'target-cmp',
  template: '',
})
export class TargetCmp {
  @Output() someOutput = new EventEmitter<string>();
  @Output('publicName') internalProp = new EventEmitter<string>();
}

@Directive({
  selector: '[some-dir]',
})
export class SomeDir {}

@Component({
  selector: 'test',
  template: '<target-cmp (my-custom-event)="handle($any($event))"></target-cmp>',
  imports: [TargetCmp],

})
export class TestCmp {
  handle(value: unknown) {}
}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "strictUnclaimedEventNames > should not report key pseudo-events",
        options: r#"{"strictTemplates":true,"strictUnclaimedEventNames":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, CUSTOM_ELEMENTS_SCHEMA, Directive, EventEmitter, NO_ERRORS_SCHEMA, Output} from '@angular/core';

@Component({
  selector: 'target-cmp',
  template: '',
})
export class TargetCmp {
  @Output() someOutput = new EventEmitter<string>();
  @Output('publicName') internalProp = new EventEmitter<string>();
}

@Directive({
  selector: '[some-dir]',
})
export class SomeDir {}

@Component({
  selector: 'test',
  template: '<target-cmp (keyup.ArrowDown)="handle($event)"></target-cmp>',
  imports: [TargetCmp],

})
export class TestCmp {
  handle(value: unknown) {}
}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "strictUnclaimedEventNames > should not report events with a target prefix",
        options: r#"{"strictTemplates":true,"strictUnclaimedEventNames":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, CUSTOM_ELEMENTS_SCHEMA, Directive, EventEmitter, NO_ERRORS_SCHEMA, Output} from '@angular/core';

@Component({
  selector: 'target-cmp',
  template: '',
})
export class TargetCmp {
  @Output() someOutput = new EventEmitter<string>();
  @Output('publicName') internalProp = new EventEmitter<string>();
}

@Directive({
  selector: '[some-dir]',
})
export class SomeDir {}

@Component({
  selector: 'test',
  template: '<target-cmp (window:resize)="handle($event)"></target-cmp>',
  imports: [TargetCmp],

})
export class TestCmp {
  handle(value: unknown) {}
}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "strictUnclaimedEventNames > should not report events on elements without matched directives",
        options: r#"{"strictTemplates":true,"strictUnclaimedEventNames":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, CUSTOM_ELEMENTS_SCHEMA, Directive, EventEmitter, NO_ERRORS_SCHEMA, Output} from '@angular/core';

@Component({
  selector: 'target-cmp',
  template: '',
})
export class TargetCmp {
  @Output() someOutput = new EventEmitter<string>();
  @Output('publicName') internalProp = new EventEmitter<string>();
}

@Directive({
  selector: '[some-dir]',
})
export class SomeDir {}

@Component({
  selector: 'test',
  template: '<div (myEvent)="handle($any($event))"></div>',
  imports: [],

})
export class TestCmp {
  handle(value: unknown) {}
}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "strictUnclaimedEventNames > should report output typos on components even when using CUSTOM_ELEMENTS_SCHEMA",
        options: r#"{"strictTemplates":true,"strictUnclaimedEventNames":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, CUSTOM_ELEMENTS_SCHEMA, Directive, EventEmitter, NO_ERRORS_SCHEMA, Output} from '@angular/core';

@Component({
  selector: 'target-cmp',
  template: '',
})
export class TargetCmp {
  @Output() someOutput = new EventEmitter<string>();
  @Output('publicName') internalProp = new EventEmitter<string>();
}

@Directive({
  selector: '[some-dir]',
})
export class SomeDir {}

@Component({
  selector: 'test',
  template: '<target-cmp (someOutptu)="handle($any($event))"></target-cmp>',
  imports: [TargetCmp],
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
})
export class TestCmp {
  handle(value: unknown) {}
}
"#,
        )],
        errors: &[("test.ts", (20, 27, 10), "NG8030 someOutptu")],
    },
    Case {
        name: "strictUnclaimedEventNames > should not report events on elements without a matched component when using CUSTOM_ELEMENTS_SCHEMA",
        options: r#"{"strictTemplates":true,"strictUnclaimedEventNames":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, CUSTOM_ELEMENTS_SCHEMA, Directive, EventEmitter, NO_ERRORS_SCHEMA, Output} from '@angular/core';

@Component({
  selector: 'target-cmp',
  template: '',
})
export class TargetCmp {
  @Output() someOutput = new EventEmitter<string>();
  @Output('publicName') internalProp = new EventEmitter<string>();
}

@Directive({
  selector: '[some-dir]',
})
export class SomeDir {}

@Component({
  selector: 'test',
  template: '<div some-dir (itemSelected)="handle($any($event))"><my-web-component></my-web-component></div>',
  imports: [SomeDir],
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
})
export class TestCmp {
  handle(value: unknown) {}
}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "strictUnclaimedEventNames > should not report events on customized built-in elements when using CUSTOM_ELEMENTS_SCHEMA",
        options: r#"{"strictTemplates":true,"strictUnclaimedEventNames":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, CUSTOM_ELEMENTS_SCHEMA, Directive, EventEmitter, NO_ERRORS_SCHEMA, Output} from '@angular/core';

@Component({
  selector: 'target-cmp',
  template: '',
})
export class TargetCmp {
  @Output() someOutput = new EventEmitter<string>();
  @Output('publicName') internalProp = new EventEmitter<string>();
}

@Directive({
  selector: '[some-dir]',
})
export class SomeDir {}

@Component({
  selector: 'test',
  template: '<button is="fancy-button" some-dir (buttonCustomEvent)="handle($any($event))"></button>',
  imports: [SomeDir],
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
})
export class TestCmp {
  handle(value: unknown) {}
}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "strictUnclaimedEventNames > should not report vendor-prefixed native events with camelCase names",
        options: r#"{"strictTemplates":true,"strictUnclaimedEventNames":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, CUSTOM_ELEMENTS_SCHEMA, Directive, EventEmitter, NO_ERRORS_SCHEMA, Output} from '@angular/core';

@Component({
  selector: 'target-cmp',
  template: '',
})
export class TargetCmp {
  @Output() someOutput = new EventEmitter<string>();
  @Output('publicName') internalProp = new EventEmitter<string>();
}

@Directive({
  selector: '[some-dir]',
})
export class SomeDir {}

@Component({
  selector: 'test',
  template: '<div some-dir (webkitAnimationEnd)="handle($event)"></div>',
  imports: [SomeDir],

})
export class TestCmp {
  handle(value: unknown) {}
}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "strictUnclaimedEventNames > should not report any events when using NO_ERRORS_SCHEMA",
        options: r#"{"strictTemplates":true,"strictUnclaimedEventNames":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, CUSTOM_ELEMENTS_SCHEMA, Directive, EventEmitter, NO_ERRORS_SCHEMA, Output} from '@angular/core';

@Component({
  selector: 'target-cmp',
  template: '',
})
export class TargetCmp {
  @Output() someOutput = new EventEmitter<string>();
  @Output('publicName') internalProp = new EventEmitter<string>();
}

@Directive({
  selector: '[some-dir]',
})
export class SomeDir {}

@Component({
  selector: 'test',
  template: '<target-cmp (someOutptu)="handle($any($event))"></target-cmp>',
  imports: [TargetCmp],
  schemas: [NO_ERRORS_SCHEMA],
})
export class TestCmp {
  handle(value: unknown) {}
}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "strictUnclaimedEventNames > should not report unclaimed events when explicitly disabled",
        options: r#"{"strictTemplates":true,"strictUnclaimedEventNames":false}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, CUSTOM_ELEMENTS_SCHEMA, Directive, EventEmitter, NO_ERRORS_SCHEMA, Output} from '@angular/core';

@Component({
  selector: 'target-cmp',
  template: '',
})
export class TargetCmp {
  @Output() someOutput = new EventEmitter<string>();
  @Output('publicName') internalProp = new EventEmitter<string>();
}

@Directive({
  selector: '[some-dir]',
})
export class SomeDir {}

@Component({
  selector: 'test',
  template: '<target-cmp (someOutptu)="handle($any($event))"></target-cmp>',
  imports: [TargetCmp],

})
export class TestCmp {
  handle(value: unknown) {}
}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "strictUnclaimedEventNames > should not report unclaimed events when not enabled",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, CUSTOM_ELEMENTS_SCHEMA, Directive, EventEmitter, NO_ERRORS_SCHEMA, Output} from '@angular/core';

@Component({
  selector: 'target-cmp',
  template: '',
})
export class TargetCmp {
  @Output() someOutput = new EventEmitter<string>();
  @Output('publicName') internalProp = new EventEmitter<string>();
}

@Directive({
  selector: '[some-dir]',
})
export class SomeDir {}

@Component({
  selector: 'test',
  template: '<target-cmp (someOutptu)="handle($any($event))"></target-cmp>',
  imports: [TargetCmp],

})
export class TestCmp {
  handle(value: unknown) {}
}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "strictUnclaimedEventNames > should not report the public name of an aliased output",
        options: r#"{"strictTemplates":true,"strictUnclaimedEventNames":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, CUSTOM_ELEMENTS_SCHEMA, Directive, EventEmitter, NO_ERRORS_SCHEMA, Output} from '@angular/core';

@Component({
  selector: 'target-cmp',
  template: '',
})
export class TargetCmp {
  @Output() someOutput = new EventEmitter<string>();
  @Output('publicName') internalProp = new EventEmitter<string>();
}

@Directive({
  selector: '[some-dir]',
})
export class SomeDir {}

@Component({
  selector: 'test',
  template: '<target-cmp (publicName)="handle($event)"></target-cmp>',
  imports: [TargetCmp],

})
export class TestCmp {
  handle(value: unknown) {}
}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "strictUnclaimedEventNames > should report the internal property name of an aliased output",
        options: r#"{"strictTemplates":true,"strictUnclaimedEventNames":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, CUSTOM_ELEMENTS_SCHEMA, Directive, EventEmitter, NO_ERRORS_SCHEMA, Output} from '@angular/core';

@Component({
  selector: 'target-cmp',
  template: '',
})
export class TargetCmp {
  @Output() someOutput = new EventEmitter<string>();
  @Output('publicName') internalProp = new EventEmitter<string>();
}

@Directive({
  selector: '[some-dir]',
})
export class SomeDir {}

@Component({
  selector: 'test',
  template: '<target-cmp (internalProp)="handle($event)"></target-cmp>',
  imports: [TargetCmp],

})
export class TestCmp {
  handle(value: unknown) {}
}
"#,
        )],
        errors: &[("test.ts", (20, 27, 12), "NG8030 internalProp")],
    },
    Case {
        name: "strictUnclaimedEventNames > should report camelCase bubbling custom events listened to via event delegation",
        options: r#"{"strictTemplates":true,"strictUnclaimedEventNames":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, CUSTOM_ELEMENTS_SCHEMA, Directive, EventEmitter, NO_ERRORS_SCHEMA, Output} from '@angular/core';

@Component({
  selector: 'target-cmp',
  template: '',
})
export class TargetCmp {
  @Output() someOutput = new EventEmitter<string>();
  @Output('publicName') internalProp = new EventEmitter<string>();
}

@Directive({
  selector: '[some-dir]',
})
export class SomeDir {}

@Component({
  selector: 'test',
  template: '<div some-dir (cardSwipe)="handle($event)"><button>Action</button></div>',
  imports: [SomeDir],

})
export class TestCmp {
  handle(value: unknown) {}
}
"#,
        )],
        errors: &[("test.ts", (20, 29, 9), "NG8030 cardSwipe")],
    },
    Case {
        name: "strictUnclaimedEventNames > should not report all-lowercase unclaimed events",
        options: r#"{"strictTemplates":true,"strictUnclaimedEventNames":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, CUSTOM_ELEMENTS_SCHEMA, Directive, EventEmitter, NO_ERRORS_SCHEMA, Output} from '@angular/core';

@Component({
  selector: 'target-cmp',
  template: '',
})
export class TargetCmp {
  @Output() someOutput = new EventEmitter<string>();
  @Output('publicName') internalProp = new EventEmitter<string>();
}

@Directive({
  selector: '[some-dir]',
})
export class SomeDir {}

@Component({
  selector: 'test',
  template: '<target-cmp (someoutput)="handle($any($event))"></target-cmp>',
  imports: [TargetCmp],

})
export class TestCmp {
  handle(value: unknown) {}
}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "should check basic usage of NgIf",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {CommonModule} from '@angular/common';
import {Component, NgModule} from '@angular/core';

@Component({
  selector: 'test',
  template: '<div *ngIf="user">{{user.name}}</div>',
  standalone: false,
})
export class TestCmp {
  user: {name: string}|null;
}

@NgModule({
  declarations: [TestCmp],
  imports: [CommonModule],
})
export class Module {}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "should check usage of NgIf with explicit non-null guard",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {CommonModule} from '@angular/common';
import {Component, NgModule} from '@angular/core';

@Component({
  selector: 'test',
  template: '<div *ngIf="user !== null">{{user.name}}</div>',
  standalone: false,
})
export class TestCmp {
  user: {name: string}|null;
}

@NgModule({
  declarations: [TestCmp],
  imports: [CommonModule],
})
export class Module {}
"#,
        )],
        errors: &[],
    },
    Case {
        name: r#"should check usage of NgIf when using "let" to capture $implicit context variable"#,
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {CommonModule} from '@angular/common';
import {Component, NgModule} from '@angular/core';

@Component({
  selector: 'test',
  template: '<div *ngIf="user; let u">{{u.name}}</div>',
  standalone: false,
})
export class TestCmp {
  user: {name: string}|null|false;
}

@NgModule({
  declarations: [TestCmp],
  imports: [CommonModule],
})
export class Module {}
"#,
        )],
        errors: &[],
    },
    Case {
        name: r#"should check usage of NgIf when using "as" to capture `ngIf` context variable"#,
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {CommonModule} from '@angular/common';
import {Component, NgModule} from '@angular/core';

@Component({
  selector: 'test',
  template: '<div *ngIf="user as u">{{u.name}}</div>',
  standalone: false,
})
export class TestCmp {
  user: {name: string}|null|false;
}

@NgModule({
  declarations: [TestCmp],
  imports: [CommonModule],
})
export class Module {}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "should check basic usage of NgFor",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {CommonModule} from '@angular/common';
import {Component, NgModule} from '@angular/core';

@Component({
  selector: 'test',
  template: '<div *ngFor="let user of users">{{user.name}}</div>',
  standalone: false,
})
export class TestCmp {
  users: {name: string}[];
}

@NgModule({
  declarations: [TestCmp],
  imports: [CommonModule],
})
export class Module {}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "should report an error inside the NgFor template",
        options: r#"{"strictTemplates":true,"strictInputTypes":true}"#,
        files: &[(
            "test.ts",
            r#"
import {CommonModule} from '@angular/common';
import {Component, NgModule} from '@angular/core';

@Component({
  selector: 'test',
  template: '<div *ngFor="let user of users">{{user.does_not_exist}}</div>',
  standalone: false,
})
export class TestCmp {
  users: {name: string}[];
}

@NgModule({
  declarations: [TestCmp],
  imports: [CommonModule],
})
export class Module {}
"#,
        )],
        errors: &[("test.ts", (7, 53, 14), "2339 does_not_exist")],
    },
    Case {
        name: "should accept an NgFor iteration over an any-typed value",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {CommonModule} from '@angular/common';
import {Component, NgModule} from '@angular/core';

@Component({
  selector: 'test',
  template: '<div *ngFor="let user of users">{{user.name}}</div>',
  standalone: false,
})
export class TestCmp {
  users: any;
}

@NgModule({
  declarations: [TestCmp],
  imports: [CommonModule],
})
export class Module {}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "should accept NgFor iteration over a QueryList",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {CommonModule} from '@angular/common';
import {Component, NgModule, QueryList} from '@angular/core';

@Component({
  selector: 'test',
  template: '<div *ngFor="let user of users">{{user.name}}</div>',
  standalone: false,
})
export class TestCmp {
  users!: QueryList<{name: string}>;
}

@NgModule({
  declarations: [TestCmp],
  imports: [CommonModule],
})
export class Module {}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "should accept NgFor iteration when trackBy is used with a wider type",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {CommonModule} from '@angular/common';
import {Component, NgModule} from '@angular/core';

interface Base {
  id: string;
}

interface Derived extends Base {
  name: string;
}

@Component({
  selector: 'test',
  template: '<div *ngFor="let derived of derivedList; trackBy: trackByBase">{{derived.name}}</div>',
  standalone: false,
})
export class TestCmp {
  derivedList!: Derived[];

  trackByBase(index: number, item: Base): string {
    return item.id;
  }
}

@NgModule({
  declarations: [TestCmp],
  imports: [CommonModule],
})
export class Module {}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "should accept NgFor iteration when trackBy is used with an `any` array",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {CommonModule} from '@angular/common';
import {Component, NgModule} from '@angular/core';

interface ItemType {
  id: string;
}

@Component({
  selector: 'test',
  template: '<div *ngFor="let item of anyList; trackBy: trackByBase">{{item.name}}</div>',
  standalone: false,
})
export class TestCmp {
  anyList!: any[];

  trackByBase(index: number, item: ItemType): string {
    return item.id;
  }
}

@NgModule({
  declarations: [TestCmp],
  imports: [CommonModule],
})
export class Module {}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "should reject NgFor iteration when trackBy is incompatible with item type",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {CommonModule} from '@angular/common';
import {Component, NgModule} from '@angular/core';

interface ItemType {
  id: string;
}

interface UnrelatedType {
  name: string;
}

@Component({
  selector: 'test',
  template: '<div *ngFor="let item of unrelatedList; trackBy: trackByBase">{{item.name}}</div>',
  standalone: false,
})
export class TestCmp {
  unrelatedList!: UnrelatedType[];

  trackByBase(index: number, item: ItemType): string {
    return item.id;
  }
}

@NgModule({
  declarations: [TestCmp],
  imports: [CommonModule],
})
export class Module {}
"#,
        )],
        errors: &[("test.ts", (15, 54, 7), "2322 trackBy")],
    },
    Case {
        name: "should infer the context of NgFor",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {CommonModule} from '@angular/common';
import {Component, NgModule} from '@angular/core';

@Component({
  selector: 'test',
  template: '<div *ngFor="let user of users as all">{{all.length}}</div>',
  standalone: false,
})
export class TestCmp {
  users: {name: string}[];
}

@NgModule({
  declarations: [TestCmp],
  imports: [CommonModule],
})
export class Module {}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "should allow the implicit value of an NgFor to be invoked",
        options: r#"{"strictTemplates":true,"strictInputTypes":true}"#,
        files: &[(
            "test.ts",
            r#"
import {CommonModule} from '@angular/common';
import {Component, NgModule} from '@angular/core';

@Component({
  selector: 'test',
  template: '<div *ngFor="let fn of functions">{{fn()}}</div>',
  standalone: false,
})
export class TestCmp {
  functions = [() => 1, () => 2];
}

@NgModule({
  declarations: [TestCmp],
  imports: [CommonModule],
})
export class Module {}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "should infer the context of NgIf",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {CommonModule} from '@angular/common';
import {Component, NgModule} from '@angular/core';
@Component({
  selector: 'test',
  template: '<div *ngIf="getUser(); let user">{{user.nonExistingProp}}</div>',
  standalone: false,
})
export class TestCmp {
  getUser(): {name: string} {
    return {name: 'frodo'};
  }
}
@NgModule({
  declarations: [TestCmp],
  imports: [CommonModule],
})
export class Module {}
"#,
        )],
        errors: &[("test.ts", (6, 54, 15), "2339 nonExistingProp")],
    },
    Case {
        name: "should report an error with an unknown local ref target",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, NgModule} from '@angular/core';

@Component({
  selector: 'test',
  template: '<div #ref="unknownTarget"></div>',
  standalone: false,
})
export class TestCmp {}

@NgModule({
  declarations: [TestCmp],
})
export class Module {}
"#,
        )],
        errors: &[("test.ts", (6, 25, 13), "NG8003 unknownTarget")],
    },
    Case {
        name: "should treat an unknown local ref target as type any",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, NgModule} from '@angular/core';

@Component({
  selector: 'test',
  template: '<div #ref="unknownTarget">{{ use(ref) }}</div>',
  standalone: false,
})
export class TestCmp {
  use(ref: string): string { return ref; }
}

@NgModule({
  declarations: [TestCmp],
})
export class Module {}
"#,
        )],
        errors: &[("test.ts", (6, 25, 13), "NG8003 unknownTarget")],
    },
    Case {
        name: "should report an error with an unknown pipe",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component, NgModule} from '@angular/core';

@Component({
  selector: 'test',
  template: '{{expr | unknown}}',
  standalone: false,
})
export class TestCmp {
  expr = 3;
}

@NgModule({
  declarations: [TestCmp],
})
export class Module {}
",
        )],
        errors: &[("test.ts", (6, 23, 7), "NG8004 unknown")],
    },
    Case {
        name: "should report an error with an unknown pipe even if `strictTemplates` is disabled",
        options: r#"{"strictTemplates":false}"#,
        files: &[(
            "test.ts",
            r"
import {Component, NgModule} from '@angular/core';

@Component({
  selector: 'test',
  template: '{{expr | unknown}}',
  standalone: false,
})
export class TestCmp {
  expr = 3;
}

@NgModule({
  declarations: [TestCmp],
})
export class Module {}
",
        )],
        errors: &[("test.ts", (6, 23, 7), "NG8004 unknown")],
    },
    Case {
        name: "should report an error with pipe bindings",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {CommonModule} from '@angular/common';
import {Component, NgModule} from '@angular/core';

@Component({
  selector: 'test',
  template: `
    checking the input type to the pipe:
    {{user | index: 1}}

    checking the return type of the pipe:
    {{(users | index: 1).does_not_exist}}

    checking the argument type:
    {{users | index: 'test'}}

    checking the argument count:
    {{users | index: 1:2}}
  `,
  standalone: false,
})
export class TestCmp {
  user: {name: string};
  users: {name: string}[];
}

@NgModule({
  declarations: [TestCmp],
  imports: [CommonModule],
})
export class Module {}
",
        )],
        errors: &[
            ("test.ts", (9, 7, 4), "2345 user"),
            ("test.ts", (12, 26, 14), "2339 does_not_exist"),
            ("test.ts", (15, 22, 6), "2345 'test'"),
            ("test.ts", (18, 24, 1), "2554 2"),
        ],
    },
    Case {
        name: "should constrain types using type parameter bounds",
        options: r#"{"strictTemplates":true,"strictInputTypes":true,"strictContextGenerics":true}"#,
        files: &[(
            "test.ts",
            r#"
import {CommonModule} from '@angular/common';
import {Component, Input, NgModule} from '@angular/core';

@Component({
  selector: 'test',
  template: '<div *ngFor="let user of users">{{user.does_not_exist}}</div>',
  standalone: false,
})
export class TestCmp<T extends {name: string}> {
  @Input() users: T[];
}

@NgModule({
  declarations: [TestCmp],
  imports: [CommonModule],
})
export class Module {}
"#,
        )],
        errors: &[("test.ts", (7, 53, 14), "2339 does_not_exist")],
    },
    Case {
        name: "should type check increment/decrement operations",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';

@Component({template: '<button (click)="name++"></button>'})
export class TestCmp {
  name = 'frodo';
}
"#,
        )],
        errors: &[("test.ts", (4, 41, 4), "2356 name")],
    },
    Case {
        name: "should type check increment/decrement targets",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';

@Component({template: '<button (click)="doesNotExist++"></button>'})
export class TestCmp {}
"#,
        )],
        errors: &[("test.ts", (4, 41, 12), "2339 doesNotExist")],
    },
    Case {
        name: "microsyntax variables > should be treated as 'any' without strictTemplates",
        options: r#"{"strictTemplates":false}"#,
        files: &[(
            "test.ts",
            r#"
import {CommonModule} from '@angular/common';
import {Component, NgModule} from '@angular/core';

@Component({
  selector: 'test',
  template: `<div *ngFor="let foo of foos as foos">
    {{foo.name}} of {{foos.nonExistingProp}}
  </div>
  `,
  standalone: false,
})
export class TestCmp {
  foos: {name: string}[];
}

@NgModule({
  declarations: [TestCmp],
  imports: [CommonModule],
})
export class Module {}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "microsyntax variables > should be correctly inferred under strictTemplates",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {CommonModule} from '@angular/common';
import {Component, NgModule} from '@angular/core';

@Component({
  selector: 'test',
  template: `<div *ngFor="let foo of foos as foos">
    {{foo.name}} of {{foos.nonExistingProp}}
  </div>
  `,
  standalone: false,
})
export class TestCmp {
  foos: {name: string}[];
}

@NgModule({
  declarations: [TestCmp],
  imports: [CommonModule],
})
export class Module {}
"#,
        )],
        errors: &[("test.ts", (8, 28, 15), "2339 nonExistingProp")],
    },
    Case {
        name: "should properly type-check inherited directives",
        options: r#"{"strictTemplates":true,"strictInputTypes":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, Input, NgModule} from '@angular/core';

@Directive()
export class AbstractDir {
  @Input() fromAbstract!: number;
}

@Directive({
  selector: '[base]',
  standalone: false,
})
export class BaseDir extends AbstractDir {
  @Input() fromBase!: string;
}

@Directive({
  selector: '[child]',
  standalone: false,
})
export class ChildDir extends BaseDir {
  @Input() fromChild!: boolean;
}

@Component({
  selector: 'test',
  template: '<div child [fromAbstract]="true" [fromBase]="3" [fromChild]="4"></div>',
  standalone: false,
})
export class TestCmp {}

@NgModule({
  declarations: [TestCmp, ChildDir],
})
export class Module {}
"#,
        )],
        errors: &[
            ("test.ts", (27, 26, 12), "2322 fromAbstract"),
            ("test.ts", (27, 48, 8), "2322 fromBase"),
            ("test.ts", (27, 63, 9), "2322 fromChild"),
        ],
    },
    Case {
        name: "should properly type-check inherited directives from external libraries",
        options: r#"{"strictTemplates":true,"strictInputTypes":true}"#,
        files: &[
            (
                "node_modules/external/index.d.ts",
                r"
import * as i0 from '@angular/core';

export declare class AbstractDir {
  fromAbstract: number;

  static ɵdir: i0.ɵɵDirectiveDeclaration<AbstractDir, never, never, {'fromAbstract': 'fromAbstract'}, never, never>;
}

export declare class BaseDir extends AbstractDir {
  fromBase: string;

  static ɵdir: i0.ɵɵDirectiveDeclaration<BaseDir, '[base]', never, {'fromBase': 'fromBase'}, never, never>;
}

export declare class ExternalModule {
  static ɵmod: i0.ɵɵNgModuleDeclaration<ExternalModule, [typeof BaseDir], never, [typeof BaseDir]>;
}
",
            ),
            (
                "test.ts",
                r#"
import {Component, Directive, Input, NgModule} from '@angular/core';
import {BaseDir, ExternalModule} from 'external';

@Directive({
  selector: '[child]',
  standalone: false,
})
export class ChildDir extends BaseDir {
  @Input() fromChild!: boolean;
}

@Component({
  selector: 'test',
  template: '<div child [fromAbstract]="true" [fromBase]="3" [fromChild]="4"></div>',
  standalone: false,
})
export class TestCmp {}

@NgModule({
  declarations: [TestCmp, ChildDir],
  imports: [ExternalModule],
})
export class Module {}
"#,
            ),
        ],
        errors: &[
            ("test.ts", (15, 26, 12), "2322 fromAbstract"),
            ("test.ts", (15, 48, 8), "2322 fromBase"),
            ("test.ts", (15, 63, 9), "2322 fromChild"),
        ],
    },
    Case {
        name: "should detect a duplicate variable declaration",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, NgModule} from '@angular/core';
import {CommonModule} from '@angular/common';

@Component({
  selector: 'test',
  template: `
    <div *ngFor="let i of items; let i = index">
      {{i}}
    </div>
  `,
  standalone: false,
})
export class TestCmp {
  items!: string[];
}

@NgModule({
  declarations: [TestCmp],
  imports: [CommonModule],
})
export class Module {}
"#,
        )],
        errors: &[("test.ts", (8, 34, 13), "NG8006 let i = index")],
    },
    Case {
        name: "should still type-check when fileToModuleName aliasing is enabled, but alias exports are not in the .d.ts file",
        options: r#"{"_useHostForImportGeneration":true,"strictTemplates":true}"#,
        files: &[
            (
                "alpha.d.ts",
                r#"
import {ɵɵDirectiveDeclaration, ɵɵNgModuleDeclaration} from '@angular/core';

export declare class ExternalDir {
  input: string;
  static ɵdir: ɵɵDirectiveDeclaration<ExternalDir, '[test]', never, { 'input': "input" }, never, never>;
}

export declare class AlphaModule {
  static ɵmod: ɵɵNgModuleDeclaration<AlphaModule, [typeof ExternalDir], never, [typeof ExternalDir]>;
}
"#,
            ),
            (
                "beta.d.ts",
                r"
import {ɵɵNgModuleDeclaration} from '@angular/core';
import {AlphaModule} from './alpha';

export declare class BetaModule {
  static ɵmod: ɵɵNgModuleDeclaration<BetaModule, never, never, [typeof AlphaModule]>;
}
",
            ),
            (
                "test.ts",
                r#"
import {Component, NgModule} from '@angular/core';
import {BetaModule} from './beta';

@Component({
  selector: 'cmp',
  template: '<div test input="value"></div>',
  standalone: false,
})
export class Cmp {}

@NgModule({
  declarations: [Cmp],
  imports: [BetaModule],
})
export class Module {}
"#,
            ),
        ],
        errors: &[],
    },
    Case {
        name: "input coercion > should coerce an input using a transform function if provided",
        options: r#"{"strictTemplates":true,"strictInputTypes":true}"#,
        files: &[
            (
                "node_modules/@angular/material/index.d.ts",
                r"
import * as i0 from '@angular/core';

export declare class MatInput {
  value: string;
  static ɵdir: i0.ɵɵDirectiveDeclaration<MatInput, '[matInput]', never, {'value': 'value'}, {}, never>;
  static ngAcceptInputType_value: string|number;
}

export declare class MatInputModule {
  static ɵmod: i0.ɵɵNgModuleDeclaration<MatInputModule, [typeof MatInput], never, [typeof MatInput]>;
}
",
            ),
            (
                "test.ts",
                r#"
import {Component, NgModule} from '@angular/core';
import {MatInputModule} from '@angular/material';

@Component({
  selector: 'blah',
  template: '<input matInput [value]="someNumber">',
  standalone: false,
})
export class FooCmp {
  someNumber = 3;
}

@NgModule({
  declarations: [FooCmp],
  imports: [MatInputModule],
})
export class FooModule {}
"#,
            ),
        ],
        errors: &[],
    },
    Case {
        name: "input coercion > should apply coercion members of base classes",
        options: r#"{"strictTemplates":true,"strictInputTypes":true}"#,
        files: &[
            (
                "node_modules/@angular/material/index.d.ts",
                r"
import * as i0 from '@angular/core';

export declare class MatInput {
  value: string;
  static ɵdir: i0.ɵɵDirectiveDeclaration<MatInput, '[matInput]', never, {'value': 'value'}, {}, never>;
  static ngAcceptInputType_value: string|number;
}

export declare class MatInputModule {
  static ɵmod: i0.ɵɵNgModuleDeclaration<MatInputModule, [typeof MatInput], never, [typeof MatInput]>;
}
",
            ),
            (
                "test.ts",
                r#"
import {Component, Directive, Input, NgModule} from '@angular/core';

@Directive()
export class BaseDir {
  @Input()
  value: string;

  static ngAcceptInputType_value: string|number;
}

@Directive({
  selector: '[dir]',
  standalone: false,
})
export class MyDir extends BaseDir {}

@Component({
  selector: 'blah',
  template: '<input dir [value]="someNumber">',
  standalone: false,
})
export class FooCmp {
  someNumber = 3;
}

@NgModule({
  declarations: [MyDir, FooCmp],
})
export class FooModule {}
"#,
            ),
        ],
        errors: &[],
    },
    Case {
        name: "input coercion > should give an error if the binding expression type is not accepted by the coercion function",
        options: r#"{"strictTemplates":true,"strictInputTypes":true}"#,
        files: &[
            (
                "node_modules/@angular/material/index.d.ts",
                r"
import * as i0 from '@angular/core';

export declare class MatInput {
  value: string;
  static ɵdir: i0.ɵɵDirectiveDeclaration<MatInput, '[matInput]', never, {'value': 'value'}, {}, never>;
  static ngAcceptInputType_value: string|number;
}

export declare class MatInputModule {
  static ɵmod: i0.ɵɵNgModuleDeclaration<MatInputModule, [typeof MatInput], never, [typeof MatInput]>;
}
",
            ),
            (
                "test.ts",
                r#"
import {Component, NgModule, Input, Directive} from '@angular/core';
import {MatInputModule} from '@angular/material';

@Component({
  selector: 'blah',
  template: '<input matInput [value]="invalidType">',
  standalone: false,
})
export class FooCmp {
  invalidType = true;
}

@NgModule({
  declarations: [FooCmp],
  imports: [MatInputModule],
})
export class FooModule {}
"#,
            ),
        ],
        errors: &[("test.ts", (7, 31, 5), "2322 value")],
    },
    Case {
        name: "input coercion > should give an error for undefined bindings into regular inputs when coercion members are present",
        options: STRICT,
        files: &[
            (
                "node_modules/@angular/material/index.d.ts",
                r"
import * as i0 from '@angular/core';

export declare class MatInput {
  value: string;
  static ɵdir: i0.ɵɵDirectiveDeclaration<MatInput, '[matInput]', never, {'value': 'value'}, {}, never>;
  static ngAcceptInputType_value: string|number;
}

export declare class MatInputModule {
  static ɵmod: i0.ɵɵNgModuleDeclaration<MatInputModule, [typeof MatInput], never, [typeof MatInput]>;
}
",
            ),
            (
                "test.ts",
                r#"
import {Component, Directive, NgModule, Input} from '@angular/core';

@Component({
  selector: 'blah',
  template: '<input dir [regular]="undefined" [coerced]="1">',
  standalone: false,
})
export class FooCmp {
  invalidType = true;
}

@Directive({
  selector: '[dir]',
  standalone: false,
})
export class CoercionDir {
  @Input() regular: string;
  @Input() coerced: boolean;

  static ngAcceptInputType_coerced: boolean|number;
}

@NgModule({
  declarations: [FooCmp, CoercionDir],
})
export class FooModule {}
"#,
            ),
        ],
        errors: &[("test.ts", (6, 26, 7), "2322 regular")],
    },
    Case {
        name: "input coercion > should type check using the first parameter type of a simple transform function",
        options: STRICT,
        files: &[
            (
                "node_modules/@angular/material/index.d.ts",
                r"
import * as i0 from '@angular/core';

export declare class MatInput {
  value: string;
  static ɵdir: i0.ɵɵDirectiveDeclaration<MatInput, '[matInput]', never, {'value': 'value'}, {}, never>;
  static ngAcceptInputType_value: string|number;
}

export declare class MatInputModule {
  static ɵmod: i0.ɵɵNgModuleDeclaration<MatInputModule, [typeof MatInput], never, [typeof MatInput]>;
}
",
            ),
            (
                "test.ts",
                r#"
import {Component, Directive, Input} from '@angular/core';

export function toNumber(val: boolean | string) { return 1; }

@Directive({selector: '[dir]'})
export class CoercionDir {
  @Input({transform: toNumber}) val!: number;
}

@Component({
  template: '<input dir [val]="invalidType">',
  imports: [CoercionDir],
})
export class FooCmp {
  invalidType = 1;
}
"#,
            ),
        ],
        errors: &[("test.ts", (12, 26, 3), "2322 val")],
    },
    Case {
        name: "input coercion > should type checking using the first parameter type of a simple inline transform function",
        options: STRICT,
        files: &[
            (
                "node_modules/@angular/material/index.d.ts",
                r"
import * as i0 from '@angular/core';

export declare class MatInput {
  value: string;
  static ɵdir: i0.ɵɵDirectiveDeclaration<MatInput, '[matInput]', never, {'value': 'value'}, {}, never>;
  static ngAcceptInputType_value: string|number;
}

export declare class MatInputModule {
  static ɵmod: i0.ɵɵNgModuleDeclaration<MatInputModule, [typeof MatInput], never, [typeof MatInput]>;
}
",
            ),
            (
                "test.ts",
                r#"
import {Component, Directive, Input} from '@angular/core';

@Directive({selector: '[dir]'})
export class CoercionDir {
  @Input({transform: (val: boolean | string) => 1}) val!: number;
}

@Component({
  template: '<input dir [val]="invalidType">',
  imports: [CoercionDir],
})
export class FooCmp {
  invalidType = 1;
}
"#,
            ),
        ],
        errors: &[("test.ts", (10, 26, 3), "2322 val")],
    },
    Case {
        name: "input coercion > should type check using the transform function specified in the `inputs` array",
        options: STRICT,
        files: &[
            (
                "node_modules/@angular/material/index.d.ts",
                r"
import * as i0 from '@angular/core';

export declare class MatInput {
  value: string;
  static ɵdir: i0.ɵɵDirectiveDeclaration<MatInput, '[matInput]', never, {'value': 'value'}, {}, never>;
  static ngAcceptInputType_value: string|number;
}

export declare class MatInputModule {
  static ɵmod: i0.ɵɵNgModuleDeclaration<MatInputModule, [typeof MatInput], never, [typeof MatInput]>;
}
",
            ),
            (
                "test.ts",
                r#"
import {Component, Directive, Input} from '@angular/core';

export function toNumber(val: boolean | string) { return 1; }

@Directive({
  selector: '[dir]',
  inputs: [{
    name: 'val',
    transform: toNumber
  }]
})
export class CoercionDir {
  val!: number;
}

@Component({
  template: '<input dir [val]="invalidType">',
  imports: [CoercionDir],
})
export class FooCmp {
  invalidType = 1;
}
"#,
            ),
        ],
        errors: &[("test.ts", (18, 26, 3), "2322 val")],
    },
    Case {
        name: "input coercion > should type check using the first parameter type of a built-in function",
        options: STRICT,
        files: &[
            (
                "node_modules/@angular/material/index.d.ts",
                r"
import * as i0 from '@angular/core';

export declare class MatInput {
  value: string;
  static ɵdir: i0.ɵɵDirectiveDeclaration<MatInput, '[matInput]', never, {'value': 'value'}, {}, never>;
  static ngAcceptInputType_value: string|number;
}

export declare class MatInputModule {
  static ɵmod: i0.ɵɵNgModuleDeclaration<MatInputModule, [typeof MatInput], never, [typeof MatInput]>;
}
",
            ),
            (
                "test.ts",
                r#"
import {Component, Directive, Input} from '@angular/core';

@Directive({selector: '[dir]'})
export class CoercionDir {
  @Input({transform: parseInt}) val!: number;
}

@Component({
  template: '<input dir [val]="invalidType">',
  imports: [CoercionDir],
})
export class FooCmp {
  invalidType = 1;
}
"#,
            ),
        ],
        errors: &[("test.ts", (10, 26, 3), "2322 val")],
    },
    Case {
        name: "input coercion > should type check an imported transform function with a complex type",
        options: STRICT,
        files: &[
            (
                "node_modules/@angular/material/index.d.ts",
                r"
import * as i0 from '@angular/core';

export declare class MatInput {
  value: string;
  static ɵdir: i0.ɵɵDirectiveDeclaration<MatInput, '[matInput]', never, {'value': 'value'}, {}, never>;
  static ngAcceptInputType_value: string|number;
}

export declare class MatInputModule {
  static ɵmod: i0.ɵɵNgModuleDeclaration<MatInputModule, [typeof MatInput], never, [typeof MatInput]>;
}
",
            ),
            (
                "types.ts",
                r"
export class ComplexObjValue {
  foo: boolean;
}

export interface ComplexObj {
  value: ComplexObjValue;
}
",
            ),
            (
                "utils.ts",
                r"
import {ComplexObj} from './types';

export type ToNumberType = string | boolean | ComplexObj;

export function toNumber(val: ToNumberType) { return 1; }
",
            ),
            (
                "test.ts",
                r#"
import {Component, Directive, Input} from '@angular/core';
import {toNumber} from './utils';

@Directive({selector: '[dir]'})
export class CoercionDir {
  @Input({transform: toNumber}) val!: number;
}

@Component({
  template: '<input dir [val]="invalidType">',
  imports: [CoercionDir],
})
export class FooCmp {
  invalidType = {
    value: {
      foo: 'hello'
    }
  };
}
"#,
            ),
        ],
        errors: &[("test.ts", (11, 26, 3), "2322 val")],
    },
    Case {
        name: "input coercion > should type check an imported transform function with a complex type from an external library",
        options: STRICT,
        files: &[
            (
                "node_modules/@angular/material/index.d.ts",
                r"
import * as i0 from '@angular/core';

export declare class MatInput {
  value: string;
  static ɵdir: i0.ɵɵDirectiveDeclaration<MatInput, '[matInput]', never, {'value': 'value'}, {}, never>;
  static ngAcceptInputType_value: string|number;
}

export declare class MatInputModule {
  static ɵmod: i0.ɵɵNgModuleDeclaration<MatInputModule, [typeof MatInput], never, [typeof MatInput]>;
}
",
            ),
            (
                "node_modules/external/index.d.ts",
                r"
export class ExternalComplexObjValue {
  foo: boolean;
}

export interface ExternalComplexObj {
  value: ExternalComplexObjValue;
}

export type ExternalToNumberType = string | boolean | ExternalComplexObj;

export declare function externalToNumber(val: ExternalToNumberType): number;
",
            ),
            (
                "test.ts",
                r#"
import {Component, Directive, Input} from '@angular/core';
import {externalToNumber} from 'external';

@Directive({selector: '[dir]'})
export class CoercionDir {
  @Input({transform: externalToNumber}) val!: number;
}

@Component({
  template: '<input dir [val]="invalidType">',
  imports: [CoercionDir],
})
export class FooCmp {
  invalidType = {
    value: {
      foo: 'hello'
    }
  };
}
"#,
            ),
        ],
        errors: &[("test.ts", (11, 26, 3), "2322 val")],
    },
    Case {
        name: "input coercion > should type check an input with a generic transform type",
        options: STRICT,
        files: &[
            (
                "node_modules/@angular/material/index.d.ts",
                r"
import * as i0 from '@angular/core';

export declare class MatInput {
  value: string;
  static ɵdir: i0.ɵɵDirectiveDeclaration<MatInput, '[matInput]', never, {'value': 'value'}, {}, never>;
  static ngAcceptInputType_value: string|number;
}

export declare class MatInputModule {
  static ɵmod: i0.ɵɵNgModuleDeclaration<MatInputModule, [typeof MatInput], never, [typeof MatInput]>;
}
",
            ),
            (
                "generics.ts",
                r"
export interface GenericWrapper<T> {
  value: T;
}
",
            ),
            (
                "types.ts",
                r"
export class ExportedClass {
  foo: boolean;
}
",
            ),
            (
                "test.ts",
                r#"
import {Component, Directive, Input} from '@angular/core';
import {GenericWrapper} from './generics';
import {ExportedClass} from './types';

export interface LocalInterface {
  foo: string;
}

@Directive({selector: '[dir]'})
export class CoercionDir {
  @Input({transform: (val: GenericWrapper<ExportedClass>) => 1}) importedVal!: number;
  @Input({transform: (val: GenericWrapper<LocalInterface>) => 1}) localVal!: number;
}

@Component({
  template: '<input dir [importedVal]="invalidType" [localVal]="invalidType">',
  imports: [CoercionDir],
})
export class FooCmp {
  invalidType = {
    value: {
      foo: 1
    }
  };
}
"#,
            ),
        ],
        errors: &[
            ("test.ts", (17, 26, 11), "2322 importedVal"),
            ("test.ts", (17, 54, 8), "2322 localVal"),
        ],
    },
    Case {
        name: "input coercion > should type check an input with a generic transform union type",
        options: STRICT,
        files: &[
            (
                "node_modules/@angular/material/index.d.ts",
                r"
import * as i0 from '@angular/core';

export declare class MatInput {
  value: string;
  static ɵdir: i0.ɵɵDirectiveDeclaration<MatInput, '[matInput]', never, {'value': 'value'}, {}, never>;
  static ngAcceptInputType_value: string|number;
}

export declare class MatInputModule {
  static ɵmod: i0.ɵɵNgModuleDeclaration<MatInputModule, [typeof MatInput], never, [typeof MatInput]>;
}
",
            ),
            (
                "types.ts",
                r"
interface GenericWrapper<T> {
  value: T;
}

export type CoercionType<T> = boolean | string | GenericWrapper<T>;
",
            ),
            (
                "test.ts",
                r#"
import {Component, Directive, Input} from '@angular/core';
import {CoercionType} from './types';

@Directive({selector: '[dir]'})
export class CoercionDir {
  @Input({transform: (val: CoercionType<string>) => 1}) val!: number;
}

@Component({
  template: '<input dir [val]="invalidType">',
  imports: [CoercionDir],
})
export class FooCmp {
  invalidType = {value: 1};
}
"#,
            ),
        ],
        errors: &[("test.ts", (11, 26, 3), "2322 val")],
    },
    Case {
        name: "input coercion > should type check an input with a generic transform type from an external library",
        options: STRICT,
        files: &[
            (
                "node_modules/@angular/material/index.d.ts",
                r"
import * as i0 from '@angular/core';

export declare class MatInput {
  value: string;
  static ɵdir: i0.ɵɵDirectiveDeclaration<MatInput, '[matInput]', never, {'value': 'value'}, {}, never>;
  static ngAcceptInputType_value: string|number;
}

export declare class MatInputModule {
  static ɵmod: i0.ɵɵNgModuleDeclaration<MatInputModule, [typeof MatInput], never, [typeof MatInput]>;
}
",
            ),
            (
                "node_modules/external/index.d.ts",
                r"
export interface ExternalGenericWrapper<T> {
  value: T;
}

export declare class ExternalClass {
  foo: boolean;
}
",
            ),
            (
                "test.ts",
                r#"
import {Component, Directive, Input} from '@angular/core';
import {ExternalGenericWrapper, ExternalClass} from 'external';

@Directive({selector: '[dir]'})
export class CoercionDir {
  @Input({transform: (val: ExternalGenericWrapper<ExternalClass>) => 1}) val!: number;
}

@Component({
  template: '<input dir [val]="invalidType">',
  imports: [CoercionDir],
})
export class FooCmp {
  invalidType = {
    value: {
      foo: 1
    }
  };
}
"#,
            ),
        ],
        errors: &[("test.ts", (11, 26, 3), "2322 val")],
    },
    Case {
        name: "input coercion > should allow any value to be assigned if the transform function has no parameters",
        options: STRICT,
        files: &[
            (
                "node_modules/@angular/material/index.d.ts",
                r"
import * as i0 from '@angular/core';

export declare class MatInput {
  value: string;
  static ɵdir: i0.ɵɵDirectiveDeclaration<MatInput, '[matInput]', never, {'value': 'value'}, {}, never>;
  static ngAcceptInputType_value: string|number;
}

export declare class MatInputModule {
  static ɵmod: i0.ɵɵNgModuleDeclaration<MatInputModule, [typeof MatInput], never, [typeof MatInput]>;
}
",
            ),
            (
                "test.ts",
                r#"
import {Component, Directive, Input} from '@angular/core';

@Directive({selector: '[dir]'})
export class CoercionDir {
  @Input({transform: () => 1}) val!: number;
}

@Component({
  template: '<input dir [val]="invalidType">',
  imports: [CoercionDir],
})
export class FooCmp {
  invalidType = {};
}
"#,
            ),
        ],
        errors: &[],
    },
    Case {
        name: "input coercion > should type check static inputs against the transform function type",
        options: STRICT,
        files: &[
            (
                "node_modules/@angular/material/index.d.ts",
                r"
import * as i0 from '@angular/core';

export declare class MatInput {
  value: string;
  static ɵdir: i0.ɵɵDirectiveDeclaration<MatInput, '[matInput]', never, {'value': 'value'}, {}, never>;
  static ngAcceptInputType_value: string|number;
}

export declare class MatInputModule {
  static ɵmod: i0.ɵɵNgModuleDeclaration<MatInputModule, [typeof MatInput], never, [typeof MatInput]>;
}
",
            ),
            (
                "test.ts",
                r#"
import {Component, Directive, Input} from '@angular/core';

export function toNumber(val: number | boolean) { return 1; }

@Directive({selector: '[dir]'})
export class CoercionDir {
  @Input({transform: toNumber}) val!: number;
}

@Component({
  template: '<input dir val="test">',
  imports: [CoercionDir],
})
export class FooCmp {}
"#,
            ),
        ],
        errors: &[("test.ts", (12, 25, 3), "2322 val")],
    },
    Case {
        name: "input coercion > should type check inputs with a transform function coming from a host directive",
        options: STRICT,
        files: &[
            (
                "node_modules/@angular/material/index.d.ts",
                r"
import * as i0 from '@angular/core';

export declare class MatInput {
  value: string;
  static ɵdir: i0.ɵɵDirectiveDeclaration<MatInput, '[matInput]', never, {'value': 'value'}, {}, never>;
  static ngAcceptInputType_value: string|number;
}

export declare class MatInputModule {
  static ɵmod: i0.ɵɵNgModuleDeclaration<MatInputModule, [typeof MatInput], never, [typeof MatInput]>;
}
",
            ),
            (
                "host-dir.ts",
                r"
import {Directive, Input} from '@angular/core';

export interface HostDirType {
  value: number;
}

@Directive({standalone: true})
export class HostDir {
  @Input({transform: (val: HostDirType) => 1}) val!: number;
}
",
            ),
            (
                "test.ts",
                r#"
import {Component, Directive, Input} from '@angular/core';
import {HostDir} from './host-dir';

@Directive({
  selector: '[dir]',
  hostDirectives: [{
    directive: HostDir,
    inputs: ['val']
  }]
})
export class CoercionDir {}

@Component({
  template: '<input dir [val]="invalidType">',
  imports: [CoercionDir],
})
export class FooCmp {
  invalidType = {
    value: 'hello'
  };
}
"#,
            ),
        ],
        errors: &[("test.ts", (15, 26, 3), "2322 val")],
    },
    Case {
        name: "input coercion > should type check inputs with a transform inherited from a parent class",
        options: STRICT,
        files: &[
            (
                "node_modules/@angular/material/index.d.ts",
                r"
import * as i0 from '@angular/core';

export declare class MatInput {
  value: string;
  static ɵdir: i0.ɵɵDirectiveDeclaration<MatInput, '[matInput]', never, {'value': 'value'}, {}, never>;
  static ngAcceptInputType_value: string|number;
}

export declare class MatInputModule {
  static ɵmod: i0.ɵɵNgModuleDeclaration<MatInputModule, [typeof MatInput], never, [typeof MatInput]>;
}
",
            ),
            (
                "host-dir.ts",
                r"
import {Directive, Input} from '@angular/core';

export interface ParentType {
  value: number;
}

@Directive({standalone: true})
export class Parent {
  @Input({transform: (val: ParentType) => 1}) val!: number;
}
",
            ),
            (
                "test.ts",
                r#"
import {Component, Directive, Input} from '@angular/core';
import {Parent} from './host-dir';

@Directive({selector: '[dir]'})
export class CoercionDir extends Parent {}

@Component({
  template: '<input dir [val]="invalidType">',
  imports: [CoercionDir],
})
export class FooCmp {
  invalidType = {
    value: 'hello'
  };
}
"#,
            ),
        ],
        errors: &[("test.ts", (9, 26, 3), "2322 val")],
    },
    Case {
        name: "input coercion > should type check inputs with transforms referring to an ambient type",
        options: STRICT,
        files: &[
            (
                "node_modules/@angular/material/index.d.ts",
                r"
import * as i0 from '@angular/core';

export declare class MatInput {
  value: string;
  static ɵdir: i0.ɵɵDirectiveDeclaration<MatInput, '[matInput]', never, {'value': 'value'}, {}, never>;
  static ngAcceptInputType_value: string|number;
}

export declare class MatInputModule {
  static ɵmod: i0.ɵɵNgModuleDeclaration<MatInputModule, [typeof MatInput], never, [typeof MatInput]>;
}
",
            ),
            (
                "test.ts",
                r#"
import {Component, Directive, NgModule, Input} from '@angular/core';

export class ElementRef<T> {
  nativeElement: T;
}

@Directive({
  selector: '[dir]',
})
export class Dir {
  @Input({transform: (val: HTMLInputElement | ElementRef<HTMLInputElement>) => {
    return val instanceof ElementRef ? val.nativeElement.value : val.value;
  }})
  expectsInput: string | null = null;
}

@Component({
  imports: [Dir],
  template: '<div dir [expectsInput]="someDiv"></div>',
})
export class App {
  someDiv!: HTMLDivElement;
}
"#,
            ),
        ],
        errors: &[("test.ts", (20, 24, 12), "2322 expectsInput")],
    },
    Case {
        name: "input coercion > should type check a two-way binding to an input with a transform",
        options: STRICT,
        files: &[
            (
                "node_modules/@angular/material/index.d.ts",
                r"
import * as i0 from '@angular/core';

export declare class MatInput {
  value: string;
  static ɵdir: i0.ɵɵDirectiveDeclaration<MatInput, '[matInput]', never, {'value': 'value'}, {}, never>;
  static ngAcceptInputType_value: string|number;
}

export declare class MatInputModule {
  static ɵmod: i0.ɵɵNgModuleDeclaration<MatInputModule, [typeof MatInput], never, [typeof MatInput]>;
}
",
            ),
            (
                "test.ts",
                r#"
import {Component, Directive, Input, Output, EventEmitter} from '@angular/core';

export function toNumber(val: boolean | string) { return 1; }

@Directive({selector: '[dir]'})
export class CoercionDir {
  @Input({transform: toNumber}) val!: number;
  @Output() valChange = new EventEmitter<number>();
}

@Component({
  template: '<input dir [(val)]="invalidType">',
  imports: [CoercionDir],
})
export class FooCmp {
  invalidType = 1;
}
"#,
            ),
        ],
        errors: &[("test.ts", (13, 27, 3), "2322 val")],
    },
    Case {
        name: "restricted inputs > with strictInputAccessModifiers > should produce diagnostics for inputs which assign to readonly, private, and protected fields",
        options: r#"{"strictTemplates":true,"strictInputTypes":true,"strictInputAccessModifiers":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, NgModule, Input, Directive} from '@angular/core';

@Component({
  selector: 'blah',
  template: '<div dir [readonlyField]="value" [protectedField]="value" [privateField]="value"></div>',
  standalone: false,
})
export class FooCmp {
  value = "value";
}


@Directive({
  selector: '[dir]',
  standalone: false,
})
export class TestDir {
  @Input()
  protected protectedField!: string;
  @Input()
  private privateField!: string;
  @Input()
  readonly readonlyField!: string;
}


@NgModule({
  declarations: [FooCmp, TestDir],
})
export class FooModule {}
"#,
        )],
        errors: &[
            ("test.ts", (6, 24, 13), "2540 readonlyField"),
            ("test.ts", (6, 48, 14), "2445 protectedField"),
            ("test.ts", (6, 73, 12), "2341 privateField"),
        ],
    },
    Case {
        name: "restricted inputs > with strictInputAccessModifiers > should produce diagnostics for inputs which assign to readonly, private, and protected fields inherited from a base class",
        options: r#"{"strictTemplates":true,"strictInputTypes":true,"strictInputAccessModifiers":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, NgModule, Input, Directive} from '@angular/core';

@Component({
  selector: 'blah',
  template: '<div child-dir [readonlyField]="value" [protectedField]="value" [privateField]="value"></div>',
  standalone: false,
})
export class FooCmp {
  value = "value";
}


@Directive({
  selector: '[dir]',
  standalone: false,
})
export class TestDir {
  @Input()
  protected protectedField!: string;
  @Input()
  private privateField!: string;
  @Input()
  readonly readonlyField!: string;
}


@Directive({
  selector: '[child-dir]',
  standalone: false,
})
export class ChildDir extends TestDir {
}

@NgModule({
  declarations: [FooCmp, ChildDir],
})
export class FooModule {}
"#,
        )],
        errors: &[
            ("test.ts", (6, 30, 13), "2540 readonlyField"),
            ("test.ts", (6, 54, 14), "2445 protectedField"),
            ("test.ts", (6, 79, 12), "2341 privateField"),
        ],
    },
    Case {
        name: "restricted inputs > with strictInputAccessModifiers > should report invalid type assignment when field name is not a valid JS identifier",
        options: r#"{"strictTemplates":true,"strictInputTypes":true,"strictInputAccessModifiers":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, NgModule, Input, Directive} from '@angular/core';

@Component({
  selector: 'blah',
  template: '<div dir [private-input.xs]="value"></div>',
  standalone: false,
})
export class FooCmp {
  value = 5;
}

@Directive({
  selector: '[dir]',
  standalone: false,
})
export class TestDir {
  @Input()
  private 'private-input.xs'!: string;
}

@NgModule({
  declarations: [FooCmp, TestDir],
})
export class FooModule {}
"#,
        )],
        errors: &[("test.ts", (6, 24, 16), "2322 private-input.xs")],
    },
    Case {
        name: "restricted inputs > with strict inputs > should not produce diagnostics for correct inputs which assign to readonly, private, or protected fields",
        options: r#"{"strictTemplates":true,"strictInputTypes":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, NgModule, Input, Directive} from '@angular/core';

@Component({
  selector: 'blah',
  template: '<div dir [readonlyField]="value" [protectedField]="value" [privateField]="value"></div>',
  standalone: false,
})
export class FooCmp {
  value = "value";
}


@Directive({
  selector: '[dir]',
  standalone: false,
})
export class TestDir {
  @Input()
  protected protectedField!: string;
  @Input()
  private privateField!: string;
  @Input()
  readonly readonlyField!: string;
}


@NgModule({
  declarations: [FooCmp, TestDir],
})
export class FooModule {}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "restricted inputs > with strict inputs > should not produce diagnostics for correct inputs which assign to readonly, private, or protected fields inherited from a base class",
        options: r#"{"strictTemplates":true,"strictInputTypes":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, NgModule, Input, Directive} from '@angular/core';

@Component({
  selector: 'blah',
  template: '<div child-dir [readonlyField]="value" [protectedField]="value" [privateField]="value"></div>',
  standalone: false,
})
export class FooCmp {
  value = "value";
}


@Directive({
  selector: '[dir]',
  standalone: false,
})
export class TestDir {
  @Input()
  protected protectedField!: string;
  @Input()
  private privateField!: string;
  @Input()
  readonly readonlyField!: string;
}


@Directive({
  selector: '[child-dir]',
  standalone: false,
})
export class ChildDir extends TestDir {
}

@NgModule({
  declarations: [FooCmp, ChildDir],
})
export class FooModule {}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "restricted inputs > with strict inputs > should widen the inferred literal type of readonly fields",
        options: r#"{"strictTemplates":true,"strictInputTypes":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, NgModule, Input, Directive} from '@angular/core';

@Component({
  selector: 'blah',
  template: '<div dir [showBadge]="true"></div>',
  standalone: false,
})
export class FooCmp {}

@Directive({
  selector: '[dir]',
  standalone: false,
})
export class TestDir {
  // Inferred as the literal type `false`; the binding must widen it to `boolean`.
  @Input() readonly showBadge = false;
}

@NgModule({
  declarations: [FooCmp, TestDir],
})
export class FooModule {}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "restricted inputs > with strict inputs > should produce diagnostics when assigning incorrect type to readonly, private, or protected fields",
        options: r#"{"strictTemplates":true,"strictInputTypes":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, NgModule, Input, Directive} from '@angular/core';

@Component({
  selector: 'blah',
  template: '<div dir [readonlyField]="value" [protectedField]="value" [privateField]="value"></div>',
  standalone: false,
})
export class FooCmp {
  value = 1;
}


@Directive({
  selector: '[dir]',
  standalone: false,
})
export class TestDir {
  @Input()
  protected protectedField!: string;
  @Input()
  private privateField!: string;
  @Input()
  readonly readonlyField!: string;
}


@NgModule({
  declarations: [FooCmp, TestDir],
})
export class FooModule {}
"#,
        )],
        errors: &[
            ("test.ts", (6, 24, 13), "2322 readonlyField"),
            ("test.ts", (6, 48, 14), "2322 protectedField"),
            ("test.ts", (6, 73, 12), "2322 privateField"),
        ],
    },
    Case {
        name: "should not produce diagnostics for undeclared inputs",
        options: r#"{"strictTemplates":true,"strictInputTypes":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, NgModule, Input, Directive} from '@angular/core';

@Component({
  selector: 'blah',
  template: '<div dir [undeclared]="value"></div>',
  standalone: false,
})
export class FooCmp {
  value = "value";
}

@Directive({
  selector: '[dir]',
  inputs: ['undeclared'],
  standalone: false,
})
export class TestDir {
}

@NgModule({
  declarations: [FooCmp, TestDir],
})
export class FooModule {}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "should produce diagnostics for invalid expressions when assigned into an undeclared input",
        options: r#"{"strictTemplates":true,"strictInputTypes":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, NgModule, Input, Directive} from '@angular/core';

@Component({
  selector: 'blah',
  template: '<div dir [undeclared]="value"></div>',
  standalone: false,
})
export class FooCmp {
}

@Directive({
  selector: '[dir]',
  inputs: ['undeclared'],
  standalone: false,
})
export class TestDir {
}

@NgModule({
  declarations: [FooCmp, TestDir],
})
export class FooModule {}
"#,
        )],
        errors: &[("test.ts", (6, 37, 5), "2339 value")],
    },
    Case {
        name: "should not produce diagnostics for undeclared inputs inherited from a base class",
        options: r#"{"strictTemplates":true,"strictInputTypes":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, NgModule, Input, Directive} from '@angular/core';

@Component({
  selector: 'blah',
  template: '<div dir [undeclaredBase]="value"></div>',
  standalone: false,
})
export class FooCmp {
  value = "value";
}

@Directive({
  inputs: ['undeclaredBase'],
  standalone: false,
})
export class BaseDir {
}

@Directive({
  selector: '[dir]',
  standalone: false,
})
export class TestDir extends BaseDir {
}

@NgModule({
  declarations: [FooCmp, TestDir],
})
export class FooModule {}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "should type check object spread assignments in templates",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  selector: 'test',
  template: '@let obj = {a: 1, ...foo}; {{checkObj(obj)}}',
})
export class TestCmp {
  foo = {b: 'two'};

  checkObj(obj: {a: number, b: number}) {}
}
",
        )],
        errors: &[("test.ts", (6, 52, 3), "2345 obj")],
    },
    Case {
        name: "should type check array spread elements in templates",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  selector: 'test',
  template: '@let array = [1, ...foo]; {{checkArray(array)}}',
})
export class TestCmp {
  foo = ['two'];

  checkArray(arr: number[]) {}
}
",
        )],
        errors: &[("test.ts", (6, 53, 5), "2345 array")],
    },
    Case {
        name: "should type check rest arguments in a function call",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  selector: 'test',
  template: `{{fn('one', ...rest)}}`,
})
export class TestCmp {
  rest = [2];
  fn(first: string, ...rest: string[]) {}
}
",
        )],
        errors: &[("test.ts", (6, 26, 7), "2345 ...rest")],
    },
    Case {
        name: "template literals > should treat template literals as strings",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: 'Result: {{getValue(`foo`)}}',
})
export class Main {
  getValue(value: number) {
    return value;
  }
}
",
        )],
        errors: &[("test.ts", (5, 24, 15), "2345 getValue(`foo`)")],
    },
    Case {
        name: "template literals > should check interpolations inside template literals",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: '{{`Hello ${getName(123)}`}}',
})
export class Main {
  getName(value: string) {
    return value;
  }
}
",
        )],
        errors: &[("test.ts", (5, 33, 3), "2345 123")],
    },
    Case {
        name: "template literals > should check template literals with escaped characters",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: '{{\`Hello \\`${check(name)}\\`\`}}',
})
export class Main {
  name = 'test';
  check(input: number): string {
    return String(input);
  }
}
",
        )],
        errors: &[("test.ts", (5, 33, 4), "2345 k(na")],
    },
    Case {
        name: "tagged template literals > should not produce diagnostics for valid tagged literals",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';

@Component({
  template: 'Result: {{ tag`foo` }} {{ tag`foo ${"bar"}` }}',
})
export class Main {
  tag(strings: TemplateStringsArray, ...args: string[]) {
    return '';
  }
}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "tagged template literals > should treat tagged template literals as strings",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: 'Result: {{ getValue(tag`foo`) }}',
})
export class Main {
  getValue(value: number) {
    return value;
  }
  tag(strings: TemplateStringsArray, ...args: string[]) {
    return '';
  }
}
",
        )],
        errors: &[("test.ts", (5, 34, 3), "2345 tag")],
    },
    Case {
        name: "tagged template literals > should produce diagnostics for invalid tag function",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: 'Result: {{ null`foo` }}',
})
export class Main { }
",
        )],
        errors: &[("test.ts", (5, 25, 4), "2349 null")],
    },
    Case {
        name: "tagged template literals > should produce diagnostics for invalid tag function arguments",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';

@Component({
  template: 'Result: {{ tag`foo${"str"}` }}',
})
export class Main {
  tag(strings: TemplateStringsArray, arg1: number, arg2: string) {
    return '';
  }
}
"#,
        )],
        errors: &[("test.ts", (5, 25, 3), "2554 tag")],
    },
    Case {
        name: "legacy schema checking with the DOM schema > should check for unknown elements",
        options: r#"{"strictTemplates":false}"#,
        files: &[(
            "test.ts",
            r"
import {Component, NgModule} from '@angular/core';
@Component({
  selector: 'blah',
  template: '<foo>test</foo>',
  standalone: false,
})
export class FooCmp {}
@NgModule({
  declarations: [FooCmp],
})
export class FooModule {}
",
        )],
        errors: &[("test.ts", (5, 14, 5), "NG8001 <foo>")],
    },
    Case {
        name: "legacy schema checking with the DOM schema > should check for unknown elements in standalone components",
        options: r#"{"strictTemplates":false}"#,
        files: &[(
            "test.ts",
            r"
import {Component, NgModule} from '@angular/core';
@Component({
  selector: 'blah',
  template: '<foo>test</foo>',
})
export class FooCmp {}
@NgModule({
  imports: [FooCmp],
})
export class FooModule {}
",
        )],
        errors: &[("test.ts", (5, 14, 5), "NG8001 <foo>")],
    },
    Case {
        name: "legacy schema checking with the DOM schema > should check for unknown properties in standalone components",
        options: r#"{"strictTemplates":false}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, NgModule} from '@angular/core';
@Component({
  selector: 'my-comp',
  template: '...',
})
export class MyComp {}

@Component({
  selector: 'blah',
  imports: [MyComp],
  template: '<my-comp [foo]="true"></my-comp>',
})
export class FooCmp {}
"#,
        )],
        errors: &[("test.ts", (12, 23, 12), r#"NG8002 [foo]="true""#)],
    },
    Case {
        name: "legacy schema checking with the DOM schema > should have a descriptive error for unknown elements that contain a dash",
        options: r#"{"strictTemplates":false}"#,
        files: &[(
            "test.ts",
            r"
import {Component, NgModule} from '@angular/core';
@Component({
  selector: 'blah',
  template: '<my-foo>test</my-foo>',
  standalone: false,
})
export class FooCmp {}
@NgModule({
  declarations: [FooCmp],
})
export class FooModule {}
",
        )],
        errors: &[("test.ts", (5, 14, 8), "NG8001 <my-foo>")],
    },
    Case {
        name: "legacy schema checking with the DOM schema > should have a descriptive error for unknown elements that contain a dash in standalone components",
        options: r#"{"strictTemplates":false}"#,
        files: &[(
            "test.ts",
            r"
import {Component, NgModule} from '@angular/core';
@Component({
  selector: 'blah',
  template: '<my-foo>test</my-foo>',
})
export class FooCmp {}
@NgModule({
  imports: [FooCmp],
})
export class FooModule {}
",
        )],
        errors: &[("test.ts", (5, 14, 8), "NG8001 <my-foo>")],
    },
    Case {
        name: "legacy schema checking with the DOM schema > should check for unknown properties",
        options: r#"{"strictTemplates":false}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, NgModule} from '@angular/core';
@Component({
  selector: 'blah',
  template: '<div [foo]="1">test</div>',
  standalone: false,
})
export class FooCmp {}
@NgModule({
  declarations: [FooCmp],
})
export class FooModule {}
"#,
        )],
        errors: &[("test.ts", (5, 19, 9), r#"NG8002 [foo]="1""#)],
    },
    Case {
        name: "legacy schema checking with the DOM schema > strictNgTemplateTypes > should check for unknown properties on an ng-template",
        options: r#"{"strictNgTemplateTypes":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';
@Component({
  selector: 'blah',
  template: '<ng-template [foo]="1"></ng-template>',
})
export class FooCmp {}
"#,
        )],
        errors: &[("test.ts", (5, 27, 9), r#"NG8002 [foo]="1""#)],
    },
    Case {
        name: "legacy schema checking with the DOM schema > strictNgTemplateTypes > should not check for unknown properties on an ng-template when NO_ERRORS_SCHEMA is used",
        options: r#"{"strictNgTemplateTypes":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, NO_ERRORS_SCHEMA} from '@angular/core';
@Component({
  selector: 'blah',
  template: '<ng-template [foo]="1"></ng-template>',
  schemas: [NO_ERRORS_SCHEMA],
})
export class FooCmp {}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "legacy schema checking with the DOM schema > strictNgTemplateTypes > should not report properties on an ng-template that are claimed by a directive",
        options: r#"{"strictNgTemplateTypes":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, Input} from '@angular/core';
@Directive({selector: '[foo]'})
export class FooDir {
  @Input() foo: number = 0;
}
@Component({
  selector: 'blah',
  imports: [FooDir],
  template: '<ng-template [foo]="1"></ng-template>',
})
export class FooCmp {}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "legacy schema checking with the DOM schema > strictNgTemplateTypes > should not report a binding that matches a directive selector without a corresponding input",
        options: r#"{"strictNgTemplateTypes":true}"#,
        files: &[(
            "test.ts",
            r"
import {Component, Directive} from '@angular/core';
@Directive({selector: '[foobar]'})
export class FoobarDirective {}
@Component({
  selector: 'blah',
  imports: [FoobarDirective],
  template: '<ng-template #foo [foobar]>foo</ng-template>',
})
export class FooCmp {}
",
        )],
        errors: &[],
    },
    Case {
        name: "legacy schema checking with the DOM schema > strictNgTemplateTypes > should not report an ng-template inside an SVG element",
        options: r#"{"strictNgTemplateTypes":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive} from '@angular/core';
@Directive({selector: '[ngTemplateOutlet]'})
export class NgTemplateOutlet {}
@Component({
  selector: 'blah',
  imports: [NgTemplateOutlet],
  template: '<svg><ng-template [ngTemplateOutlet]="foo"></ng-template></svg>',
})
export class FooCmp {
  foo: any;
}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "legacy schema checking with the DOM schema > strictNgTemplateTypes > should type-check the bound expression even when the binding only matches a directive selector",
        options: r#"{"strictNgTemplateTypes":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive} from '@angular/core';
@Directive({selector: '[foobar]'})
export class FoobarDirective {}
@Component({
  selector: 'blah',
  imports: [FoobarDirective],
  template: '<ng-template [foobar]="missingProp"></ng-template>',
})
export class FooCmp {}
"#,
        )],
        errors: &[("test.ts", (8, 37, 11), "2339 missingProp")],
    },
    Case {
        name: "legacy schema checking with the DOM schema > strictNgTemplateTypes > should type-check inputs on directives matching namespaced ng-template elements",
        options: r#"{"strictNgTemplateTypes":true}"#,
        files: &[(
            "test.ts",
            r"
import {Component, Directive, input} from '@angular/core';
@Directive({selector: '[svgDir]'})
export class SvgDir {
  readonly req = input.required<string>();
}
@Component({
  selector: 'blah',
  imports: [SvgDir],
  template: '<svg><ng-template svgDir></ng-template></svg>',
})
export class FooCmp {}
",
        )],
        errors: &[("test.ts", (10, 19, 20), "NG8008 <ng-template svgDir>")],
    },
    Case {
        name: "legacy schema checking with the DOM schema > strictNgTemplateTypes > should report standard DOM properties on ng-template",
        options: r#"{"strictNgTemplateTypes":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';
@Component({
  selector: 'blah',
  template: '<ng-template [id]="\'my-id\'"></ng-template>',
})
export class FooCmp {}
"#,
        )],
        errors: &[("test.ts", (5, 27, 16), r#"NG8002 [id]="\'my-id\'""#)],
    },
    Case {
        name: "legacy schema checking with the DOM schema > strictNgTemplateTypes > should report unknown properties on ng-template even when CUSTOM_ELEMENTS_SCHEMA is present",
        options: r#"{"strictNgTemplateTypes":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, CUSTOM_ELEMENTS_SCHEMA} from '@angular/core';
@Component({
  selector: 'blah',
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  template: '<ng-template [foo]="1"></ng-template>',
})
export class FooCmp {}
"#,
        )],
        errors: &[("test.ts", (6, 27, 9), r#"NG8002 [foo]="1""#)],
    },
    Case {
        name: "legacy schema checking with the DOM schema > strictNgTemplateTypes > should check nested ng-template schema in template bodies with deep schema checks",
        options: r#"{"strictTemplates":false,"annotateForClosureCompiler":true,"strictNgTemplateTypes":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';
@Component({
  selector: 'blah',
  template: '<ng-template><ng-template [foo]="1"></ng-template></ng-template>',
})
export class FooCmp {}
"#,
        )],
        errors: &[("test.ts", (5, 40, 9), r#"NG8002 [foo]="1""#)],
    },
    Case {
        name: "legacy schema checking with the DOM schema > strictNgTemplateTypes > should check unclaimed inputs on nested ng-template matching a directive with deep schema checks",
        options: r#"{"strictTemplates":false,"annotateForClosureCompiler":true,"strictNgTemplateTypes":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive} from '@angular/core';
@Directive({selector: '[myDir]'})
export class MyDir {}
@Component({
  selector: 'blah',
  imports: [MyDir],
  template: '<ng-template><ng-template myDir [foo]="1"></ng-template></ng-template>',
})
export class FooCmp {}
"#,
        )],
        errors: &[("test.ts", (8, 46, 9), r#"NG8002 [foo]="1""#)],
    },
    Case {
        name: "legacy schema checking with the DOM schema > strictNgTemplateTypes > should not report an ng-template inside an XHTML element",
        options: r#"{"strictNgTemplateTypes":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive} from '@angular/core';
@Directive({selector: '[ngIf]'})
export class NgIf {}
@Component({
  selector: 'blah',
  imports: [NgIf],
  template: '<xhtml:div xmlns:xhtml="http://www.w3.org/1999/xhtml"><ng-template [ngIf]="true"></ng-template></xhtml:div>',
})
export class FooCmp {}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "legacy schema checking with the DOM schema > strictNgTemplateTypes > should not report an ng-template error for unknown structural directives",
        options: r#"{"strictNgTemplateTypes":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';
@Component({
  selector: 'blah',
  template: '<div *unknown="1"></div>',
})
export class FooCmp {}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "legacy schema checking with the DOM schema > strictNgTemplateTypes > should report unclaimed properties on an ng-template that matches a directive",
        options: r#"{"strictNgTemplateTypes":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, Input} from '@angular/core';
@Directive({selector: '[foo]'})
export class FooDir {
  @Input() foo: number = 0;
}
@Component({
  selector: 'blah',
  imports: [FooDir],
  template: '<ng-template [foo]="1" [bar]="2"></ng-template>',
})
export class FooCmp {}
"#,
        )],
        errors: &[("test.ts", (10, 37, 9), r#"NG8002 [bar]="2""#)],
    },
    Case {
        name: "legacy schema checking with the DOM schema > strictNgTemplateTypes > should not report properties on an ng-template inside an explicitly namespaced element",
        options: r#"{"strictNgTemplateTypes":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';
import {CommonModule} from '@angular/common';
@Component({
  selector: 'blah',
  imports: [CommonModule],
  template: `
    <ng-template>
      <xhtml:div xmlns:xhtml="http://www.w3.org/1999/xhtml">
        <ng-template [ngIf]="true"> </ng-template>
      </xhtml:div>
    </ng-template>
  `,
})
export class FooCmp {}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "legacy schema checking with the DOM schema > strictNgTemplateTypes > should not report properties on an ng-template inside an svg element",
        options: r#"{"strictNgTemplateTypes":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';
import {CommonModule} from '@angular/common';
@Component({
  selector: 'blah',
  imports: [CommonModule],
  template: `
    <ng-template #foo>foo</ng-template>
    <svg>
      <ng-template [ngTemplateOutlet]="foo"></ng-template>
    </svg>
  `,
})
export class FooCmp {}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "legacy schema checking with the DOM schema > should convert property names when binding special properties",
        options: r#"{"strictTemplates":false}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, NgModule} from '@angular/core';
@Component({
  selector: 'blah',
  template: '<label [for]="test">',
  standalone: false,
})
export class FooCmp {
  test: string = 'test';
}
@NgModule({
  declarations: [FooCmp],
})
export class FooModule {}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "legacy schema checking with the DOM schema > should produce diagnostics for custom-elements-style elements when not using the CUSTOM_ELEMENTS_SCHEMA",
        options: r#"{"strictTemplates":false}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, NgModule} from '@angular/core';
@Component({
  selector: 'blah',
  template: '<custom-element [foo]="1">test</custom-element>',
  standalone: false,
})
export class FooCmp {}
@NgModule({
  declarations: [FooCmp],
})
export class FooModule {}
"#,
        )],
        errors: &[
            ("test.ts", (5, 14, 26), r#"NG8001 <custom-element [foo]="1">"#),
            ("test.ts", (5, 30, 9), r#"NG8002 [foo]="1""#),
        ],
    },
    Case {
        name: "legacy schema checking with the DOM schema > should not produce diagnostics for custom-elements-style elements when using the CUSTOM_ELEMENTS_SCHEMA",
        options: r#"{"strictTemplates":false}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, NgModule, CUSTOM_ELEMENTS_SCHEMA} from '@angular/core';

@Component({
  selector: 'blah',
  template: '<custom-element [foo]="1">test</custom-element>',
  standalone: false,
})
export class FooCmp {}

@NgModule({
  declarations: [FooCmp],
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
})
export class FooModule {}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "legacy schema checking with the DOM schema > should report unknown element error when matched only by an attribute directive",
        options: r#"{"strictTemplates":true,"strictUnknownElements":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, Input} from '@angular/core';

@Directive({
  selector: '[formControl]',
})
export class FormControlDir {
  @Input() formControl!: any;
}

@Component({
  selector: 'test-cmp',
  imports: [FormControlDir],
  template: '<tn-uploader [formControl]="ctrl"></tn-uploader>',
})
export class TestCmp {
  ctrl = {};
}
"#,
        )],
        errors: &[("test.ts", (14, 14, 34), r#"NG8001 <tn-uploader [formControl]="ctrl">"#)],
    },
    Case {
        name: "legacy schema checking with the DOM schema > should not report unknown element error when matched by a directive targeting the tag name",
        options: r#"{"strictTemplates":true,"strictUnknownElements":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, Input} from '@angular/core';

@Directive({
  selector: 'router-outlet',
})
export class RouterOutletDir {
  @Input() name: string = '';
}

@Component({
  selector: 'test-cmp',
  imports: [RouterOutletDir],
  template: '<router-outlet [name]="outletName"></router-outlet>',
})
export class TestCmp {
  outletName = 'main';
}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "legacy schema checking with the DOM schema > should not report unknown element error when matched by attribute directive with CUSTOM_ELEMENTS_SCHEMA",
        options: r#"{"strictTemplates":true,"strictUnknownElements":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, Input, CUSTOM_ELEMENTS_SCHEMA} from '@angular/core';

@Directive({
  selector: '[formControl]',
})
export class FormControlDir {
  @Input() formControl!: any;
}

@Component({
  selector: 'test-cmp',
  imports: [FormControlDir],
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  template: '<tn-uploader [formControl]="ctrl"></tn-uploader>',
})
export class TestCmp {
  ctrl = {};
}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "legacy schema checking with the DOM schema > should not report unknown element error for standard HTML element with attribute directive",
        options: r#"{"strictTemplates":true,"strictUnknownElements":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, Input} from '@angular/core';

@Directive({
  selector: '[matButton]',
})
export class MatButtonDir {
  @Input() color: string = '';
}

@Component({
  selector: 'test-cmp',
  imports: [MatButtonDir],
  template: '<button matButton [color]="btnColor">Click</button>',
})
export class TestCmp {
  btnColor = 'primary';
}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "legacy schema checking with the DOM schema > should not produce diagnostics when using the NO_ERRORS_SCHEMA",
        options: r#"{"strictTemplates":false}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, NgModule, NO_ERRORS_SCHEMA} from '@angular/core';

@Component({
  selector: 'blah',
  template: '<foo [bar]="1"></foo>',
  standalone: false,
})
export class FooCmp {}

@NgModule({
  declarations: [FooCmp],
  schemas: [NO_ERRORS_SCHEMA],
})
export class FooModule {}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "legacy schema checking with the DOM schema > should allow HTML elements inside SVG foreignObject",
        options: r#"{"strictTemplates":false}"#,
        files: &[(
            "test.ts",
            r"
import {Component, NgModule} from '@angular/core';
@Component({
  selector: 'blah',
  template: `
    <svg>
      <svg:foreignObject>
        <xhtml:div>Hello</xhtml:div>
      </svg:foreignObject>
    </svg>
  `,
  standalone: false,
})
export class FooCmp {}
@NgModule({
  declarations: [FooCmp],
})
export class FooModule {}
",
        )],
        errors: &[],
    },
    Case {
        name: "legacy schema checking with the DOM schema > should allow HTML elements without explicit namespace inside SVG foreignObject",
        options: r#"{"strictTemplates":false}"#,
        files: &[(
            "test.ts",
            r"
import {Component, NgModule} from '@angular/core';
@Component({
  template: `
    <svg>
      <foreignObject>
        <div>Hello</div>
      </foreignObject>
    </svg>
  `,
  standalone: false,
})
export class FooCmp {}
@NgModule({
  declarations: [FooCmp],
})
export class FooModule {}
",
        )],
        errors: &[],
    },
    Case {
        name: "legacy schema checking with the DOM schema > should check for unknown elements inside an SVG foreignObject",
        options: r#"{"strictTemplates":false}"#,
        files: &[(
            "test.ts",
            r"
import {Component, NgModule} from '@angular/core';
@Component({
  selector: 'blah',
  template: `
    <svg>
      <svg:foreignObject>
        <xhtml:foo>Hello</xhtml:foo>
      </svg:foreignObject>
    </svg>
  `,
  standalone: false,
})
export class FooCmp {}
@NgModule({
  declarations: [FooCmp],
})
export class FooModule {}
",
        )],
        errors: &[("test.ts", (8, 9, 11), "NG8001 <xhtml:foo>")],
    },
    Case {
        name: "legacy schema checking with the DOM schema > should check for unknown elements without explicit namespace inside an SVG foreignObject",
        options: r#"{"strictTemplates":false}"#,
        files: &[(
            "test.ts",
            r"
import {Component, NgModule} from '@angular/core';
@Component({
  selector: 'blah',
  template: `
    <svg>
      <foreignObject>
        <foo>Hello</foo>
      </foreignObject>
    </svg>
  `,
  standalone: false,
})
export class FooCmp {}
@NgModule({
  declarations: [FooCmp],
})
export class FooModule {}
",
        )],
        errors: &[("test.ts", (8, 9, 5), "NG8001 <foo>")],
    },
    Case {
        name: "legacy schema checking with the DOM schema > should allow math elements",
        options: r#"{"strictTemplates":false}"#,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';
@Component({
  template: `
    <math>
      <mfrac>
        <mn>1</mn>
        <msqrt>
          <mn>2</mn>
        </msqrt>
      </mfrac>
    </math>
  `,
})
export class MathCmp {}
",
        )],
        errors: &[],
    },
    Case {
        name: "error locations [sync] > should be correct for direct templates",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component, NgModule} from '@angular/core';

@Component({
  selector: 'test',
  template: `<p>
    {{user.does_not_exist}}
  </p>`,
  standalone: false,
})
export class TestCmp {
  user: {name: string}[];
}
",
        )],
        errors: &[("test.ts", (7, 12, 14), "2339 does_not_exist")],
    },
    Case {
        name: "error locations [sync] > should be correct for indirect templates",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component, NgModule} from '@angular/core';

const TEMPLATE = `<p>
  {{user.does_not_exist}}
</p>`;

@Component({
  selector: 'test',
  template: TEMPLATE,
  standalone: false,
})
export class TestCmp {
  user: {name: string}[];
}
",
        )],
        errors: &[("test.ts", (5, 10, 14), "2339 does_not_exist")],
    },
    Case {
        name: "error locations [sync] > should be correct for external templates",
        options: STRICT,
        files: &[
            (
                "template.html",
                r"
<p>
          {{user.does_not_exist}}
        </p>
",
            ),
            (
                "test.ts",
                r"
import {Component, NgModule} from '@angular/core';


@Component({
  selector: 'test',
  templateUrl: './template.html',
  standalone: false,
})
export class TestCmp {
  user: {name: string}[];
}
",
            ),
        ],
        errors: &[("template.html", (3, 18, 14), "2339 does_not_exist")],
    },
    Case {
        name: "stability > should accept a program with a flat index",
        options: r#"{"strictTemplates":true,"flatModuleOutFile":"flat.js"}"#,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  selector: 'test-cmp',
  template: '{{expr}}'
})
export class TestCmp {
  expr = 'string';
}
",
        )],
        errors: &[],
    },
    Case {
        name: "stability > should not leave referencedFiles in a tagged state",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  selector: 'test-cmp',
  template: '{{expr}}'
})
export class TestCmp {
  expr = 'string';
}
",
        )],
        errors: &[],
    },
    Case {
        name: "stability > should allow for complete program reuse during incremental compilations",
        options: STRICT,
        files: &[
            (
                "test.ts",
                r"
import {Component} from '@angular/core';

@Component({
  selector: 'test-cmp',
  template: '{{expr}}'
})
export class TestCmp {
  expr = 'string';
}
",
            ),
            (
                "other.ts",
                r"
export const VERSION = 1;
",
            ),
        ],
        errors: &[],
    },
    Case {
        name: "host directives > should check bindings to host directive inputs",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, NgModule, Input} from '@angular/core';

@Directive()
export class HostDir {
  @Input() input: number;
  @Input() otherInput: string;
}

@Directive({
  selector: '[dir]',
  hostDirectives: [{directive: HostDir, inputs: ['input', 'otherInput: alias']}],
  standalone: false,
})
export class Dir {}

@Component({
  selector: 'test',
  template: '<div dir [input]="person.name" [alias]="person.age"></div>',
  standalone: false,
})
export class TestCmp {
  person: {
    name: string;
    age: number;
  };
}

@NgModule({
  declarations: [TestCmp, Dir],
})
export class Module {}
"#,
        )],
        errors: &[("test.ts", (19, 24, 5), "2322 input"), ("test.ts", (19, 46, 5), "2322 alias")],
    },
    Case {
        name: "host directives > should check bindings to host directive outputs",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, NgModule, Output, EventEmitter} from '@angular/core';

@Directive()
export class HostDir {
  @Output() stringEvent = new EventEmitter<string>();
  @Output() numberEvent = new EventEmitter<number>();
}

@Directive({
  selector: '[dir]',
  hostDirectives: [
    {directive: HostDir, outputs: ['stringEvent', 'numberEvent: numberAlias']}
  ],
  standalone: false,
})
export class Dir {}

@Component({
  selector: 'test',
  template: `
    <div
      dir
      (numberAlias)="handleStringEvent($event)"
      (stringEvent)="handleNumberEvent($event)"></div>
  `,
  standalone: false,
})
export class TestCmp {
  handleStringEvent(event: string): void {}
  handleNumberEvent(event: number): void {}
}

@NgModule({
  declarations: [TestCmp, Dir],
})
export class Module {}
"#,
        )],
        errors: &[("test.ts", (24, 40, 6), "2345 $event"), ("test.ts", (25, 40, 6), "2345 $event")],
    },
    Case {
        name: "host directives > should not pick up host directive inputs/outputs that have not been exposed",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, NgModule, Input, Output} from '@angular/core';

@Directive()
export class HostDir {
  @Input() input: number;
  @Output() output: string;
}

@Directive({
  selector: '[dir]',
  hostDirectives: [HostDir],
  standalone: false,
})
export class Dir {}

@Component({
  selector: 'test',
  template: '<div dir [input]="person.name" (output)="handleStringEvent($event)"></div>',
  standalone: false,
})
export class TestCmp {
  person: {
    name: string;
  };
  handleStringEvent(event: string): void {}
}

@NgModule({
  declarations: [TestCmp, Dir],
})
export class Module {}
"#,
        )],
        errors: &[
            ("test.ts", (19, 73, 6), "2345 $event"),
            ("test.ts", (19, 23, 21), r#"NG8002 [input]="person.name""#),
        ],
    },
    Case {
        name: "host directives > should check references to host directives",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, NgModule, Output, EventEmitter} from '@angular/core';

@Directive({
  exportAs: 'hostDir',
})
export class HostDir {}

@Directive({
  selector: '[dir]',
  hostDirectives: [HostDir],
  standalone: false,
})
export class Dir {}

@Component({
  selector: 'test',
  template: '<div dir #hostDir="hostDir">{{ render(hostDir) }}</div>',
  standalone: false,
})
export class TestCmp {
  render(input: string): string { return input; }
}

@NgModule({
  declarations: [TestCmp, Dir],
})
export class Module {}
"#,
        )],
        errors: &[("test.ts", (18, 52, 7), "2345 hostDir")],
    },
    Case {
        name: "host directives > should check bindings to inherited host directive inputs",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, NgModule, Input} from '@angular/core';

@Directive()
export class HostDirParent {
  @Input() input: number;
  @Input() otherInput: string;
}

@Directive()
export class HostDir extends HostDirParent {}

@Directive({
  selector: '[dir]',
  hostDirectives: [{directive: HostDir, inputs: ['input', 'otherInput: alias']}],
  standalone: false,
})
export class Dir {}

@Component({
  selector: 'test',
  template: '<div dir [input]="person.name" [alias]="person.age"></div>',
  standalone: false,
})
export class TestCmp {
  person: {
    name: string;
    age: number;
  };
}

@NgModule({
  declarations: [TestCmp, Dir],
})
export class Module {}
"#,
        )],
        errors: &[("test.ts", (22, 24, 5), "2322 input"), ("test.ts", (22, 46, 5), "2322 alias")],
    },
    Case {
        name: "host directives > should check bindings to inherited host directive outputs",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, NgModule, Output, EventEmitter} from '@angular/core';

@Directive()
export class HostDirParent {
  @Output() stringEvent = new EventEmitter<string>();
  @Output() numberEvent = new EventEmitter<number>();
}

@Directive()
export class HostDir extends HostDirParent {}

@Directive({
  selector: '[dir]',
  hostDirectives: [
    {directive: HostDir, outputs: ['stringEvent', 'numberEvent: numberAlias']}
  ],
  standalone: false,
})
export class Dir {}

@Component({
  selector: 'test',
  template: `
    <div
      dir
      (numberAlias)="handleStringEvent($event)"
      (stringEvent)="handleNumberEvent($event)"></div>
  `,
  standalone: false,
})
export class TestCmp {
  handleStringEvent(event: string): void {}
  handleNumberEvent(event: number): void {}
}

@NgModule({
  declarations: [TestCmp, Dir],
})
export class Module {}
"#,
        )],
        errors: &[("test.ts", (27, 40, 6), "2345 $event"), ("test.ts", (28, 40, 6), "2345 $event")],
    },
    Case {
        name: "host directives > should check bindings to aliased host directive inputs",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, NgModule, Input} from '@angular/core';

@Directive()
export class HostDir {
  @Input('ownInputAlias') input: number;
  @Input('ownOtherInputAlias') otherInput: string;
}

@Directive({
  selector: '[dir]',
  hostDirectives: [{directive: HostDir, inputs: ['ownInputAlias', 'ownOtherInputAlias: customAlias']}],
  standalone: false,
})
export class Dir {}

@Component({
  selector: 'test',
  template: '<div dir [ownInputAlias]="person.name" [customAlias]="person.age"></div>',
  standalone: false,
})
export class TestCmp {
  person: {
    name: string;
    age: number;
  };
}

@NgModule({
  declarations: [TestCmp, Dir],
})
export class Module {}
"#,
        )],
        errors: &[
            ("test.ts", (19, 24, 13), "2322 ownInputAlias"),
            ("test.ts", (19, 54, 11), "2322 customAlias"),
        ],
    },
    Case {
        name: "host directives > should check bindings to aliased host directive outputs",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, NgModule, Output, EventEmitter} from '@angular/core';

@Directive()
export class HostDir {
  @Output('ownStringAlias') stringEvent = new EventEmitter<string>();
  @Output('ownNumberAlias') numberEvent = new EventEmitter<number>();
}

@Directive({
  selector: '[dir]',
  hostDirectives: [
    {directive: HostDir, outputs: ['ownStringAlias', 'ownNumberAlias: customNumberAlias']}
  ],
  standalone: false,
})
export class Dir {}

@Component({
  selector: 'test',
  template: `
    <div
      dir
      (customNumberAlias)="handleStringEvent($event)"
      (ownStringAlias)="handleNumberEvent($event)"></div>
  `,
  standalone: false,
})
export class TestCmp {
  handleStringEvent(event: string): void {}
  handleNumberEvent(event: number): void {}
}

@NgModule({
  declarations: [TestCmp, Dir],
})
export class Module {}
"#,
        )],
        errors: &[("test.ts", (24, 46, 6), "2345 $event"), ("test.ts", (25, 43, 6), "2345 $event")],
    },
    Case {
        name: "host directives > should check bindings to inherited host directive inputs 2",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, NgModule, Input} from '@angular/core';

@Directive()
export class HostDir {
  @Input() input: number;
  @Input() otherInput: string;
}

@Directive({
  hostDirectives: [{directive: HostDir, inputs: ['input', 'otherInput: alias']}],
  standalone: false,
})
export class Parent {}

@Directive({
  selector: '[dir]',
  standalone: false,
})
export class Dir extends Parent {}

@Component({
  selector: 'test',
  template: '<div dir [input]="person.name" [alias]="person.age"></div>',
  standalone: false,
})
export class TestCmp {
  person: {
    name: string;
    age: number;
  };
}

@NgModule({
  declarations: [TestCmp, Dir],
})
export class Module {}
"#,
        )],
        errors: &[("test.ts", (24, 24, 5), "2322 input"), ("test.ts", (24, 46, 5), "2322 alias")],
    },
    Case {
        name: "host directives > should check bindings to inherited host directive outputs 2",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, NgModule, Output, EventEmitter} from '@angular/core';

@Directive()
export class HostDir {
  @Output() stringEvent = new EventEmitter<string>();
  @Output() numberEvent = new EventEmitter<number>();
}

@Directive({
  hostDirectives: [
    {directive: HostDir, outputs: ['stringEvent', 'numberEvent: numberAlias']}
  ],
  standalone: false,
})
export class Parent {}

@Directive({
  selector: '[dir]',
  standalone: false,
})
export class Dir extends Parent {}

@Component({
  selector: 'test',
  template: `
    <div
      dir
      (numberAlias)="handleStringEvent($event)"
      (stringEvent)="handleNumberEvent($event)"></div>
  `,
  standalone: false,
})
export class TestCmp {
  handleStringEvent(event: string): void {}
  handleNumberEvent(event: number): void {}
}

@NgModule({
  declarations: [TestCmp, Dir],
})
export class Module {}
"#,
        )],
        errors: &[("test.ts", (29, 40, 6), "2345 $event"), ("test.ts", (30, 40, 6), "2345 $event")],
    },
    Case {
        name: "host directives > generic host directive used by hosts that expose different inputs > should infer the type when the host exposing fewer inputs comes first",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, input, output} from '@angular/core';

interface Named {
  name: string;
}

@Directive()
export class Items<T> {
  readonly items = input<T[]>();
  readonly selected = input<T>();
  readonly picked = output<T>();
}

@Component({
  selector: 'output-only',
  template: '',
  hostDirectives: [{directive: Items, outputs: ['picked']}],
})
export class OutputOnly {}

@Component({
  selector: 'with-items',
  template: '',
  hostDirectives: [{directive: Items, inputs: ['items'], outputs: ['picked']}],
})
export class WithItems {}

@Component({
  template: `<output-only (picked)="noop()" /><with-items [items]="users" (picked)="takesString($event)" />`,
  imports: [OutputOnly, WithItems],
})
export class App {
  users: Named[] = [];
  noop() {}
  takesString(value: string) {}
}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "host directives > generic host directive used by hosts that expose different inputs > should infer the type when the host exposing more inputs comes first",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, input, output} from '@angular/core';

interface Named {
  name: string;
}

@Directive()
export class Items<T> {
  readonly items = input<T[]>();
  readonly selected = input<T>();
  readonly picked = output<T>();
}

@Component({
  selector: 'output-only',
  template: '',
  hostDirectives: [{directive: Items, outputs: ['picked']}],
})
export class OutputOnly {}

@Component({
  selector: 'with-items',
  template: '',
  hostDirectives: [{directive: Items, inputs: ['items'], outputs: ['picked']}],
})
export class WithItems {}

@Component({
  template: `<with-items [items]="users" (picked)="takesString($event)" /><output-only (picked)="noop()" />`,
  imports: [OutputOnly, WithItems],
})
export class App {
  users: Named[] = [];
  noop() {}
  takesString(value: string) {}
}
"#,
        )],
        errors: &[("test.ts", (30, 64, 6), "2345 $event")],
    },
    Case {
        name: "host directives > generic host directive used by hosts that expose different inputs > should infer the type when the directive needs an inline type constructor",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, input, output} from '@angular/core';

interface Named {
  name: string;
}

@Directive()
export class Items<T extends Named> {
  readonly items = input<T[]>();
  readonly selected = input<T>();
  readonly picked = output<T>();
}

@Component({
  selector: 'output-only',
  template: '',
  hostDirectives: [{directive: Items, outputs: ['picked']}],
})
export class OutputOnly {}

@Component({
  selector: 'with-items',
  template: '',
  hostDirectives: [{directive: Items, inputs: ['items'], outputs: ['picked']}],
})
export class WithItems {}

@Component({
  template: `<output-only (picked)="noop()" /><with-items [items]="users" (picked)="takesString($event)" />`,
  imports: [OutputOnly, WithItems],
})
export class App {
  users: Named[] = [];
  noop() {}
  takesString(value: string) {}
}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "host directives > generic host directive used by hosts that expose different inputs > should infer the type across files when the host exposing fewer inputs comes first",
        options: STRICT,
        files: &[
            (
                "items.ts",
                r"
import {Component, Directive, input, output} from '@angular/core';

@Directive()
export class Items<T> {
  readonly items = input<T[]>();
  readonly selected = input<T>();
  readonly picked = output<T>();
}

@Component({
  selector: 'output-only',
  template: '',
  hostDirectives: [{directive: Items, outputs: ['picked']}],
})
export class OutputOnly {}

@Component({
  selector: 'with-items',
  template: '',
  hostDirectives: [{directive: Items, inputs: ['items'], outputs: ['picked']}],
})
export class WithItems {}
",
            ),
            (
                "test.ts",
                r#"
import {Component} from '@angular/core';
import {OutputOnly, WithItems} from './items';

@Component({
  template: `<output-only (picked)="noop()" /><with-items [items]="users" (picked)="takesString($event)" />`,
  imports: [OutputOnly, WithItems],
})
export class App {
  users: {name: string}[] = [];
  noop() {}
  takesString(value: string) {}
}
"#,
            ),
        ],
        errors: &[],
    },
    Case {
        name: "deferred blocks > should check bindings inside deferred blocks",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    @defer {
      {{does_not_exist_main}}
    } @placeholder {
      {{does_not_exist_placeholder}}
    } @loading {
      {{does_not_exist_loading}}
    } @error {
      {{does_not_exist_error}}
    }
  `,
})
export class Main {}
",
        )],
        errors: &[
            ("test.ts", (7, 9, 19), "2339 does_not_exist_main"),
            ("test.ts", (9, 9, 26), "2339 does_not_exist_placeholder"),
            ("test.ts", (11, 9, 22), "2339 does_not_exist_loading"),
            ("test.ts", (13, 9, 20), "2339 does_not_exist_error"),
        ],
    },
    Case {
        name: "deferred blocks > should check `when` trigger expression",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    @defer (when isVisible() || does_not_exist) {Hello}
  `,
})
export class Main {
  isVisible() {
    return true;
  }
}
",
        )],
        errors: &[("test.ts", (6, 33, 14), "2339 does_not_exist")],
    },
    Case {
        name: "deferred blocks > should check `prefetch when` trigger expression",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    @defer (on idle; prefetch when isVisible() || does_not_exist) {Hello}
  `,
})
export class Main {
  isVisible() {
    return true;
  }
}
",
        )],
        errors: &[("test.ts", (6, 51, 14), "2339 does_not_exist")],
    },
    Case {
        name: "deferred blocks > should check `hydrate when` trigger expression",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    @defer (on idle; hydrate when isVisible() || does_not_exist) {Hello}
  `,
})
export class Main {
  isVisible() {
    return true;
  }
}
",
        )],
        errors: &[("test.ts", (6, 50, 14), "2339 does_not_exist")],
    },
    Case {
        name: "deferred blocks > should check that functions are invoked in `when` trigger",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component, signal} from '@angular/core';

@Component({
  template: `@defer (when flag) {Hello}`,
})
export class Main {
  flag = signal(false);
}
",
        )],
        errors: &[("test.ts", (5, 27, 4), "2774 flag")],
    },
    Case {
        name: "deferred blocks > should check that functions are invoked in `prefetch when` trigger",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component, signal} from '@angular/core';

@Component({
  template: `@defer (on idle; prefetch when flag) {Hello}`,
})
export class Main {
  flag = signal(false);
}
",
        )],
        errors: &[("test.ts", (5, 45, 4), "2774 flag")],
    },
    Case {
        name: "deferred blocks > should check that functions are invoked in `hydrate when` trigger",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component, signal} from '@angular/core';

@Component({
  template: `@defer (hydrate when flag) {Hello}`,
})
export class Main {
  flag = signal(false);
}
",
        )],
        errors: &[("test.ts", (5, 35, 4), "2774 flag")],
    },
    Case {
        name: "deferred blocks > should report if a deferred trigger reference does not exist",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    @defer (on viewport(does_not_exist)) {Hello}
  `,
})
export class Main {}
",
        )],
        errors: &[("test.ts", (6, 13, 27), "NG8010 on viewport(does_not_exist)")],
    },
    Case {
        name: "deferred blocks > should report if a deferred trigger reference is in a different embedded view",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    @defer (on viewport(trigger)) {Hello}

    <ng-template>
      <button #trigger></button>
    </ng-template>
  `,
})
export class Main {}
",
        )],
        errors: &[("test.ts", (6, 13, 20), "NG8010 on viewport(trigger)")],
    },
    Case {
        name: "deferred blocks > should check the options of the `viewport` trigger",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    @defer (on viewport({trigger: target, rootMargin: '10px', scrollMargin: '20px', doesNotExist: true})) {
      Content
    }

    <div #target></div>
  `,
})
export class Main {}
",
        )],
        errors: &[("test.ts", (6, 85, 12), "2353 doesNotExist")],
    },
    Case {
        name: "conditional blocks > should check bindings inside if blocks",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    @if (expr) {
      {{does_not_exist_main}}
    } @else if (expr1) {
      {{does_not_exist_one}}
    } @else if (expr2) {
      {{does_not_exist_two}}
    } @else {
      {{does_not_exist_else}}
    }
  `,
})
export class Main {
  expr = false;
  expr1 = false;
  expr2 = false;
}
",
        )],
        errors: &[
            ("test.ts", (7, 9, 19), "2339 does_not_exist_main"),
            ("test.ts", (9, 9, 18), "2339 does_not_exist_one"),
            ("test.ts", (11, 9, 18), "2339 does_not_exist_two"),
            ("test.ts", (13, 9, 19), "2339 does_not_exist_else"),
        ],
    },
    Case {
        name: "conditional blocks > should check bindings of if block expressions",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    @if (does_not_exist_main) {
      main
    } @else if (does_not_exist_one) {
      one
    } @else if (does_not_exist_two) {
      two
    }
  `,
})
export class Main {}
",
        )],
        errors: &[
            ("test.ts", (6, 10, 19), "2339 does_not_exist_main"),
            ("test.ts", (8, 17, 18), "2339 does_not_exist_one"),
            ("test.ts", (10, 17, 18), "2339 does_not_exist_two"),
        ],
    },
    Case {
        name: "conditional blocks > should check aliased if block expression",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `@if (value === 1; as alias) {
    {{acceptsNumber(alias)}}
  }`,
})
export class Main {
  value = 1;

  acceptsNumber(value: number) {
    return value;
  }
}
",
        )],
        errors: &[("test.ts", (6, 21, 5), "2345 alias")],
    },
    Case {
        name: "conditional blocks > should narrow the type of the if alias",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `@if (value; as alias) {
    {{acceptsNumber(alias)}}
  }`,
})
export class Main {
  value: 'one' | 0 = 0;

  acceptsNumber(value: number) {
    return value;
  }
}
",
        )],
        errors: &[("test.ts", (6, 21, 5), "2345 alias")],
    },
    Case {
        name: "conditional blocks > should narrow the type of the if alias used in a listener",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';

@Component({
  template: `@if (value; as alias) {
    <button (click)="acceptsNumber(alias)"></button>
  }`,
})
export class Main {
  value: 'one' | 0 = 0;

  acceptsNumber(value: number) {
    return value;
  }
}
"#,
        )],
        errors: &[("test.ts", (6, 36, 5), "2345 alias")],
    },
    Case {
        name: "conditional blocks > should narrow types inside the expression, even if aliased",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';
@Component({
  template: `@if (value; as alias) {
    {{ value.length }}
  }`,
})
export class Main {
  value!: string|undefined;
}
",
        )],
        errors: &[],
    },
    Case {
        name: "conditional blocks > should narrow signal reads when aliased",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';
@Component({
  template: `@if (value(); as alias) {
    {{ alias.length }}
  }`,
})
export class Main {
  value!: () => string|undefined;
}
",
        )],
        errors: &[],
    },
    Case {
        name: "conditional blocks > should not expose the aliased expression outside of the current block",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    @if (value === 0; as alias) {
      main block
    } @else {
      {{alias}}
    }
  `,
})
export class Main {
  value = 1;
}
",
        )],
        errors: &[("test.ts", (9, 9, 5), "2339 alias")],
    },
    Case {
        name: "conditional blocks > should expose alias to nested if blocks",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    @if (value === 1; as alias) {
      @if (alias) {
        {{acceptsNumber(alias)}}
      }
    }
  `,
})
export class Main {
  value = 1;

  acceptsNumber(value: number) {
    return value;
  }
}
",
        )],
        errors: &[("test.ts", (8, 25, 5), "2345 alias")],
    },
    Case {
        name: "conditional blocks > should narrow the type inside if blocks",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    @if (expr === 1) {
      main block
    } @else {
      {{acceptsNumber(expr)}}
    }
  `,
})
export class Main {
  expr: 'hello' | 1 = 'hello';

  acceptsNumber(value: number) {
    return value;
  }
}
",
        )],
        errors: &[("test.ts", (9, 23, 4), "2345 expr")],
    },
    Case {
        name: "conditional blocks > should narrow the type in listeners inside if blocks",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';

@Component({
  template: `
    @if (expr === 'hello') {
      <button (click)="acceptsNumber(expr)"></button>
    }
  `,
})
export class Main {
  expr: 'hello' | 1 = 'hello';

  acceptsNumber(value: number) {
    return value;
  }
}
"#,
        )],
        errors: &[("test.ts", (7, 38, 4), "2345 expr")],
    },
    Case {
        name: "conditional blocks > should narrow the type in listeners inside else if blocks",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';

@Component({
  template: `
    @if (expr === 1) {
      One
    } @else if (expr === 'hello') {
      <button (click)="acceptsNumber(expr)"></button>
    }
  `,
})
export class Main {
  expr: 'hello' | 1 | 2 = 'hello';

  acceptsNumber(value: number) {
    return value;
  }
}
"#,
        )],
        errors: &[("test.ts", (9, 38, 4), "2345 expr")],
    },
    Case {
        name: "conditional blocks > should narrow the type in listeners inside else blocks",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';

@Component({
  template: `
    @if (expr === 1) {
      One
    } @else if (expr === 2) {
      Two
    } @else {
      <button (click)="acceptsNumber(expr)"></button>
    }
  `,
})
export class Main {
  expr: 'hello' | 1 | 2 = 'hello';

  acceptsNumber(value: number) {
    return value;
  }
}
"#,
        )],
        errors: &[("test.ts", (11, 38, 4), "2345 expr")],
    },
    Case {
        name: "conditional blocks > should produce a single diagnostic for an invalid expression of an if block containing a event listener",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';

@Component({
  template: `
    @if (does_not_exist) {
      <button (click)="test()"></button>
    }
  `,
 })
export class Main {
  test() {}
}
"#,
        )],
        errors: &[("test.ts", (6, 10, 14), "2339 does_not_exist")],
    },
    Case {
        name: "conditional blocks > should check bindings inside switch blocks",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    @switch (expr) {
      @case (1) {
        {{does_not_exist_one}}
      }
      @case (2) {
        {{does_not_exist_two}}
      }
      @default {
        {{does_not_exist_default}}
      }
    }
  `,
})
export class Main {
  expr: any;
}
",
        )],
        errors: &[
            ("test.ts", (8, 11, 18), "2339 does_not_exist_one"),
            ("test.ts", (11, 11, 18), "2339 does_not_exist_two"),
            ("test.ts", (14, 11, 22), "2339 does_not_exist_default"),
        ],
    },
    Case {
        name: "conditional blocks > should check expressions of switch blocks",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    @switch (does_not_exist_main) {
      @case (does_not_exist_case) {
        One
      }
    }
  `,
})
export class Main {}
",
        )],
        errors: &[
            ("test.ts", (6, 14, 19), "2339 does_not_exist_main"),
            ("test.ts", (7, 14, 19), "2339 does_not_exist_case"),
        ],
    },
    Case {
        name: "conditional blocks > should only produce one diagnostic if the switch expression has an error",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    @switch (does_not_exist_main) {
      @case (1) {
        One
      }

      @case (2) {
        Two
      }
    }
  `,
})
export class Main {}
",
        )],
        errors: &[("test.ts", (6, 14, 19), "2339 does_not_exist_main")],
    },
    Case {
        name: "conditional blocks > should only produce one diagnostic if the case expression has an error and it contains an event listener",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';

@Component({
  template: `
    @switch (value) {
      @case (does_not_exist) {
        <button (click)="test()"></button>
      }

      @default {
        <button (click)="test()"></button>
      }
    }
  `,
})
export class Main {
  value = 'zero';
  test() {}
}
"#,
        )],
        errors: &[("test.ts", (7, 14, 14), "2339 does_not_exist")],
    },
    Case {
        name: "conditional blocks > should check a switch block that only has a default case",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    @switch (expr) {
      @default {
        {{acceptsNumber(expr)}}
      }
    }
  `,
})
export class Main {
  expr: 'hello' | 1 = 'hello';

  acceptsNumber(value: number) {
    return value;
  }
}
",
        )],
        errors: &[("test.ts", (8, 25, 4), "2345 expr")],
    },
    Case {
        name: "conditional blocks > should narrow the type inside switch cases",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    @switch (expr) {
      @case (1) {
        One
      }
      @default {
        {{acceptsNumber(expr)}}
      }
    }
  `,
})
export class Main {
  expr: 'hello' | 1 = 'hello';

  acceptsNumber(value: number) {
    return value;
  }
}
",
        )],
        errors: &[("test.ts", (11, 25, 4), "2345 expr")],
    },
    Case {
        name: "conditional blocks > should narrow the switch type based on a field",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

export interface Base {
  type: 'foo' | 'bar'
}

export interface Foo extends Base {
  type: 'foo';
  foo: string;
}

export interface Bar extends Base {
  type: 'bar';
  bar: number;
}

@Component({
  template: `
    @switch (value.type) {
      @case ('foo') {
        {{ acceptsNumber(value.foo) }}
      }
    }
  `,
})
export class Main {
  value: Foo | Bar = { type: 'foo', foo: 'foo' };

  acceptsNumber(value: number) {
    return value;
  }
}
",
        )],
        errors: &[("test.ts", (22, 32, 3), "2345 foo")],
    },
    Case {
        name: "conditional blocks > should produce a diagnostic if @switch and @case have different types",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    @switch (expr) {
      @case (1) {
        {{expr}}
      }
    }
  `,
})
export class Main {
  expr = true;
}
",
        )],
        errors: &[("test.ts", (7, 14, 1), "2678 1")],
    },
    Case {
        name: "conditional blocks > should narrow the type in listener inside switch cases with expressions",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';
@Component({
  template: `
    @switch (expr) {
      @case ('hello') {
        <button (click)="acceptsNumber(expr)"></button>
      }
    }
  `,
})
export class Main {
  expr: 'hello' | 1 = 'hello';
  acceptsNumber(value: number) {
    return value;
  }
}
"#,
        )],
        errors: &[("test.ts", (7, 40, 4), "2345 expr")],
    },
    Case {
        name: "conditional blocks > should narrow the type in listener inside switch default case",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';
@Component({
  template: `
    @switch (expr) {
      @case (1) {
        One
      }
      @case (2) {
        Two
      }
      @default {
        <button (click)="acceptsNumber(expr)"></button>
      }
    }
  `,
})
export class Main {
  expr: 1 | 2 | 'hello' = 'hello';
  acceptsNumber(value: number) {
    return value;
  }
}
"#,
        )],
        errors: &[("test.ts", (13, 40, 4), "2345 expr")],
    },
    Case {
        name: "conditional blocks > should narrow the type of the `@else if` alias",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    @if (typeof value === 'number') {
      {{acceptsNumber(value)}}
    } @else if (typeof value === 'string'; as alias) {
      {{acceptsNumber(alias)}}
    }
  `,
})
export class Main {
  value: string | number;

  acceptsNumber(value: number) {
    return value;
  }
}
",
        )],
        errors: &[("test.ts", (9, 23, 5), "2345 alias")],
    },
    Case {
        name: "conditional blocks > should handle same alias name for `@if` and `@else if`",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    @if (value; as alias) {
      {{acceptsNumber(value)}}
    } @else if (value; as alias) {
      {{acceptsBoolean(alias)}}
    }
  `,
})
export class Main {
  value: boolean | string;

  acceptsNumber(value: number) {
    return value;
  }

  acceptsBoolean(value: boolean) {
    return value;
  }
}
",
        )],
        errors: &[("test.ts", (7, 23, 5), "2345 value"), ("test.ts", (9, 24, 5), "2345 alias")],
    },
    Case {
        name: "for loop blocks > should check bindings inside of for loop blocks",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    @for (item of items; track item) {
      {{does_not_exist_main}}
    } @empty {
      {{does_not_exist_empty}}
    }
  `,
})
export class Main {
  items = [];
}
",
        )],
        errors: &[
            ("test.ts", (7, 9, 19), "2339 does_not_exist_main"),
            ("test.ts", (9, 9, 20), "2339 does_not_exist_empty"),
        ],
    },
    Case {
        name: "for loop blocks > should check the expression of a for loop block",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: '@for (item of does_not_exist; track item) {hello}',
})
export class Main {}
",
        )],
        errors: &[("test.ts", (5, 28, 14), "2339 does_not_exist")],
    },
    Case {
        name: "for loop blocks > should check the type of the item of a for loop block",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: '@for (item of items; track item) { {{acceptsString(item)}} }',
})
export class Main {
  items = [1, 2, 3];

  acceptsString(value: string) {
    return value;
  }
}
",
        )],
        errors: &[("test.ts", (5, 65, 4), "2345 item")],
    },
    Case {
        name: "for loop blocks > should check the type of implicit variables for loop block",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    @for (item of items; track item) {
      {{acceptsString($index)}}
      {{acceptsString($first)}}
      {{acceptsString($last)}}
      {{acceptsString($even)}}
      {{acceptsString($odd)}}
      {{acceptsString($count)}}
    }
  `,
})
export class Main {
  items = [];

  acceptsString(value: string) {
    return value;
  }
}
",
        )],
        errors: &[
            ("test.ts", (7, 23, 6), "2345 $index"),
            ("test.ts", (8, 23, 6), "2345 $first"),
            ("test.ts", (9, 23, 5), "2345 $last"),
            ("test.ts", (10, 23, 5), "2345 $even"),
            ("test.ts", (11, 23, 4), "2345 $odd"),
            ("test.ts", (12, 23, 6), "2345 $count"),
        ],
    },
    Case {
        name: "for loop blocks > should check the type of aliased implicit variables for loop block",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    @for (item of items; track item; let i = $index, f = $first, l = $last, e = $even, o = $odd, c = $count) {
      {{acceptsString(i)}}
      {{acceptsString(f)}}
      {{acceptsString(l)}}
      {{acceptsString(e)}}
      {{acceptsString(o)}}
      {{acceptsString(c)}}
    }
  `,
})
export class Main {
  items = [];

  acceptsString(value: string) {
    return value;
  }
}
",
        )],
        errors: &[
            ("test.ts", (7, 23, 1), "2345 i"),
            ("test.ts", (8, 23, 1), "2345 f"),
            ("test.ts", (9, 23, 1), "2345 l"),
            ("test.ts", (10, 23, 1), "2345 e"),
            ("test.ts", (11, 23, 1), "2345 o"),
            ("test.ts", (12, 23, 1), "2345 c"),
        ],
    },
    Case {
        name: "for loop blocks > should not expose variables from the main block to the empty block",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    @for (item of items; track item) {
      Hello
    } @empty {
      {{item}} {{$index}}
    }
  `,
})
export class Main {
  items = [];
}
",
        )],
        errors: &[("test.ts", (9, 9, 4), "2551 item"), ("test.ts", (9, 18, 6), "2339 $index")],
    },
    Case {
        name: "for loop blocks > should continue exposing implicit loop variables under their old names when they are aliased",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: '@for (item of items; track item; let alias = $index) { {{acceptsString($index)}} }',
})
export class Main {
  items = [];
  acceptsString(str: string) {}
}
",
        )],
        errors: &[("test.ts", (5, 85, 6), "2345 $index")],
    },
    Case {
        name: "for loop blocks > should allow writes to signal-based template variables in two-way bindings",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, Input, Output, EventEmitter, signal} from '@angular/core';

@Directive({selector: '[twoWayDir]'})
export class TwoWayDir {
  @Input() value: number = 0;
  @Output() valueChange: EventEmitter<number> = new EventEmitter();
}

@Component({
  template: `
    @for (current of signals; track current) {
      <button twoWayDir [(value)]="current"></button>
    }
  `,
  imports: [TwoWayDir]
})
export class Main {
  signals = [signal(1)];
}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "for loop blocks > should check the track expression of a for loop block",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: '@for (item of items; track does_not_exist) {}',
})
export class Main {
  items = [];
}
",
        )],
        errors: &[("test.ts", (5, 41, 14), "2339 does_not_exist")],
    },
    Case {
        name: "for loop blocks > should check the item in the tracking expression",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: '@for (item of items; track trackingFn(item)) {}',
})
export class Main {
  items = [1, 2, 3];

  trackingFn(value: string) {
    return value;
  }
}
",
        )],
        errors: &[("test.ts", (5, 52, 4), "2345 item")],
    },
    Case {
        name: "for loop blocks > should check $index in the tracking expression",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: '@for (item of items; track trackingFn($index)) {}',
})
export class Main {
  items = [];

  trackingFn(value: string) {
    return value;
  }
}
",
        )],
        errors: &[("test.ts", (5, 52, 6), "2345 $index")],
    },
    Case {
        name: "for loop blocks > should check an aliased $index in the tracking expression",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: '@for (item of items; let i = $index; track trackingFn(i)) {}',
})
export class Main {
  items = [];

  trackingFn(value: string) {
    return value;
  }
}
",
        )],
        errors: &[("test.ts", (5, 68, 1), "2345 i")],
    },
    Case {
        name: "for loop blocks > should not allow usages of loop context variables inside the tracking expression",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import { Component } from '@angular/core';

@Component({
  selector: 'test-cmp',
  template: '@for (item of items; track $index + $count) {}',
})
export class TestCmp {
  items = [];
}
",
        )],
        errors: &[("test.ts", (6, 50, 6), "NG8009 $count")],
    },
    Case {
        name: "for loop blocks > should not allow usages of aliased loop context variables inside the tracking expression",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import { Component } from '@angular/core';

@Component({
  selector: 'test-cmp',
  template: '@for (item of items; let c = $count; track $index + c) {}',
})
export class TestCmp {
  items = [];
}
",
        )],
        errors: &[("test.ts", (6, 66, 1), "NG8009 c")],
    },
    Case {
        name: "for loop blocks > should not allow usages of local references within the same template inside the tracking expression",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import { Component } from '@angular/core';

@Component({
  selector: 'test-cmp',
  template: `
    <input #ref/>
    @for (item of items; track $index + ref.value) {}
  `,
})
export class TestCmp {
  items = [];
}
",
        )],
        errors: &[("test.ts", (8, 41, 3), "NG8009 ref")],
    },
    Case {
        name: "for loop blocks > should not allow usages of local references outside of the template in the tracking expression",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import { Component } from '@angular/core';

@Component({
  selector: 'test-cmp',
  template: `
    <input #ref/>

    <ng-template>
      @for (item of items; track $index + ref.value) {}
    </ng-template>
  `,
})
export class TestCmp {
  items = [];
}
",
        )],
        errors: &[("test.ts", (10, 43, 3), "NG8009 ref")],
    },
    Case {
        name: "for loop blocks > should not allow usages of parent template variables inside the tracking expression",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import { Component } from '@angular/core';

@Component({
  selector: 'test-cmp',
  template: `
    <ng-template let-foo>
      @for (item of items; track $index + foo.value) {}
    </ng-template>
  `,
})
export class TestCmp {
  items: {value: number}[] = [];
}
",
        )],
        errors: &[("test.ts", (8, 43, 3), "NG8009 foo")],
    },
    Case {
        name: "for loop blocks > should not allow usages of parent loop variables inside the tracking expression",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import { Component } from '@angular/core';

@Component({
  selector: 'test-cmp',
  template: `
    @for (parent of items; track $index) {
      @for (item of parent.items; track parent) {}
    }
  `,
})
export class TestCmp {
  items: {items: any[]}[] = [];
}
",
        )],
        errors: &[("test.ts", (8, 41, 6), "NG8009 parent")],
    },
    Case {
        name: "for loop blocks > should not allow usages of aliased `if` block variables inside the tracking expression",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import { Component } from '@angular/core';

@Component({
  selector: 'test-cmp',
  template: `
    @if (expr; as alias) {
      @for (item of items; track $index + alias) {}
    }
  `,
})
export class TestCmp {
  expr = 1;
  items = [];
}
",
        )],
        errors: &[("test.ts", (8, 43, 5), "NG8009 alias")],
    },
    Case {
        name: "for loop blocks > should not allow usages of pipes inside the tracking expression",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import { Component, Pipe } from '@angular/core';

@Pipe({name: 'test'})
export class TestPipe {
  transform(value: any) {
    return value;
  }
}

@Component({
  selector: 'test-cmp',
  imports: [TestPipe],
  template: '@for (item of items; track item | test) {}',
})
export class TestCmp {
  items = [];
}
",
        )],
        errors: &[("test.ts", (14, 35, 5), "NG5002 track")],
    },
    Case {
        name: "for loop blocks > should allow nullable values in loop expression",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component, Pipe} from '@angular/core';

@Pipe({name: 'fakeAsync'})
export class FakeAsyncPipe {
  transform<T>(value: Iterable<T>): Iterable<T> | null | undefined {
    return null;
  }
}

@Component({
  template: `
    @for (item of items | fakeAsync; track item) {
      {{item}}
    }
  `,
  imports: [FakeAsyncPipe]
})
export class Main {
  items = [];
}
",
        )],
        errors: &[],
    },
    Case {
        name: "for loop blocks > should enforce that the loop expression is iterable",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    @for (item of items; track item) {
      {{item}}
    }
  `,
})
export class Main {
  items = 123;
}
",
        )],
        errors: &[("test.ts", (6, 19, 5), "2488 items")],
    },
    Case {
        name: "for loop blocks > should report diagnostics within sub-expressions of compound @for loop expressions",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    @for (item of items && does_not_exist; track item) {
      {{item}}
    }
  `,
})
export class Main {
  items = [1, 2, 3];
}
",
        )],
        errors: &[("test.ts", (6, 28, 14), "2339 does_not_exist")],
    },
    Case {
        name: "for loop blocks > should report diagnostics on invalid arguments in compound @for loop expressions",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    @for (item of items && items.slice('not_a_number'); track item) {
      {{item}}
    }
  `,
})
export class Main {
  items = [1, 2, 3];
}
",
        )],
        errors: &[("test.ts", (6, 40, 14), "2345 'not_a_number'")],
    },
    Case {
        name: "for loop blocks > should report diagnostics on ternary expressions in @for loop expressions",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    @for (item of condition ? not_found : items; track item) {
      {{item}}
    }
  `,
})
export class Main {
  condition = true;
  items = [1, 2, 3];
}
",
        )],
        errors: &[("test.ts", (6, 31, 9), "2339 not_found")],
    },
    Case {
        name: "for loop blocks > should report diagnostics on nested property reads in @for loop expressions",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    @for (item of nested.does_not_exist; track item) {
      {{item}}
    }
  `,
})
export class Main {
  nested = {a: 1};
}
",
        )],
        errors: &[("test.ts", (6, 26, 14), "2339 does_not_exist")],
    },
    Case {
        name: "for loop blocks > should report diagnostics when calling functions with invalid arguments in @for loop expressions",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    @for (item of getItems('invalid'); track item) {
      {{item}}
    }
  `,
})
export class Main {
  getItems(count: number): string[] {
    return [];
  }
}
",
        )],
        errors: &[("test.ts", (6, 28, 9), "2345 'invalid'")],
    },
    Case {
        name: "for loop blocks > should report diagnostics when iterating over an un-narrowed async pipe result with empty array fallback",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component, Pipe} from '@angular/core';

interface Subscribable<T> {
  subscribe(observer: any): any;
}

@Pipe({name: 'async'})
export class AsyncPipe {
  transform<T>(value: Subscribable<T> | Promise<T> | null | undefined): T | null {
    return null;
  }
}

@Component({
  template: `
    @for (a of (x | async) || []; track a) {
      {{a}}
    }
  `,
  imports: [AsyncPipe],
})
export class Main {
  x: any;
}
",
        )],
        errors: &[("test.ts", (17, 16, 17), "2488 (x | async) || []")],
    },
    Case {
        name: "for loop blocks > should not report diagnostics when iterating over a typed async pipe result with empty array fallback",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component, Pipe} from '@angular/core';

interface Subscribable<T> {
  subscribe(observer: any): any;
}

@Pipe({name: 'async'})
export class AsyncPipe {
  transform<T>(value: Subscribable<T> | Promise<T> | null | undefined): T | null {
    return null;
  }
}

@Component({
  template: `
    @for (a of (x | async) || []; track a) {
      {{a}}
    }
  `,
  imports: [AsyncPipe],
})
export class Main {
  x!: Subscribable<number[]>;
}
",
        )],
        errors: &[],
    },
    Case {
        name: "for loop blocks > should check for loop variables with the same name as built-in globals",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, Input} from '@angular/core';

@Directive({
  selector: '[dir]'
})
export class Dir {
  @Input('dir') value!: string;
}

@Component({
  imports: [Dir],
  template: `
    @for (document of documents; track document) {
      <button [dir]="document" (click)="$event.stopPropagation()"></button>
    }
  `,
})
export class Main {
  documents = [1, 2, 3];
}
"#,
        )],
        errors: &[("test.ts", (15, 16, 3), "2322 dir")],
    },
    Case {
        name: "for loop blocks > should type check a @for loop without a `track` expression",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    @for (item of items) {
      {{does_not_exist}}
    }
  `,
})
export class Main {
  items = [];
}
",
        )],
        errors: &[
            ("test.ts", (7, 9, 14), "2339 does_not_exist"),
            ("test.ts", (6, 5, 22), "NG5002 @for (item of items) {"),
        ],
    },
    Case {
        name: "control flow content projection diagnostics > should report when an @if block prevents an element from being projected",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';

@Component({
  selector: 'comp',
  template: '<ng-content/> <ng-content select="bar, [foo]"/>',
})
export class Comp {}

@Component({
  imports: [Comp],
  template: `
    <comp>
      @if (true) {
        <div foo></div>
        breaks projection
      }
    </comp>
  `,
})
export class TestCmp {}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "control flow content projection diagnostics > should suggest ngProjectAs in the error message for targeted slots",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';

@Component({
  selector: 'comp',
  template: '<ng-content select="[foo]"/> <ng-content/>',
})
export class Comp {}

@Component({
  imports: [Comp],
  template: `
    <comp>
      @if (true) {
        <div foo></div>
        <span>other content</span>
      }
    </comp>
  `,
})
export class TestCmp {}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "control flow content projection diagnostics > should report when an @if block prevents a template from being projected",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';

@Component({
  selector: 'comp',
  template: '<ng-content/> <ng-content select="bar, [foo]"/>',
})
export class Comp {}

@Component({
  imports: [Comp],
  template: `
    <comp>
      @if (true) {
        <ng-template foo></ng-template>
        breaks projection
      }
    </comp>
  `,
})
export class TestCmp {}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "control flow content projection diagnostics > should report when an @else block prevents content projection",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';

@Component({
  selector: 'comp',
  template: '<ng-content select="[foo]"/> <ng-content select="[bar]"/>',
})
export class Comp {}

@Component({
  imports: [Comp],
  template: `
    <comp>
      @if (expr) {
        <div foo></div>
      } @else {
        <div bar></div>
        breaks projection
      }
    </comp>
  `,
})
export class TestCmp {
  expr = 0;
}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "control flow content projection diagnostics > should report when an @else if block prevents content projection",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';

@Component({
  selector: 'comp',
  template: '<ng-content select="[foo]"/> <ng-content select="[bar]"/> <ng-content select="[baz]"/>',
})
export class Comp {}

@Component({
  imports: [Comp],
  template: `
    <comp>
      @if (expr === 1) {
        <div foo></div>
      } @else if (expr === 2) {
        <div bar></div>
        breaks projection
      } @else {
        <div baz></div>
      }
    </comp>
  `,
})
export class TestCmp {
  expr = 0;
}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "control flow content projection diagnostics > should report when an @for block prevents content from being projected",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';

@Component({
  selector: 'comp',
  template: '<ng-content/> <ng-content select="bar, [foo]"/>',
})
export class Comp {}

@Component({
  imports: [Comp],
  template: `
    <comp>
      @for (i of [1, 2, 3]; track i) {
        <div foo></div>
        breaks projection
      }
    </comp>
  `,
})
export class TestCmp {}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "control flow content projection diagnostics > should report when an @empty block prevents content from being projected",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';

@Component({
  selector: 'comp',
  template: '<ng-content/> <ng-content select="bar, [foo]"/>',
})
export class Comp {}

@Component({
  imports: [Comp],
  template: `
    <comp>
      @for (i of [1, 2, 3]; track i) {

      } @empty {
        <div foo></div>
        breaks projection
      }
    </comp>
  `,
})
export class TestCmp {}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "control flow content projection diagnostics > should report nodes that are targeting different slots but cannot be projected",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';

@Component({
  selector: 'comp',
  template: '<ng-content select="[foo]"/> <ng-content select="[bar]"/>',
})
export class Comp {}

@Component({
  imports: [Comp],
  template: `
    <comp>
      @if (true) {
        <div foo></div>
        <div bar></div>
      }
    </comp>
  `,
})
export class TestCmp {}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "control flow content projection diagnostics > should report nodes that are targeting the same slot but cannot be projected",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';

@Component({
  selector: 'comp',
  template: '<ng-content select="[foo]"/>',
})
export class Comp {}

@Component({
  imports: [Comp],
  template: `
    <comp>
      @if (true) {
        <div foo></div>
        <span foo></span>
      }
    </comp>
  `,
})
export class TestCmp {}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "control flow content projection diagnostics > should report when preserveWhitespaces may affect content projection",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';

@Component({
  selector: 'comp',
  template: '<ng-content select="[foo]"/>',
})
export class Comp {}

@Component({
  imports: [Comp],
  preserveWhitespaces: true,
  template: `
    <comp>
      @if (true) {
        <div foo></div>
      }
    </comp>
  `,
})
export class TestCmp {}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "control flow content projection diagnostics > should not report when there is only one root node",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';

@Component({
  selector: 'comp',
  template: '<ng-content select="[foo]"/>',
})
export class Comp {}

@Component({
  imports: [Comp],
  template: `
    <comp>
      @if (true) {
        <div foo></div>
      }
    </comp>
  `,
})
export class TestCmp {}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "control flow content projection diagnostics > should not report when there are comments at the root of the control flow node",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';

@Component({
  selector: 'comp',
  template: '<ng-content select="[foo]"/>',
})
export class Comp {}

@Component({
  imports: [Comp],
  template: `
    <comp>
      @if (true) {
        <!-- before -->
        <div foo></div>
        <!-- after -->
      }
    </comp>
  `,
})
export class TestCmp {}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "control flow content projection diagnostics > should not report when there are @let declarations at the root of the control flow node",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';

@Component({
  selector: 'comp',
  template: '<ng-content/> <ng-content select="[foo]"/>',
})
export class Comp {}

@Component({
  imports: [Comp],
  template: `
    <comp>
      @if (true) {
        @let value = 1;
        <div foo>{{value}}</div>
      }
    </comp>
  `,
})
export class TestCmp {}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "control flow content projection diagnostics > should report when there are @let declarations and multiple nodes at the root of the control flow node",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';

@Component({
  selector: 'comp',
  template: '<ng-content/> <ng-content select="[foo]"/>',
})
export class Comp {}

@Component({
  imports: [Comp],
  template: `
    <comp>
      @if (true) {
        @let value = 1;
        <div foo>{{value}}</div>
        breaks projection
      }
    </comp>
  `,
})
export class TestCmp {}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "control flow content projection diagnostics > should not report when the component only has a catch-all slot",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  selector: 'comp',
  template: '<ng-content/>',
})
export class Comp {}

@Component({
  imports: [Comp],
  template: `
    <comp>
      @if (true) {
        <div foo></div>
        breaks projection
      }
    </comp>
  `,
})
export class TestCmp {}
",
        )],
        errors: &[],
    },
    Case {
        name: "control flow content projection diagnostics > should allow the content projection diagnostic to be disabled individually",
        options: r#"{"strictTemplates":true,"extendedDiagnostics":{"checks":{"controlFlowPreventingContentProjection":"suppress"}}}"#,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';

@Component({
  selector: 'comp',
  template: '<ng-content/> <ng-content select="bar, [foo]"/>',
})
export class Comp {}

@Component({
  imports: [Comp],
  template: `
    <comp>
      @if (true) {
        <div foo></div>
        breaks projection
      }
    </comp>
  `,
})
export class TestCmp {}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "control flow content projection diagnostics > should allow the content projection diagnostic to be disabled via `defaultCategory`",
        options: r#"{"strictTemplates":true,"extendedDiagnostics":{"defaultCategory":"suppress"}}"#,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';

@Component({
  selector: 'comp',
  template: '<ng-content/> <ng-content select="bar, [foo]"/>',
})
export class Comp {}

@Component({
  imports: [Comp],
  template: `
    <comp>
      @if (true) {
        <div foo></div>
        breaks projection
      }
    </comp>
  `,
})
export class TestCmp {}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "control flow content projection diagnostics > should report when an @case block prevents an element from being projected",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';

@Component({
  selector: 'comp',
  template: '<ng-content/> <ng-content select="bar, [foo]"/>',
})
export class Comp {}

@Component({
  imports: [Comp],
  template: `
    <comp>
      @switch (expr) {
        @case (1) {
          <div foo></div>
          breaks projection
        }
      }
    </comp>
  `,
})
export class TestCmp {
  expr = 1;
}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "control flow content projection diagnostics > should report when an @default block prevents an element from being projected",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';

@Component({
  selector: 'comp',
  template: '<ng-content select="[foo]"/> <ng-content select="[bar]"/>',
})
export class Comp {}

@Component({
  imports: [Comp],
  template: `
    <comp>
      @switch (expr) {
        @case (1) {
          <div foo></div>
        }
        @default {
          <div bar></div>
          breaks projection
        }
      }
    </comp>
  `,
})
export class TestCmp {
  expr = 2;
}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "control flow content projection diagnostics > should report when an @boundary block prevents an element from being projected",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';

@Component({
  selector: 'comp',
  template: '<ng-content/> <ng-content select="bar, [foo]"/>',
})
export class Comp {}

@Component({
  imports: [Comp],
  template: `
    <comp>
      @boundary {
        <div foo></div>
        breaks projection
      }
    </comp>
  `,
})
export class TestCmp {}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "control flow content projection diagnostics > should not report when an @boundary block has only one root node",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';

@Component({
  selector: 'comp',
  template: '<ng-content/> <ng-content select="bar, [foo]"/>',
})
export class Comp {}

@Component({
  imports: [Comp],
  template: `
    <comp>
      @boundary {
        <div foo></div>
      }
    </comp>
  `,
})
export class TestCmp {}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "control flow content projection diagnostics > should not report when an @boundary block with one root node has an @error block",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';

@Component({
  selector: 'comp',
  template: '<ng-content/> <ng-content select="bar, [foo]"/>',
})
export class Comp {}

@Component({
  imports: [Comp],
  template: `
    <comp>
      @boundary {
        <div foo></div>
      } @error {
        <div foo></div>
        fallback
      }
    </comp>
  `,
})
export class TestCmp {}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "control flow content projection diagnostics > should report when the component being projected into is declared in another file",
        options: STRICT,
        files: &[
            (
                "comp.ts",
                r#"
import {Component} from '@angular/core';

@Component({
  selector: 'comp',
  template: '<ng-content/> <ng-content select="bar, [foo]"/>',
})
export class Comp {}
"#,
            ),
            (
                "test.ts",
                r"
import {Component} from '@angular/core';
import {Comp} from './comp';

@Component({
  imports: [Comp],
  template: `
    <comp>
      @if (true) {
        <div foo></div>
        breaks projection
      }
    </comp>
  `,
})
export class TestCmp {}
",
            ),
        ],
        errors: &[],
    },
    Case {
        name: "control flow content projection diagnostics > should report when the component being projected into has an external template",
        options: STRICT,
        files: &[
            (
                "comp.html",
                r#"
<ng-content/> <ng-content select="bar, [foo]"/>
"#,
            ),
            (
                "comp.ts",
                r"
import {Component} from '@angular/core';

@Component({
  selector: 'comp',
  templateUrl: './comp.html',
})
export class Comp {}
",
            ),
            (
                "test.ts",
                r"
import {Component} from '@angular/core';
import {Comp} from './comp';

@Component({
  imports: [Comp],
  template: `
    <comp>
      @if (true) {
        <div foo></div>
        breaks projection
      }
    </comp>
  `,
})
export class TestCmp {}
",
            ),
        ],
        errors: &[],
    },
    Case {
        name: "control flow content projection diagnostics > should report when the component being projected into comes from a .d.ts file",
        options: STRICT,
        files: &[
            (
                "node_modules/external/index.d.ts",
                r#"
import * as i0 from '@angular/core';

export declare class Comp {
  static ɵcmp: i0.ɵɵComponentDeclaration<Comp, "comp", never, {}, {}, never, ["*", "bar, [foo]"], true, never>;
}
"#,
            ),
            (
                "test.ts",
                r"
import {Component} from '@angular/core';
import {Comp} from 'external';

@Component({
  imports: [Comp],
  template: `
    <comp>
      @if (true) {
        <div foo></div>
        breaks projection
      }
    </comp>
  `,
})
export class TestCmp {}
",
            ),
        ],
        errors: &[],
    },
    Case {
        name: "control flow content projection diagnostics > should work with @switch block declared in an ng-template with template scoped variables",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';
           import {CommonModule} from '@angular/common';

          @Component({
            imports: [CommonModule],
            template: `
                <ng-template #template let-foo="fooValue" let-bar="fooValue">
                  @switch (bar) {
                    @case (foo) {
                      {{bar}}
                    }
                  }
                </ng-template>

                <ng-container *ngTemplateOutlet="template; context: {fooValue: expr}"></ng-container>
            `,
          })
          class TestCmp {
            expr = 2;
          }
"#,
        )],
        errors: &[],
    },
    Case {
        name: "@let declarations > should infer the type of a let declaration",
        options: r#"{"strictTemplates":true,"extendedDiagnostics":{"checks":{"unusedLetDeclaration":"suppress"}}}"#,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    @let one = 1;
    {{acceptsString(one)}}
  `,
})
export class Main {
  acceptsString(value: string) {}
}
",
        )],
        errors: &[("test.ts", (7, 21, 3), "2345 one")],
    },
    Case {
        name: "@let declarations > should infer the type of a nested let declaration",
        options: r#"{"strictTemplates":true,"extendedDiagnostics":{"checks":{"unusedLetDeclaration":"suppress"}}}"#,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    <div>
      @let one = 1;
      <span>{{acceptsString(one)}}</span>
    </div>
  `,
})
export class Main {
  acceptsString(value: string) {}
}
",
        )],
        errors: &[("test.ts", (8, 29, 3), "2345 one")],
    },
    Case {
        name: "@let declarations > should check the expression of a let declaration",
        options: r#"{"strictTemplates":true,"extendedDiagnostics":{"checks":{"unusedLetDeclaration":"suppress"}}}"#,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    @let value = {} + 1;
  `,
})
export class Main {
}
",
        )],
        errors: &[("test.ts", (6, 18, 6), "2365 {} + 1")],
    },
    Case {
        name: "@let declarations > should narrow the type of a let declaration used directly in the template",
        options: r#"{"strictTemplates":true,"extendedDiagnostics":{"checks":{"unusedLetDeclaration":"suppress"}}}"#,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    @let value = cond ? 1 : 'one';

    @if (value === 1) {
      {{expectsString(value)}}
    }
  `,
})
export class Main {
  cond: boolean = true;
  expectsString(value: string) {}
}
",
        )],
        errors: &[("test.ts", (9, 23, 5), "2345 value")],
    },
    Case {
        name: "@let declarations > should narrow the type of a let declaration inside an event listener",
        options: r#"{"strictTemplates":true,"extendedDiagnostics":{"checks":{"unusedLetDeclaration":"suppress"}}}"#,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';

@Component({
  template: `
    @let value = cond ? 1 : 'one';

    @if (value === 1) {
      <button (click)="expectsString(value)">Click me</button>
    }
  `,
})
export class Main {
  cond: boolean = true;
  expectsString(value: string) {}
}
"#,
        )],
        errors: &[("test.ts", (9, 38, 5), "2345 value")],
    },
    Case {
        name: "@let declarations > should be able to access the let declaration from a parent embedded view",
        options: r#"{"strictTemplates":true,"extendedDiagnostics":{"checks":{"unusedLetDeclaration":"suppress"}}}"#,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    <ng-template>
      @let value = 1;

      <ng-template>
        @if (true) {
          @switch (1) {
            @case (1) {
              <ng-template>{{expectsString(value)}}</ng-template>
            }
          }
        }
      </ng-template>
    </ng-template>

  `,
})
export class Main {
  expectsString(value: string) {}
}
",
        )],
        errors: &[("test.ts", (13, 44, 5), "2345 value")],
    },
    Case {
        name: "@let declarations > should not be able to access a let declaration from a child embedded view",
        options: r#"{"strictTemplates":true,"extendedDiagnostics":{"checks":{"unusedLetDeclaration":"suppress"}}}"#,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    @if (true) {
      @let value = 1;
    }

    {{value}}
  `,
})
export class Main {
}
",
        )],
        errors: &[("test.ts", (10, 7, 5), "2339 value")],
    },
    Case {
        name: "@let declarations > should not be able to access a let declaration from a sibling embedded view",
        options: r#"{"strictTemplates":true,"extendedDiagnostics":{"checks":{"unusedLetDeclaration":"suppress"}}}"#,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    @if (true) {
      @let value = 1;
    }

    @if (true) {
      {{value}}
    }
  `,
})
export class Main {
}
",
        )],
        errors: &[("test.ts", (11, 9, 5), "2339 value")],
    },
    Case {
        name: "@let declarations > should give precedence to a local let declaration over a component property",
        options: r#"{"strictTemplates":true,"extendedDiagnostics":{"checks":{"unusedLetDeclaration":"suppress"}}}"#,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    @let value = 1;
    {{expectsString(value)}}
  `,
})
export class Main {
  value = 'one';
  expectsString(value: string) {}
}
",
        )],
        errors: &[("test.ts", (7, 21, 5), "2345 value")],
    },
    Case {
        name: "@let declarations > should give precedence to a local let declaration over one from a parent view",
        options: r#"{"strictTemplates":true,"extendedDiagnostics":{"checks":{"unusedLetDeclaration":"suppress"}}}"#,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    @let value = 'one';

    @if (true) {
      @let value = 1;
      {{expectsString(value)}}
    }
  `,
})
export class Main {
  expectsString(value: string) {}
}
",
        )],
        errors: &[("test.ts", (10, 23, 5), "2345 value")],
    },
    Case {
        name: "@let declarations > should not allow multiple @let declarations with the same name within a scope",
        options: r#"{"strictTemplates":true,"extendedDiagnostics":{"checks":{"unusedLetDeclaration":"suppress"}}}"#,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    @if (true) {
      @let value = 1;
      @let value = 'one';
      {{value}}
    }
  `,
})
export class Main {
}
",
        )],
        errors: &[("test.ts", (8, 7, 19), "NG8017 @let value = 'one';")],
    },
    Case {
        name: "@let declarations > should not allow @let declaration with the same name as a local reference defined before it",
        options: r#"{"strictTemplates":true,"extendedDiagnostics":{"checks":{"unusedLetDeclaration":"suppress"}}}"#,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    <input #value>
    @let value = 1;
    {{value}}
  `,
})
export class Main {}
",
        )],
        errors: &[("test.ts", (7, 5, 15), "NG8017 @let value = 1;")],
    },
    Case {
        name: "@let declarations > should not allow @let declaration with the same name as a local reference defined after it",
        options: r#"{"strictTemplates":true,"extendedDiagnostics":{"checks":{"unusedLetDeclaration":"suppress"}}}"#,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    @let value = 1;
    <input #value>
    {{value}}
  `,
})
export class Main {}
",
        )],
        errors: &[("test.ts", (6, 5, 15), "NG8017 @let value = 1;")],
    },
    Case {
        name: "@let declarations > should not allow @let declaration with the same name as a template variable",
        options: r#"{"strictTemplates":true,"extendedDiagnostics":{"checks":{"unusedLetDeclaration":"suppress"}}}"#,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';
import {CommonModule} from '@angular/common';

@Component({
  template: `
    <div *ngIf="x as value">
      @let value = 1;
      {{value}}
    </div>
  `,
    imports: [CommonModule],
})
export class Main {
  x!: unknown;
}
"#,
        )],
        errors: &[("test.ts", (8, 7, 15), "NG8017 @let value = 1;")],
    },
    Case {
        name: "@let declarations > should allow @let declaration with the same name as a local reference defined in a parent view",
        options: r#"{"strictTemplates":true,"extendedDiagnostics":{"checks":{"unusedLetDeclaration":"suppress"}}}"#,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    <input #value>

    @if (true) {
      @let value = 1;
      {{value}}
    }
  `,
})
export class Main {}
",
        )],
        errors: &[],
    },
    Case {
        name: "@let declarations > should not allow a let declaration to be referenced before it is defined",
        options: r#"{"strictTemplates":true,"extendedDiagnostics":{"checks":{"unusedLetDeclaration":"suppress"}}}"#,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    {{value}}
    @let value = 1;
  `,
})
export class Main {}
",
        )],
        errors: &[("test.ts", (6, 7, 5), "NG8016 value")],
    },
    Case {
        name: "@let declarations > should not allow a let declaration to be referenced before it is defined inside a child view",
        options: r#"{"strictTemplates":true,"extendedDiagnostics":{"checks":{"unusedLetDeclaration":"suppress"}}}"#,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    <ng-template>
      {{value}}
      @let value = 1;
    </ng-template>
  `,
})
export class Main {
}
",
        )],
        errors: &[("test.ts", (7, 9, 5), "NG8016 value")],
    },
    Case {
        name: "@let declarations > should not be able to access let declarations via `this`",
        options: r#"{"strictTemplates":true,"extendedDiagnostics":{"checks":{"unusedLetDeclaration":"suppress"}}}"#,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    @let value = 1;
    {{this.value}}
  `,
})
export class Main {
}
",
        )],
        errors: &[("test.ts", (7, 12, 5), "2339 value")],
    },
    Case {
        name: "@let declarations > should not allow a let declaration to refer to itself",
        options: r#"{"strictTemplates":true,"extendedDiagnostics":{"checks":{"unusedLetDeclaration":"suppress"}}}"#,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    @let value = value;
  `,
})
export class Main {
}
",
        )],
        errors: &[("test.ts", (6, 18, 5), "NG8016 value")],
    },
    Case {
        name: "@let declarations > should produce a single diagnostic if a @let declaration refers to properties on itself",
        options: r#"{"strictTemplates":true,"extendedDiagnostics":{"checks":{"unusedLetDeclaration":"suppress"}}}"#,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    @let value = value.a.b.c;
  `,
})
export class Main {}
",
        )],
        errors: &[("test.ts", (6, 18, 5), "NG8016 value")],
    },
    Case {
        name: "@let declarations > should produce a single diagnostic if a @let declaration invokes itself",
        options: r#"{"strictTemplates":true,"extendedDiagnostics":{"checks":{"unusedLetDeclaration":"suppress"}}}"#,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    @let value = value();
  `,
})
export class Main {}
",
        )],
        errors: &[("test.ts", (6, 18, 5), "NG8016 value")],
    },
    Case {
        name: "@let declarations > should allow event listeners to refer to a declaration before it has been defined",
        options: r#"{"strictTemplates":true,"extendedDiagnostics":{"checks":{"unusedLetDeclaration":"suppress"}}}"#,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';

@Component({
  template: `
    <button (click)="expectsString(value)">Click me</button>
    @let value = 1;
  `,
})
export class Main {
  expectsString(value: string) {}
}
"#,
        )],
        errors: &[("test.ts", (6, 36, 5), "2345 value")],
    },
    Case {
        name: "@let declarations > should allow child views to refer to a declaration before it has been defined",
        options: r#"{"strictTemplates":true,"extendedDiagnostics":{"checks":{"unusedLetDeclaration":"suppress"}}}"#,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    @if (true) {
      {{value}}
    }

    @let value = 1;
  `,
})
export class Main {
  expectsString(value: string) {}
}
",
        )],
        errors: &[],
    },
    Case {
        name: "@let declarations > should not allow a let declaration value to be changed",
        options: r#"{"strictTemplates":true,"extendedDiagnostics":{"checks":{"unusedLetDeclaration":"suppress"}}}"#,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';

@Component({
  template: `
    @let value = 1;
    <button (click)="value = 2">Click me</button>
  `,
})
export class Main {
}
"#,
        )],
        errors: &[("test.ts", (7, 22, 5), "NG8015 value")],
    },
    Case {
        name: "@let declarations > should not allow a let declaration value to be changed through update operators",
        options: r#"{"strictTemplates":true,"extendedDiagnostics":{"checks":{"unusedLetDeclaration":"suppress"}}}"#,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';

@Component({
  template: `
    @let value = 1;
    <button (click)="value++">Click me</button>
    <button (click)="--value">Click me</button>
  `,
})
export class Main {
}
"#,
        )],
        errors: &[("test.ts", (7, 22, 5), "NG8015 value"), ("test.ts", (8, 24, 5), "NG8015 value")],
    },
    Case {
        name: "@let declarations > should not allow update operators to be used on a readonly signal",
        options: r#"{"strictTemplates":true,"extendedDiagnostics":{"checks":{"unusedLetDeclaration":"suppress"}}}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, signal} from '@angular/core';

@Component({
  template: `
    <button (click)="count++">Click me</button>
    <button (click)="--count">Click me</button>
  `,
})
export class Main {
  readonly count = signal(0);
}
"#,
        )],
        errors: &[("test.ts", (6, 22, 5), "2540 count"), ("test.ts", (7, 24, 5), "2540 count")],
    },
    Case {
        name: "@let declarations > should not allow a let declaration value to be changed through a `this` access",
        options: r#"{"strictTemplates":true,"extendedDiagnostics":{"checks":{"unusedLetDeclaration":"suppress"}}}"#,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';

@Component({
  template: `
    @let value = 1;
    <button (click)="this.value = 2">Click me</button>
  `,
})
export class Main {
}
"#,
        )],
        errors: &[("test.ts", (7, 27, 5), "2339 value")],
    },
    Case {
        name: "@let declarations > should allow two-way bindings to signal-based let declarations",
        options: r#"{"strictTemplates":true,"extendedDiagnostics":{"checks":{"unusedLetDeclaration":"suppress"}}}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, Input, Output, EventEmitter, signal} from '@angular/core';

@Directive({selector: '[twoWayDir]'})
export class TwoWayDir {
  @Input() value: number = 0;
  @Output() valueChange: EventEmitter<number> = new EventEmitter();
}

@Component({
  template: `
    @let writable = signalValue;
    <button twoWayDir [(value)]="writable"></button>
  `,
  imports: [TwoWayDir]
})
export class Main {
  signalValue = signal(1);
}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "@let declarations > should report @let declaration used in the expression of a @if block before it is defined",
        options: r#"{"strictTemplates":true,"extendedDiagnostics":{"checks":{"unusedLetDeclaration":"suppress"}}}"#,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    @if (value) {
      Hello
    }
    @let value = 123;
  `,
})
export class Main {}
",
        )],
        errors: &[("test.ts", (6, 10, 5), "NG8016 value")],
    },
    Case {
        name: "@let declarations > should report @let declaration used in the expression of a @for block before it is defined",
        options: r#"{"strictTemplates":true,"extendedDiagnostics":{"checks":{"unusedLetDeclaration":"suppress"}}}"#,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    @for (current of value; track $index) {
      {{current}}
    }

    @let value = [1, 2, 3];
  `,
})
export class Main {}
",
        )],
        errors: &[("test.ts", (6, 22, 5), "NG8016 value")],
    },
    Case {
        name: "@let declarations > should report @let declaration used in the expression of a @switch block before it is defined",
        options: r#"{"strictTemplates":true,"extendedDiagnostics":{"checks":{"unusedLetDeclaration":"suppress"}}}"#,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    @switch (value) {
      @case (123) {
        Hello
      }
    }

    @let value = [1, 2, 3];
  `,
})
export class Main {}
",
        )],
        errors: &[("test.ts", (6, 14, 5), "NG8016 value")],
    },
    Case {
        name: "unused standalone imports > should report when a directive is not used within a template",
        options: STRICT,
        files: &[
            (
                "used.ts",
                r"
import {Directive} from '@angular/core';

@Directive({selector: '[used]'})
export class UsedDir {}
",
            ),
            (
                "unused.ts",
                r"
import {Directive} from '@angular/core';

@Directive({selector: '[unused]'})
export class UnusedDir {}
",
            ),
            (
                "test.ts",
                r"
import {Component} from '@angular/core';
import {UsedDir} from './used';
import {UnusedDir} from './unused';

@Component({
  template: `
    <section>
      <div></div>
      <span used></span>
    </section>
  `,
  imports: [UsedDir, UnusedDir]
})
export class MyComp {}
",
            ),
        ],
        errors: &[],
    },
    Case {
        name: "unused standalone imports > should report when a pipe is not used within a template",
        options: STRICT,
        files: &[
            (
                "used.ts",
                r"
import {Pipe} from '@angular/core';

@Pipe({name: 'used'})
export class UsedPipe {
  transform(value: number) {
    return value * 2;
  }
}
",
            ),
            (
                "unused.ts",
                r"
import {Pipe} from '@angular/core';

@Pipe({name: 'unused'})
export class UnusedPipe {
  transform(value: number) {
    return value * 2;
  }
}
",
            ),
            (
                "test.ts",
                r#"
import {Component} from '@angular/core';
import {UsedPipe} from './used';
import {UnusedPipe} from './unused';

@Component({
  template: `
    <section>
      <div></div>
      <span [attr.id]="1 | used"></span>
    </section>
  `,
  imports: [UsedPipe, UnusedPipe]
})
export class MyComp {}
"#,
            ),
        ],
        errors: &[],
    },
    Case {
        name: "unused standalone imports > should not report imports only used inside @defer blocks",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, Pipe} from '@angular/core';

@Directive({selector: '[used]'})
export class UsedDir {}

@Pipe({name: 'used'})
export class UsedPipe {
  transform(value: number) {
    return value * 2;
  }
}

@Component({
  template: `
    <section>
      @defer (on idle) {
        <div used></div>
        <span [attr.id]="1 | used"></span>
      }
    </section>
  `,
  imports: [UsedDir, UsedPipe]
})
export class MyComp {}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "unused standalone imports > should report when all imports in an import array are not used",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component, Directive, Pipe} from '@angular/core';

@Directive({selector: '[unused]'})
export class UnusedDir {}

@Pipe({name: 'unused'})
export class UnusedPipe {
  transform(value: number) {
    return value * 2;
  }
}

@Component({
  template: '',
  imports: [UnusedDir, UnusedPipe]
})
export class MyComp {}
",
        )],
        errors: &[],
    },
    Case {
        name: "unused standalone imports > should not report unused imports coming from modules",
        options: STRICT,
        files: &[
            (
                "module.ts",
                r"
import {Directive, NgModule} from '@angular/core';

@Directive({
  selector: '[unused-from-module]',
  standalone: false,
})
export class UnusedDirFromModule {}

@NgModule({
  declarations: [UnusedDirFromModule],
  exports: [UnusedDirFromModule]
})
export class UnusedModule {}
",
            ),
            (
                "test.ts",
                r"
import {Component} from '@angular/core';
import {UnusedModule} from './module';

@Component({
  template: '',
  imports: [UnusedModule]
})
export class MyComp {}
",
            ),
        ],
        errors: &[],
    },
    Case {
        name: "unused standalone imports > should be able to opt out for checking for unused imports via the tsconfig",
        options: r#"{"strictTemplates":true,"extendedDiagnostics":{"checks":{"unusedStandaloneImports":"suppress"}}}"#,
        files: &[(
            "test.ts",
            r"
import {Component, Directive} from '@angular/core';

@Directive({selector: '[unused]'})
export class UnusedDir {}

@Component({
  template: '',
  imports: [UnusedDir]
})
export class MyComp {}
",
        )],
        errors: &[],
    },
    Case {
        name: "unused standalone imports > should unused imports from external modules",
        options: STRICT,
        files: &[
            (
                "node_modules/fake-common/index.d.ts",
                r#"
import * as i0 from '@angular/core';

export declare class NgIf {
  static ɵdir: i0.ɵɵDirectiveDeclaration<NgIf<any, any>, "[ngIf]", never, {}, {}, never, never, true, never>;
  static ɵfac: i0.ɵɵFactoryDeclaration<NgIf<any, any>, never>;
}

export declare class NgFor {
  static ɵdir: i0.ɵɵDirectiveDeclaration<NgFor<any, any>, "[ngFor]", never, {}, {}, never, never, true, never>;
  static ɵfac: i0.ɵɵFactoryDeclaration<NgFor<any, any>, never>;
}

export class PercentPipe {
  static ɵfac: i0.ɵɵFactoryDeclaration<PercentPipe, never>;
  static ɵpipe: i0.ɵɵPipeDeclaration<PercentPipe, "percent", true>;
}
"#,
            ),
            (
                "test.ts",
                r#"
import {Component} from '@angular/core';
import {NgIf, NgFor, PercentPipe} from 'fake-common';

@Component({
  template: `
    <section>
      <div></div>
      <span *ngIf="true"></span>
    </section>
  `,
  imports: [NgFor, NgIf, PercentPipe]
})
export class MyComp {}
"#,
            ),
        ],
        errors: &[],
    },
    Case {
        name: "unused standalone imports > should report unused imports coming from a nested array from the same file",
        options: STRICT,
        files: &[
            (
                "used.ts",
                r"
import {Directive} from '@angular/core';

@Directive({selector: '[used]'})
export class UsedDir {}
",
            ),
            (
                "other-used.ts",
                r"
import {Directive} from '@angular/core';

@Directive({selector: '[other-used]'})
export class OtherUsedDir {}
",
            ),
            (
                "unused.ts",
                r"
import {Directive} from '@angular/core';

@Directive({selector: '[unused]'})
export class UnusedDir {}
",
            ),
            (
                "test.ts",
                r"
import {Component} from '@angular/core';
import {UsedDir} from './used';
import {OtherUsedDir} from './other-used';
import {UnusedDir} from './unused';

const COMMON = [OtherUsedDir, UnusedDir];

@Component({
  template: `
    <section>
      <div other-used></div>
      <span used></span>
    </section>
  `,
  imports: [UsedDir, COMMON]
})
export class MyComp {}
",
            ),
        ],
        errors: &[],
    },
    Case {
        name: "unused standalone imports > should report unused imports coming from an array used as the `imports` initializer",
        options: STRICT,
        files: &[
            (
                "used.ts",
                r"
import {Directive} from '@angular/core';

@Directive({selector: '[used]'})
export class UsedDir {}
",
            ),
            (
                "unused.ts",
                r"
import {Directive} from '@angular/core';

@Directive({selector: '[unused]'})
export class UnusedDir {}
",
            ),
            (
                "test.ts",
                r"
import {Component} from '@angular/core';
import {UsedDir} from './used';
import {UnusedDir} from './unused';

const IMPORTS = [UsedDir, UnusedDir];

@Component({
  template: `
    <section>
      <div></div>
      <span used></span>
    </section>
  `,
  imports: IMPORTS
})
export class MyComp {}
",
            ),
        ],
        errors: &[],
    },
    Case {
        name: "unused standalone imports > should not report unused imports coming from an array through a spread expression from a different file",
        options: STRICT,
        files: &[
            (
                "used.ts",
                r"
import {Directive} from '@angular/core';

@Directive({selector: '[used]'})
export class UsedDir {}
",
            ),
            (
                "other-used.ts",
                r"
import {Directive} from '@angular/core';

@Directive({selector: '[other-used]'})
export class OtherUsedDir {}
",
            ),
            (
                "unused.ts",
                r"
import {Directive} from '@angular/core';

@Directive({selector: '[unused]'})
export class UnusedDir {}
",
            ),
            (
                "common.ts",
                r"
import {OtherUsedDir} from './other-used';
import {UnusedDir} from './unused';

export const COMMON = [OtherUsedDir, UnusedDir];
",
            ),
            (
                "test.ts",
                r"
import {Component} from '@angular/core';
import {UsedDir} from './used';
import {COMMON} from './common';

@Component({
  template: `
    <section>
      <div other-used></div>
      <span used></span>
    </section>
  `,
  imports: [UsedDir, ...COMMON]
})
export class MyComp {}
",
            ),
        ],
        errors: &[],
    },
    Case {
        name: "unused standalone imports > should not report unused imports coming from a nested array from a different file",
        options: STRICT,
        files: &[
            (
                "used.ts",
                r"
import {Directive} from '@angular/core';

@Directive({selector: '[used]'})
export class UsedDir {}
",
            ),
            (
                "other-used.ts",
                r"
import {Directive} from '@angular/core';

@Directive({selector: '[other-used]'})
export class OtherUsedDir {}
",
            ),
            (
                "unused.ts",
                r"
import {Directive} from '@angular/core';

@Directive({selector: '[unused]'})
export class UnusedDir {}
",
            ),
            (
                "common.ts",
                r"
import {OtherUsedDir} from './other-used';
import {UnusedDir} from './unused';

export const COMMON = [OtherUsedDir, UnusedDir];
",
            ),
            (
                "test.ts",
                r"
import {Component} from '@angular/core';
import {UsedDir} from './used';
import {COMMON} from './common';

@Component({
  template: `
    <section>
      <div other-used></div>
      <span used></span>
    </section>
  `,
  imports: [UsedDir, COMMON]
})
export class MyComp {}
",
            ),
        ],
        errors: &[],
    },
    Case {
        name: "unused standalone imports > should not report unused imports coming from an exported array in the same file",
        options: STRICT,
        files: &[
            (
                "used.ts",
                r"
import {Directive} from '@angular/core';

@Directive({selector: '[used]'})
export class UsedDir {}
",
            ),
            (
                "other-used.ts",
                r"
import {Directive} from '@angular/core';

@Directive({selector: '[other-used]'})
export class OtherUsedDir {}
",
            ),
            (
                "unused.ts",
                r"
import {Directive} from '@angular/core';

@Directive({selector: '[unused]'})
export class UnusedDir {}
",
            ),
            (
                "test.ts",
                r"
import {Component} from '@angular/core';
import {UsedDir} from './used';
import {OtherUsedDir} from './other-used';
import {UnusedDir} from './unused';

export const COMMON = [OtherUsedDir, UnusedDir];

@Component({
  template: `
    <section>
      <div other-used></div>
      <span used></span>
    </section>
  `,
  imports: [UsedDir, COMMON]
})
export class MyComp {}
",
            ),
        ],
        errors: &[],
    },
    Case {
        name: "unused standalone imports > should not report unused directives on ng-template nested in an svg element",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';
import {CommonModule} from '@angular/common';


@Component({
  template: `
    <ng-template #foo>foo</ng-template>
    <svg>
      <ng-template [ngTemplateOutlet]="foo"></ng-template>
    </svg>
  `,
  imports: [CommonModule]
})
export class MyComp {}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "DOM event target type inference > should infer the type of the event target when bound on a void element",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';

@Component({template: '<input (input)="handleEvent($event.target)">'})
export class TestCmp {
  handleEvent(value: string) {}
}
"#,
        )],
        errors: &[("test.ts", (4, 59, 6), "2345 target")],
    },
    Case {
        name: "DOM event target type inference > should not infer the type of the event target when bound on a non-void element",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';

@Component({template: '<div (click)="handleEvent($event.target)"></div>'})
export class TestCmp {
  handleEvent(value: string) {}
}
"#,
        )],
        errors: &[("test.ts", (4, 57, 6), "2345 target")],
    },
    Case {
        name: "regular expressions > should infer the type of a regular expression literal",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: '{{acceptsNumber(/123/)}}',
})
export class TestCmp {
  acceptsNumber(value: number) {}
}
",
        )],
        errors: &[("test.ts", (5, 16, 20), "2345 acceptsNumber(/123/)")],
    },
    Case {
        name: "regular expressions > should infer the type of methods on a regular expression literal",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';

@Component({
  template: '{{acceptsNumber(/123/.test("hello"))}}',
})
export class TestCmp {
  acceptsNumber(value: number) {}
}
"#,
        )],
        errors: &[("test.ts", (5, 36, 4), "2345 test")],
    },
    Case {
        name: "arrow functions > should infer the types of parameters of arrow functions passed in as callbacks",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, signal} from '@angular/core';

@Component({
  template: '<button (click)="sig.update(prev => acceptsString(prev))"></button>',
})
export class TestCmp {
  sig = signal(1);
  acceptsString(value: string): number {
    return 1;
  }
}
"#,
        )],
        errors: &[("test.ts", (5, 64, 4), "2345 prev")],
    },
    Case {
        name: "arrow functions > should infer the return type of arrow functions",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, signal} from '@angular/core';

@Component({
  template: `<button (click)="sig.update(() => 'hello')"></button>`,
})
export class TestCmp {
  sig = signal(1);
}
"#,
        )],
        errors: &[("test.ts", (5, 48, 7), "2322 'hello'")],
    },
    Case {
        name: "arrow functions > should infer the parameter type of arrow functions when they are called immediately",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component, signal} from '@angular/core';

@Component({
  template: `{{((a) => acceptsString(a))(1)}}`,
})
export class TestCmp {
  sig = signal(1);
  acceptsString(value: string) {}
}
",
        )],
        errors: &[("test.ts", (5, 38, 1), "2345 a")],
    },
    Case {
        name: "arrow functions > should not report implicit any errors on arrow functions defined in @let",
        options: r"{}",
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    @let arrowFn = a => a;
    {{arrowFn(1)}}
  `,
})
export class TestCmp {}
",
        )],
        errors: &[],
    },
    Case {
        name: "arrow functions > should report errors that start at an arrow function parameter",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';

@Component({
  template: '<div (click)="takes((value) => () => 1)"></div>',
})
export class TestCmp {
  takes(fn: (x: number) => number) {}
}
"#,
        )],
        errors: &[("test.ts", (5, 35, 5), "2345 value")],
    },
    Case {
        name: "arrow functions > should report arrow functions with more parameters than the callback receives",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';

@Component({
  template: '<button (click)="retry((attempt) => load(attempt))"></button>',
})
export class TestCmp {
  retry(fn: () => void) {}
  load(attempt: number) {}
}
"#,
        )],
        errors: &[("test.ts", (5, 38, 7), "2345 attempt")],
    },
    Case {
        name: "arrow functions > should map errors at an unparenthesized parameter in an interpolation",
        options: STRICT,
        files: &[
            (
                "test.html",
                r"
{{retry(attempt => load(attempt))}}
",
            ),
            (
                "test.ts",
                r"
import {Component} from '@angular/core';

@Component({templateUrl: './test.html'})
export class TestCmp {
  retry(fn: () => void) {}
  load(attempt: number) {}
}
",
            ),
        ],
        errors: &[("test.html", (2, 9, 7), "2345 attempt")],
    },
    Case {
        name: "arrow functions > should not report implicit any errors on arrow functions without a contextual type",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';

@Component({
  template: '<div (click)="handler = (a, b) => a"></div>',
})
export class TestCmp {
  handler: unknown;
}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "arrow functions > should not report errors on contextually typed arrow function parameters",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, signal} from '@angular/core';

@Component({
  template: '<div (click)="sig.update((prev) => prev + 1)"></div>',
})
export class TestCmp {
  sig = signal(0);
}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "arrow functions > should support $any inside an arrow function",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, signal} from '@angular/core';

@Component({
  template: '<button (click)="sig.update(prev => acceptsString($any(prev)))"></button>',
})
export class TestCmp {
  sig = signal(1);

  acceptsString(value: string): number {
    return 1;
  }
}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "arrow functions > should resolve calls to arrow function parameters that shadow template variables",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';

@Component({
  template: `
    @for (item of items; track $index) {
      <button (click)="run((item) => acceptsNumber(item()))"></button>
    }
  `,
})
export class TestCmp {
  items = ['a', 'b'];
  run(fn: (cb: () => number) => void) {}
  acceptsNumber(value: number) {}
}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "arrow functions > should resolve writes to arrow function parameters that shadow template variables",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';

@Component({
  template: `
    @for (item of items; track $index) {
      <button (click)="run((item) => item = 1)"></button>
    }
  `,
})
export class TestCmp {
  items = ['a', 'b'];
  run(fn: (value: number) => void) {}
}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "arrow functions > should preserve compound assignments to arrow function parameters",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';

@Component({
  template: '<button (click)="run((str) => str += 1)"></button>',
})
export class TestCmp {
  run(fn: (value: string) => void) {}
}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "arrow functions > should preserve non-null assertions in updates to arrow function parameters",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';

@Component({
  template: '<button (click)="inc((x) => x!++)"></button>',
})
export class TestCmp {
  inc(fn: (value: number | null) => void) {}
}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "arrow functions > should allow arrow function parameters to be read inside a `track` expression",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: `
    @for (item of items; track item.tags.find((tag) => tag.primary)) {
      {{item.name}}
    }
  `,
})
export class TestCmp {
  items = [{name: 'a', tags: [{primary: true}]}];
}
",
        )],
        errors: &[],
    },
    Case {
        name: "multiple matching components > should report an error when multiple components match the same element",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component, NgModule} from '@angular/core';

@Component({
  selector: 'my-comp',
  template: '',
  standalone: false,
})
export class CompA {}

@Component({
  selector: 'my-comp',
  template: '',
  standalone: false,
})
export class CompB {}

@Component({
  selector: 'test',
  template: '<my-comp />',
  standalone: false,
})
export class TestCmp {}

@NgModule({
  declarations: [TestCmp, CompA, CompB],
})
export class Module {}
",
        )],
        errors: &[("test.ts", (20, 15, 7), "NG8023 my-comp")],
    },
    Case {
        name: "multiple matching components > should report an error when multiple components with attribute selectors match the same element",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';


@Component({
  selector: '[stroked-button]',
  template: '',
})
export class StrokedBtn {}

@Component({
  selector: '[raised-button]',
  template: '',
})
export class RaisedBtn {}

@Component({
  selector: 'app-root',
  template: '<button stroked-button raised-button></button>',
  imports: [StrokedBtn, RaisedBtn],
})
export class App {}
",
        )],
        errors: &[("test.ts", (19, 15, 6), "NG8023 button")],
    },
    Case {
        name: "multiple matching components > should not report an error when a single component and directives match",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component, Directive} from '@angular/core';

@Component({
  selector: 'my-comp',
  template: '',
})
export class CompA {}

@Directive({
  selector: 'my-comp',
})
export class DirB {}

@Component({
  selector: 'test',
  template: '<my-comp />',
  imports: [CompA, DirB],
})
export class TestCmp {}
",
        )],
        errors: &[],
    },
    Case {
        name: "should report a diagnostic when binding an incompatible type to an input inherited through an intermediate variable declaration in .d.ts",
        options: STRICT,
        files: &[
            (
                "node_modules/external/index.d.ts",
                r#"
import * as i0 from '@angular/core';

export interface ExpectedContext {
  renderConfig: {component: unknown};
  data: string;
}

export declare class BaseElement {
  readonly contentInput: i0.InputSignal<ExpectedContext>;
  static ɵdir: i0.ɵɵDirectiveDeclaration<BaseElement, "[base]", never, {"contentInput": {"alias": "context", "required": true, "isSignal": true}}, {}, never, never, true, never>;
}

declare const baseElement: typeof BaseElement;

export declare class ReproChildComponent extends baseElement {
  static ɵcmp: i0.ɵɵComponentDeclaration<ReproChildComponent, "repro-child", never, {}, {}, never, never, true, never>;
}
"#,
            ),
            (
                "test.ts",
                r#"
import {Component} from '@angular/core';
import {ReproChildComponent} from 'external';

export interface IncompatibleContext {
  renderConfig?: {component: unknown};
  data: string;
}

@Component({
  selector: 'repro-parent',
  imports: [ReproChildComponent],
  template: '<repro-child [context]="context" />',
})
export class ReproParentComponent {
  context: IncompatibleContext = {data: 'test'};
}
"#,
            ),
        ],
        errors: &[("test.ts", (13, 28, 7), "2322 context")],
    },
    Case {
        name: "diagnostics > should allow an output using a `protected` field",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component, output} from '@angular/core';

@Component({
  selector: 'test',
  template: '',
})
export class TestDir {
  protected click = output();
}
",
        )],
        errors: &[],
    },
    Case {
        name: "ngtsc @defer block > @Component.deferredImports > error handling > should produce an error when components from `deferredImports` are used outside of defer blocks",
        options: r#"{"onlyExplicitDeferDependencyImports":true}"#,
        files: &[
            (
                "deferred-a.ts",
                r"
import {Component} from '@angular/core';

@Component({
  selector: 'deferred-cmp-a',
  template: 'DeferredCmpA contents',
})
export class DeferredCmpA {
}
",
            ),
            (
                "deferred-b.ts",
                r"
import {Component} from '@angular/core';

@Component({
  selector: 'deferred-cmp-b',
  template: 'DeferredCmpB contents',
})
export class DeferredCmpB {
}
",
            ),
            (
                "test.ts",
                r"
import {Component} from '@angular/core';
import {DeferredCmpA} from './deferred-a';
import {DeferredCmpB} from './deferred-b';
@Component({
  // @ts-ignore
  deferredImports: { block1: [DeferredCmpA, DeferredCmpB] },
  template: `
    <deferred-cmp-a />
    @defer (name block1) {
      <deferred-cmp-b />
    }
  `,
})
export class AppCmp {
}
",
            ),
        ],
        errors: &[("test.ts", (9, 5, 18), "NG8013 <deferred-cmp-a />")],
    },
    Case {
        name: "ngtsc @defer block > @Component.deferredImports > error handling > should produce an error the same component is referenced in both `deferredImports` and `imports`",
        options: r#"{"onlyExplicitDeferDependencyImports":true}"#,
        files: &[
            (
                "deferred-a.ts",
                r"
import {Component} from '@angular/core';

@Component({
  selector: 'deferred-cmp-a',
  template: 'DeferredCmpA contents',
})
export class DeferredCmpA {
}
",
            ),
            (
                "test.ts",
                r"
import {Component} from '@angular/core';
import {DeferredCmpA} from './deferred-a';

@Component({
  // @ts-ignore
  deferredImports: { block1: [DeferredCmpA] },
  imports: [DeferredCmpA],
  template: `
    @defer (name block1) {
      <deferred-cmp-a />
    }
  `,
})
export class AppCmp {}
",
            ),
        ],
        errors: &[("test.ts", (3, 1, 42), "NG8014 import {DeferredCmpA} from './deferred-a';")],
    },
    Case {
        name: "ngtsc @defer block > @Component.deferredImports > error handling > should produce an error when pipes from `deferredImports` are used outside of defer blocks",
        options: r#"{"onlyExplicitDeferDependencyImports":true}"#,
        files: &[
            (
                "deferred-pipe-a.ts",
                r"
import {Pipe} from '@angular/core';
@Pipe({name: 'deferredPipeA'})
export class DeferredPipeA {
  transform(arg: unknown) {}
}
",
            ),
            (
                "deferred-pipe-b.ts",
                r"
import {Pipe} from '@angular/core';
@Pipe({name: 'deferredPipeB'})
export class DeferredPipeB {
  transform(arg: unknown) {}
}
",
            ),
            (
                "test.ts",
                r"
import {Component} from '@angular/core';
import {DeferredPipeA} from './deferred-pipe-a';
import {DeferredPipeB} from './deferred-pipe-b';
@Component({
  // @ts-ignore
  deferredImports: { block1: [DeferredPipeA, DeferredPipeB] },
  template: `
    {{ 'Eager' | deferredPipeA }}
    @defer (name block1) {
      {{ 'Deferred' | deferredPipeB }}
    }
  `,
})
export class AppCmp {}
",
            ),
        ],
        errors: &[("test.ts", (9, 18, 13), "NG8012 deferredPipeA")],
    },
    Case {
        name: "ngtsc @defer block > @Component.deferredImports > error handling > should not produce an error when a deferred block is wrapped in a conditional",
        options: r#"{"onlyExplicitDeferDependencyImports":true}"#,
        files: &[
            (
                "deferred-a.ts",
                r"
import {Component} from '@angular/core';
@Component({
  selector: 'deferred-cmp-a',
  template: 'DeferredCmpA contents',
})
export class DeferredCmpA {
}
",
            ),
            (
                "test.ts",
                r"
import {Component} from '@angular/core';
import {DeferredCmpA} from './deferred-a';
@Component({
  // @ts-ignore
  deferredImports: { block1: [DeferredCmpA] },
  template: `
    @if (true) {
      @if (true) {
      @if (true) {
        @defer (name block1) {
          <deferred-cmp-a />
        }
      }
      }
    }
  `,
})
export class AppCmp {
condition = true;
}
",
            ),
        ],
        errors: &[],
    },
    Case {
        name: "ngtsc @defer block > @Component.deferredImports > error handling > should not produce an error when a dependency is wrapped in a condition inside of a deferred block",
        options: r#"{"onlyExplicitDeferDependencyImports":true}"#,
        files: &[
            (
                "deferred-a.ts",
                r"
import {Component} from '@angular/core';
@Component({
  selector: 'deferred-cmp-a',
  template: 'DeferredCmpA contents',
})
export class DeferredCmpA {
}
",
            ),
            (
                "test.ts",
                r"
import {Component} from '@angular/core';
import {DeferredCmpA} from './deferred-a';
@Component({
  // @ts-ignore
  deferredImports: { block1: [DeferredCmpA] },
  template: `
    @defer (name block1) {
      @if (true) {
        @if (true) {
          @if (true) {
            <deferred-cmp-a />
          }
        }
      }
    }
  `,
})
export class AppCmp {
condition = true;
}
",
            ),
        ],
        errors: &[],
    },
    Case {
        name: "ngtsc @defer block > @Component.deferredImports > block-specific deferredImports mapping > should report exactly one error (no duplicates) when an import is used in deferredImports but also provides eager symbols",
        options: r#"{"onlyExplicitDeferDependencyImports":true}"#,
        files: &[
            (
                "my-cmp.ts",
                r"
import {Component, Directive} from '@angular/core';
@Component({
  selector: 'my-cmp',
  template: 'MyCmp',
  standalone: true
})
export class MyCmp {}

@Directive({
  selector: '[my-dir]',
  standalone: true
})
export class MyDir {}
",
            ),
            (
                "test.ts",
                r"
import {Component} from '@angular/core';
import {MyCmp, MyDir} from './my-cmp';
@Component({
  selector: 'app-root',
  standalone: true,
  imports: [MyDir], // MyDir is used eagerly
  // @ts-ignore
  deferredImports: { block1: [MyCmp] }, // MyCmp is deferred
  template: `
    <div my-dir></div>
    @defer (name block1) {
      <my-cmp />
    }
  `
})
export class AppRoot {}
",
            ),
        ],
        errors: &[("test.ts", (3, 1, 38), "NG8014 import {MyCmp, MyDir} from './my-cmp';")],
    },
    Case {
        name: "ngtsc @defer block > @Component.deferredImports > block-specific deferredImports mapping > should disallow quoted block names in deferred blocks",
        options: r#"{"onlyExplicitDeferDependencyImports":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component} from '@angular/core';
@Component({
  template: `
    @defer (name 'blockA') {
      <div>A</div>
    }
    @defer (name "blockB") {
      <div>B</div>
    }
  `,
})
export class AppCmp {}
"#,
        )],
        errors: &[
            ("test.ts", (5, 13, 13), "NG5002 name 'blockA'"),
            ("test.ts", (8, 13, 13), r#"NG5002 name "blockB""#),
        ],
    },
    Case {
        name: "ngtsc @defer block > trigger validation > should report if reference-based trigger has no reference and there is no placeholder block but a hydrate trigger exists",
        options: r"{}",
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({template: '@defer (on viewport; hydrate on immediate) {hello}'})
export class TestCmp {}
",
        )],
        errors: &[("test.ts", (4, 32, 11), "NG8019 on viewport")],
    },
    Case {
        name: "ngtsc @defer block > trigger validation > should report if reference-based trigger has no reference and there is no placeholder block but a hydrate trigger exists and it is also viewport",
        options: r"{}",
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({template: '@defer (on viewport; hydrate on viewport) {hello}'})
export class TestCmp {}
",
        )],
        errors: &[("test.ts", (4, 32, 11), "NG8019 on viewport")],
    },
    Case {
        name: "ngtsc @defer block > trigger validation > should report if reference-based trigger has no reference and the placeholder is empty",
        options: r"{}",
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({template: '@defer (on viewport) {hello} @placeholder {}'})
export class TestCmp {}
",
        )],
        errors: &[("test.ts", (4, 32, 11), "NG8020 on viewport")],
    },
    Case {
        name: "ngtsc @defer block > trigger validation > should report if reference-based trigger has no reference and the placeholder with text at the root",
        options: r"{}",
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({template: '@defer (on viewport) {hello} @placeholder {placeholder}'})
export class TestCmp {}
",
        )],
        errors: &[("test.ts", (4, 32, 11), "NG8020 on viewport")],
    },
    Case {
        name: "ngtsc @defer block > trigger validation > should report if reference-based trigger has no reference and there is no placeholder block",
        options: r"{}",
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({template: '@defer (on viewport) {hello}'})
export class TestCmp {}
",
        )],
        errors: &[("test.ts", (4, 32, 11), "NG8019 on viewport")],
    },
    Case {
        name: "ngtsc @defer block > trigger validation > should report if reference-based trigger has no reference and the placeholder has multiple root elements",
        options: r"{}",
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({template: '@defer (on viewport) {hello} @placeholder {<div></div><span></span>}'})
export class TestCmp {}
",
        )],
        errors: &[("test.ts", (4, 32, 11), "NG8020 on viewport")],
    },
    Case {
        name: "ngtsc @defer block > trigger validation > should report if reference-based trigger has no reference and the placeholder has one root element and some text",
        options: r"{}",
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({template: '@defer (on viewport) {hello} @placeholder {<div></div> hi}'})
export class TestCmp {}
",
        )],
        errors: &[("test.ts", (4, 32, 11), "NG8020 on viewport")],
    },
    Case {
        name: "ngtsc @defer block > trigger validation > should count whitespace as a root node when preserveWhitespaces is enabled",
        options: r"{}",
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  preserveWhitespaces: true,
  template: '@defer (on viewport) {hello} @placeholder {<div></div>  }'
})
export class TestCmp {}
",
        )],
        errors: &[("test.ts", (6, 22, 11), "NG8020 on viewport")],
    },
    Case {
        name: "ngtsc @defer block > block-specific deferredImports type checking > should pass type-checking when a deferred component is used in its declared block",
        options: r"{}",
        files: &[
            (
                "cmp-a.ts",
                r"
import { Component } from '@angular/core';
@Component({ selector: 'cmp-a', template: 'CmpA!' })
export class CmpA {}
",
            ),
            (
                "test.ts",
                r"
import { Component } from '@angular/core';
import { CmpA } from './cmp-a';

@Component({
  selector: 'test-cmp',
  // @ts-ignore
  deferredImports: {
    blockA: [CmpA],
  },
  template: `
    @defer (name blockA) {
      <cmp-a />
    }
  `,
})
export class TestCmp {}
",
            ),
        ],
        errors: &[],
    },
    Case {
        name: "ngtsc @defer block > block-specific deferredImports type checking > should report an error when a deferred component is used in a defer block that does not include it",
        options: r"{}",
        files: &[
            (
                "cmps.ts",
                r"
import { Component } from '@angular/core';
@Component({ selector: 'cmp-a', template: 'CmpA!' })
export class CmpA {}

@Component({ selector: 'cmp-b', template: 'CmpB!' })
export class CmpB {}
",
            ),
            (
                "test.ts",
                r"
import { Component } from '@angular/core';
import { CmpA, CmpB } from './cmps';

@Component({
  selector: 'test-cmp',
  // @ts-ignore
  deferredImports: {
    blockA: [CmpA],
    blockB: [CmpB],
  },
  template: `
    @defer (name blockA) {
      <cmp-b />
    }
  `,
})
export class TestCmp {}
",
            ),
        ],
        errors: &[("test.ts", (14, 7, 9), "NG8013 <cmp-b />")],
    },
    Case {
        name: "ngtsc @defer block > block-specific deferredImports type checking > should allow nested defer blocks to inherit dependencies from parent defer blocks",
        options: r"{}",
        files: &[
            (
                "cmps.ts",
                r"
import { Component } from '@angular/core';
@Component({ selector: 'outer-cmp', template: 'Outer!' })
export class OuterCmp {}

@Component({ selector: 'inner-cmp', template: 'Inner!' })
export class InnerCmp {}
",
            ),
            (
                "test.ts",
                r"
import { Component } from '@angular/core';
import { OuterCmp, InnerCmp } from './cmps';

@Component({
  selector: 'test-cmp',
  // @ts-ignore
  deferredImports: {
    outerBlock: [OuterCmp],
    innerBlock: [InnerCmp],
  },
  template: `
    @defer (name outerBlock) {
      <outer-cmp />
      @defer (name innerBlock) {
        <outer-cmp />
        <inner-cmp />
      }
    }
  `,
})
export class TestCmp {}
",
            ),
        ],
        errors: &[],
    },
    Case {
        name: "ngtsc @defer block > block-specific deferredImports type checking > should report an error in nested defer block when using a component from an unassociated block",
        options: r"{}",
        files: &[
            (
                "cmps.ts",
                r"
import { Component } from '@angular/core';
@Component({ selector: 'outer-cmp', template: 'Outer!' })
export class OuterCmp {}

@Component({ selector: 'inner-cmp', template: 'Inner!' })
export class InnerCmp {}

@Component({ selector: 'other-cmp', template: 'Other!' })
export class OtherCmp {}
",
            ),
            (
                "test.ts",
                r"
import { Component } from '@angular/core';
import { OuterCmp, InnerCmp, OtherCmp } from './cmps';

@Component({
  selector: 'test-cmp',
  // @ts-ignore
  deferredImports: {
    outerBlock: [OuterCmp],
    innerBlock: [InnerCmp],
    otherBlock: [OtherCmp],
  },
  template: `
    @defer (name outerBlock) {
      @defer (name innerBlock) {
        <other-cmp />
      }
    }
  `,
})
export class TestCmp {}
",
            ),
        ],
        errors: &[("test.ts", (16, 9, 13), "NG8013 <other-cmp />")],
    },
    Case {
        name: "ngtsc @defer block > block-specific deferredImports type checking > should report an error when a deferred pipe is used in a defer block that does not include it",
        options: r"{}",
        files: &[
            (
                "pipe-b.ts",
                r"
import { Pipe, PipeTransform } from '@angular/core';
@Pipe({ name: 'pipeb' })
export class PipeB implements PipeTransform {
  transform(val: string) { return val; }
}
",
            ),
            (
                "cmp-a.ts",
                r"
import { Component } from '@angular/core';
@Component({ selector: 'cmp-a', template: 'CmpA!' })
export class CmpA {}
",
            ),
            (
                "test.ts",
                r"
import { Component } from '@angular/core';
import { CmpA } from './cmp-a';
import { PipeB } from './pipe-b';

@Component({
  selector: 'test-cmp',
  // @ts-ignore
  deferredImports: {
    blockA: [CmpA],
    blockB: [PipeB],
  },
  template: `
    @defer (name blockA) {
      <cmp-a />
      {{ 'hello' | pipeb }}
    }
  `,
})
export class TestCmp {}
",
            ),
        ],
        errors: &[("test.ts", (16, 20, 5), "NG8012 pipeb")],
    },
    Case {
        name: "ngtsc @defer block > block-specific deferredImports type checking > should pass type-checking when multiple defer blocks use distinct pipes",
        options: r"{}",
        files: &[
            (
                "pipes.ts",
                r"
import { Pipe, PipeTransform } from '@angular/core';
@Pipe({ name: 'pipea' })
export class PipeA implements PipeTransform {
  transform(val: string) { return val; }
}
@Pipe({ name: 'pipeb' })
export class PipeB implements PipeTransform {
  transform(val: string) { return val; }
}
",
            ),
            (
                "test.ts",
                r"
import { Component } from '@angular/core';
import { PipeA, PipeB } from './pipes';

@Component({
  selector: 'test-cmp',
  // @ts-ignore
  deferredImports: {
    blockA: [PipeA],
    blockB: [PipeB],
  },
  template: `
    @defer (name blockA) {
      {{ 'hello' | pipea }}
    }
    @defer (name blockB) {
      {{ 'world' | pipeb }}
    }
  `,
})
export class TestCmp {}
",
            ),
        ],
        errors: &[],
    },
    Case {
        name: "ngtsc @defer block > block-specific deferredImports type checking > should report an error when a structural directive from deferredImports is used in an unassociated defer block",
        options: r"{}",
        files: &[
            (
                "dirs.ts",
                r"
import { Directive, TemplateRef, ViewContainerRef } from '@angular/core';
@Directive({ selector: '[dirA]' })
export class DirA {
  constructor(tr: TemplateRef<any>, vcr: ViewContainerRef) {}
}
@Directive({ selector: '[dirB]' })
export class DirB {
  constructor(tr: TemplateRef<any>, vcr: ViewContainerRef) {}
}
",
            ),
            (
                "test.ts",
                r"
import { Component } from '@angular/core';
import { DirA, DirB } from './dirs';

@Component({
  selector: 'test-cmp',
  // @ts-ignore
  deferredImports: {
    blockA: [DirA],
    blockB: [DirB],
  },
  template: `
    @defer (name blockA) {
      <div *dirB></div>
    }
  `,
})
export class TestCmp {}
",
            ),
        ],
        errors: &[("test.ts", (14, 7, 11), "NG8013 <div *dirB>")],
    },
    Case {
        name: "ngtsc @defer block > block-specific deferredImports type checking > should pass type-checking when a structural directive from deferredImports is used in its declared defer block",
        options: r"{}",
        files: &[
            (
                "dir-a.ts",
                r"
import { Directive, TemplateRef, ViewContainerRef } from '@angular/core';
@Directive({ selector: '[dirA]' })
export class DirA {
  constructor(tr: TemplateRef<any>, vcr: ViewContainerRef) {}
}
",
            ),
            (
                "test.ts",
                r"
import { Component } from '@angular/core';
import { DirA } from './dir-a';

@Component({
  selector: 'test-cmp',
  // @ts-ignore
  deferredImports: {
    blockA: [DirA],
  },
  template: `
    @defer (name blockA) {
      <div *dirA></div>
    }
  `,
})
export class TestCmp {}
",
            ),
        ],
        errors: &[],
    },
    Case {
        name: "ngtsc @defer block > block-specific deferredImports type checking > should report separate diagnostics for multiple deferred directives on the same element",
        options: r"{}",
        files: &[
            (
                "dirs.ts",
                r"
import { Directive } from '@angular/core';
@Directive({ selector: '[dirA]' })
export class DirA {}
@Directive({ selector: '[dirB]' })
export class DirB {}
",
            ),
            (
                "test.ts",
                r"
import { Component } from '@angular/core';
import { DirA, DirB } from './dirs';

@Component({
  selector: 'test-cmp',
  // @ts-ignore
  deferredImports: {
    blockA: [DirA],
    blockB: [DirB],
    blockC: [],
  },
  template: `
    @defer (name blockC) {
      <div dirA dirB></div>
    }
  `,
})
export class TestCmp {}
",
            ),
        ],
        errors: &[
            ("test.ts", (15, 7, 15), "NG8013 <div dirA dirB>"),
            ("test.ts", (15, 7, 15), "NG8013 <div dirA dirB>"),
        ],
    },
    Case {
        name: "ngtsc @defer block > block-specific deferredImports type checking > should allow the same dependency across multiple defer blocks without duplicate symbol diagnostics",
        options: r"{}",
        files: &[
            (
                "dirs.ts",
                r"
import { Directive } from '@angular/core';
@Directive({ selector: '[dirA]' })
export class DirA {}
",
            ),
            (
                "test.ts",
                r"
import { Component } from '@angular/core';
import { DirA } from './dirs';

@Component({
  selector: 'test-cmp',
  // @ts-ignore
  deferredImports: {
    blockA: [DirA],
    blockB: [DirA],
  },
  template: `
    @defer (name blockA) {
      <div dirA></div>
    }
    @defer (name blockB) {
      <div dirA></div>
    }
  `,
})
export class TestCmp {}
",
            ),
        ],
        errors: &[],
    },
    Case {
        name: "should check the value of an attribute host binding",
        options: r#"{"strictTemplates":true,"strictAttributeTypes":true,"strictDomEventTypes":true,"strictOutputEventTypes":true}"#,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: '',
  host: {'[attr.id]': 'exists + doesNotExist'},
})
export class Comp {
  exists = 'exists';
}
",
        )],
        errors: &[("test.ts", (6, 33, 12), "2339 doesNotExist")],
    },
    Case {
        name: "should check the value of a style host binding",
        options: r#"{"strictTemplates":true,"strictAttributeTypes":true,"strictDomEventTypes":true,"strictOutputEventTypes":true}"#,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: '',
  host: {'[style.color]': 'exists + doesNotExist'},
})
export class Comp {
  exists = 'exists';
}
",
        )],
        errors: &[("test.ts", (6, 37, 12), "2339 doesNotExist")],
    },
    Case {
        name: "should check the value of a class host binding",
        options: r#"{"strictTemplates":true,"strictAttributeTypes":true,"strictDomEventTypes":true,"strictOutputEventTypes":true}"#,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: '',
  host: {'[class.foo]': 'exists + doesNotExist'},
})
export class Comp {
  exists = 'exists';
}
",
        )],
        errors: &[("test.ts", (6, 35, 12), "2339 doesNotExist")],
    },
    Case {
        name: "should check the value of an animation host binding",
        options: r#"{"strictTemplates":true,"strictAttributeTypes":true,"strictDomEventTypes":true,"strictOutputEventTypes":true}"#,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: '',
  host: {'[@someAnimation]': 'exists + doesNotExist'},
})
export class Comp {
  exists = 'exists';
}
",
        )],
        errors: &[("test.ts", (6, 40, 12), "2339 doesNotExist")],
    },
    Case {
        name: "should check the value of a property host binding",
        options: r#"{"strictTemplates":true,"strictAttributeTypes":true,"strictDomEventTypes":true,"strictOutputEventTypes":true}"#,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: '',
  host: {'[id]': 'exists + doesNotExist'},
})
export class Comp {
  exists = 'exists';
}
",
        )],
        errors: &[("test.ts", (6, 28, 12), "2339 doesNotExist")],
    },
    Case {
        name: "should validate host bidings against the schema",
        options: r#"{"strictTemplates":true,"strictAttributeTypes":true,"strictDomEventTypes":true,"strictOutputEventTypes":true}"#,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: '',
  host: {'[foo]': '123'},
})
export class Comp {}
",
        )],
        errors: &[("test.ts", (6, 11, 5), "NG8002 [foo]")],
    },
    Case {
        name: "host bindings > should infer the element name from the selector",
        options: r#"{"strictTemplates":true,"strictAttributeTypes":true,"strictDomEventTypes":true,"strictOutputEventTypes":true}"#,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: '',
  selector: 'input[foo]',
  host: {'[foo]': '123'},
})
export class Comp {}
",
        )],
        errors: &[("test.ts", (7, 11, 5), "NG8002 [foo]")],
    },
    Case {
        name: "host bindings > should report if one tag name supports a property, but another one does not",
        options: r#"{"strictTemplates":true,"strictAttributeTypes":true,"strictDomEventTypes":true,"strictOutputEventTypes":true}"#,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: '',
  selector: 'input[foo], div[foo]',
  host: {'[value]': '123'},
})
export class Comp {}
",
        )],
        errors: &[("test.ts", (7, 11, 7), "NG8002 [value]")],
    },
    Case {
        name: "should check host event listeners",
        options: r#"{"strictTemplates":true,"strictAttributeTypes":true,"strictDomEventTypes":true,"strictOutputEventTypes":true}"#,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: '',
  selector: 'button[foo]',
  host: {'(click)': 'handleEvent($event)'},
})
export class Comp {
  handleEvent(event: KeyboardEvent) {}
}
",
        )],
        errors: &[("test.ts", (7, 34, 6), "2345 $event")],
    },
    Case {
        name: "should check host event listeners with a target",
        options: r#"{"strictTemplates":true,"strictAttributeTypes":true,"strictDomEventTypes":true,"strictOutputEventTypes":true}"#,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: '',
  selector: 'button[foo]',
  host: {'(document:click)': 'handleEvent($event)'},
})
export class Comp {
  handleEvent(event: KeyboardEvent) {}
}
",
        )],
        errors: &[("test.ts", (7, 43, 6), "2345 $event")],
    },
    Case {
        name: "should check @HostListener with a target",
        options: r#"{"strictTemplates":true,"strictAttributeTypes":true,"strictDomEventTypes":true,"strictOutputEventTypes":true}"#,
        files: &[(
            "test.ts",
            r"
import {Component, HostListener} from '@angular/core';

@Component({
  template: '',
  selector: 'button[foo]',
})
export class Comp {
  @HostListener('document:click', ['$event']) handleEvent(event: KeyboardEvent) {}
}
",
        )],
        errors: &[("test.ts", (9, 37, 6), "2345 $event")],
    },
    Case {
        name: "should check legacy host animation event listeners",
        options: r#"{"strictTemplates":true,"strictAttributeTypes":true,"strictDomEventTypes":true,"strictOutputEventTypes":true}"#,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: '',
  selector: 'button[foo]',
  host: {'(@someAnimation.done)': 'handleEvent()'},
})
export class Comp {
  handleEvent(event: Event) {}
}
",
        )],
        errors: &[("test.ts", (7, 36, 11), "2554 handleEvent")],
    },
    Case {
        name: "should check animation event listeners in `host` object",
        options: r#"{"strictTemplates":true,"strictAttributeTypes":true,"strictDomEventTypes":true,"strictOutputEventTypes":true}"#,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: '',
  selector: 'button[foo]',
  host: {'(animate.leave)': 'handleEvent($event)'},
})
export class Comp {
  handleEvent(event: Event) {}
}
",
        )],
        errors: &[("test.ts", (7, 42, 6), "2345 $event")],
    },
    Case {
        name: "should check animation event listeners in `@HostListener`",
        options: r#"{"strictTemplates":true,"strictAttributeTypes":true,"strictDomEventTypes":true,"strictOutputEventTypes":true}"#,
        files: &[(
            "test.ts",
            r"
import {Component, HostListener} from '@angular/core';

@Component({
  template: '',
  selector: 'button[foo]',
})
export class Comp {
  @HostListener('animate.leave', ['$event'])
  handleEvent(event: Event) {}
}
",
        )],
        errors: &[("test.ts", (9, 36, 6), "2345 $event")],
    },
    Case {
        name: "should resolve arrow function parameters in host bindings",
        options: r#"{"strictTemplates":true,"strictAttributeTypes":true,"strictDomEventTypes":true,"strictOutputEventTypes":true}"#,
        files: &[(
            "test.ts",
            r"
import {Directive} from '@angular/core';

@Directive({
  selector: 'button[dir]',
  host: {
    '[attr.id]': '((a, b) => a / b + componentProp)(6, 12)',
    '(click)': 'handle(((event) => event.target)($event))',
  },
})
export class Dir {
  componentProp = 1;
  handle(target: EventTarget | null) {}
}
",
        )],
        errors: &[],
    },
    Case {
        name: "should not leak @let from the template into the host bindings",
        options: r#"{"strictTemplates":true,"strictAttributeTypes":true,"strictDomEventTypes":true,"strictOutputEventTypes":true}"#,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  host: {'[attr.id]': 'foo + bar'},
  template: `
    @let bar = 'bar';
    {{foo + bar}}
  `,
})
export class Comp {
  foo = 'foo';
}
",
        )],
        errors: &[("test.ts", (5, 30, 3), "2339 bar")],
    },
    Case {
        name: "should not leak local reference from the template into the host bindings",
        options: r#"{"strictTemplates":true,"strictAttributeTypes":true,"strictDomEventTypes":true,"strictOutputEventTypes":true}"#,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  host: {'[attr.id]': 'foo + bar.id'},
  template: `
    <div #bar></div>
    {{foo + bar.id}}
  `,
})
export class Comp {
  foo = 'foo';
}
",
        )],
        errors: &[("test.ts", (5, 30, 3), "2339 bar")],
    },
    Case {
        name: "should be able to report diagnostics both from a static inline template and host bindings",
        options: r#"{"strictTemplates":true,"strictAttributeTypes":true,"strictDomEventTypes":true,"strictOutputEventTypes":true}"#,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: '<div>{{doesNotExistTemplate}}</div>',
  host: {'[attr.id]': 'doesNotExistHost'},
})
export class Comp {}
",
        )],
        errors: &[
            ("test.ts", (5, 21, 20), "2339 doesNotExistTemplate"),
            ("test.ts", (6, 24, 16), "2339 doesNotExistHost"),
        ],
    },
    Case {
        name: "should be able to report diagnostics both from an external template and host bindings",
        options: r#"{"strictTemplates":true,"strictAttributeTypes":true,"strictDomEventTypes":true,"strictOutputEventTypes":true}"#,
        files: &[
            (
                "template.html",
                r"
<div>{{doesNotExistTemplate}}</div>
",
            ),
            (
                "test.ts",
                r"
import {Component} from '@angular/core';

@Component({
  templateUrl: './template.html',
  host: {'[attr.id]': 'doesNotExistHost'},
})
export class Comp {}
",
            ),
        ],
        errors: &[
            ("template.html", (2, 8, 20), "2339 doesNotExistTemplate"),
            ("test.ts", (6, 24, 16), "2339 doesNotExistHost"),
        ],
    },
    Case {
        name: "should be able to report diagnostics both from a dynamic template and host bindings",
        options: r#"{"strictTemplates":true,"strictAttributeTypes":true,"strictDomEventTypes":true,"strictOutputEventTypes":true}"#,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

const templateRemainder = 'ExistTemplate}}</div>';

@Component({
  template: '<div>{{doesNot' + templateRemainder,
  host: {'[attr.id]': 'doesNotExistHost'},
})
export class Comp {}
",
        )],
        errors: &[
            ("test.ts", (7, 21, 7), "2339 doesNot"),
            ("test.ts", (8, 24, 16), "2339 doesNotExistHost"),
        ],
    },
    Case {
        name: "should check @HostBinding decorator with no arguments",
        options: r#"{"strictTemplates":true,"strictAttributeTypes":true,"strictDomEventTypes":true,"strictOutputEventTypes":true}"#,
        files: &[(
            "test.ts",
            r"
import {Component, HostBinding} from '@angular/core';

@Component({template: ''})
export class Comp {
  @HostBinding() foo = 'foo';
}
",
        )],
        errors: &[("test.ts", (6, 18, 3), "NG8002 foo")],
    },
    Case {
        name: "should check @HostBinding decorator with a string argument",
        options: r#"{"strictTemplates":true,"strictAttributeTypes":true,"strictDomEventTypes":true,"strictOutputEventTypes":true}"#,
        files: &[(
            "test.ts",
            r"
import {Component, HostBinding} from '@angular/core';

@Component({template: ''})
export class Comp {
  @HostBinding('foo') id = 'foo';
}
",
        )],
        errors: &[("test.ts", (6, 17, 3), "NG8002 foo")],
    },
    Case {
        name: "should check @HostListener decorator that does not pass enough arguments",
        options: r#"{"strictTemplates":true,"strictAttributeTypes":true,"strictDomEventTypes":true,"strictOutputEventTypes":true}"#,
        files: &[(
            "test.ts",
            r"
import {Component, HostListener} from '@angular/core';

@Component({template: ''})
export class Comp {
  @HostListener('click') handleClick(event: MouseEvent) {};
}
",
        )],
        errors: &[("test.ts", (6, 26, 11), "2554 handleClick")],
    },
    Case {
        name: "should check @HostListener decorator that passes too many arguments",
        options: r#"{"strictTemplates":true,"strictAttributeTypes":true,"strictDomEventTypes":true,"strictOutputEventTypes":true}"#,
        files: &[(
            "test.ts",
            r"
import {Component, HostListener} from '@angular/core';

@Component({template: ''})
export class Comp {
  @HostListener('click', ['$event']) handleClick() {};
}
",
        )],
        errors: &[("test.ts", (6, 28, 6), "2554 $event")],
    },
    Case {
        name: "should infer the type of @HostListener parameters",
        options: r#"{"strictTemplates":true,"strictAttributeTypes":true,"strictDomEventTypes":true,"strictOutputEventTypes":true}"#,
        files: &[(
            "test.ts",
            r"
import {Component, HostListener} from '@angular/core';

@Component({template: ''})
export class Comp {
  @HostListener('click', ['$event']) handleClick(value: string) {};
}
",
        )],
        errors: &[("test.ts", (6, 28, 6), "2345 $event")],
    },
    Case {
        name: "should ignore @HostListener parameters that are not static",
        options: r#"{"strictTemplates":true,"strictAttributeTypes":true,"strictDomEventTypes":true,"strictOutputEventTypes":true}"#,
        files: &[(
            "test.ts",
            r"
import {Component, HostListener} from '@angular/core';

const two = 'null';

@Component({template: ''})
export class Comp {
  @HostListener('click', ['1', two, '3']) handleClick(value: string) {};
}
",
        )],
        errors: &[("test.ts", (8, 32, 3), "2554 two")],
    },
    Case {
        name: "should not report host decorators on private members",
        options: r#"{"strictTemplates":true,"strictAttributeTypes":true,"strictDomEventTypes":true,"strictOutputEventTypes":true}"#,
        files: &[(
            "test.ts",
            r"
import {Component, HostBinding, HostListener} from '@angular/core';

@Component({template: ''})
export class Comp {
  @HostBinding() private id = '123';
  @HostListener('click') private handleClick() {};
}
",
        )],
        errors: &[],
    },
    Case {
        name: "host bindings > should report diagnostic on the entire expression of property binding if node contains escaped string",
        options: r#"{"strictTemplates":true,"strictAttributeTypes":true,"strictDomEventTypes":true,"strictOutputEventTypes":true}"#,
        files: &[(
            "test.ts",
            r"
import {Directive} from '@angular/core';

@Directive({
  host: {
    '[attr.id]': 'prefix + \'123\' + doesNotExist'
  },
})
export class Dir {
  prefix = 'prefix';
}
",
        )],
        errors: &[("test.ts", (6, 19, 31), r"2339 prefix + \'123\' + doesNotExist")],
    },
    Case {
        name: "host bindings > should report diagnostic on the entire expression of event binding if node contains escaped string",
        options: r#"{"strictTemplates":true,"strictAttributeTypes":true,"strictDomEventTypes":true,"strictOutputEventTypes":true}"#,
        files: &[(
            "test.ts",
            r"
import {Directive} from '@angular/core';

@Directive({
  host: {
    '(click)': 'handleClick(\'foo\')'
  },
})
export class Dir {
  handleClick(value: number) {}
}
",
        )],
        errors: &[("test.ts", (6, 17, 20), r"2345 handleClick(\'foo\')")],
    },
    Case {
        name: "host bindings > should preserve diagnostic location of nodes that occur before escaped string",
        options: r#"{"strictTemplates":true,"strictAttributeTypes":true,"strictDomEventTypes":true,"strictOutputEventTypes":true}"#,
        files: &[(
            "test.ts",
            r"
import {Directive} from '@angular/core';

@Directive({
  host: {
    '[attr.id]': 'getIdFromString(123) + \'foo\''
  },
})
export class Dir {
  getIdFromString(value: string) {
    return value;
  }
}
",
        )],
        errors: &[("test.ts", (6, 35, 3), "2345 123")],
    },
    Case {
        name: "should not check non-static host bindings",
        options: r#"{"strictTemplates":true,"strictAttributeTypes":true,"strictDomEventTypes":true,"strictOutputEventTypes":true}"#,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

const BINDINGS = {'[attr.id]': 'doesNotExist'};

@Component({
  template: '',
  host: {
    ...BINDINGS,
  }
})
export class Comp {}
",
        )],
        errors: &[],
    },
    Case {
        name: "should check host bindings on a directive",
        options: r#"{"strictTemplates":true,"strictAttributeTypes":true,"strictDomEventTypes":true,"strictOutputEventTypes":true}"#,
        files: &[(
            "dir.ts",
            r"
import {Directive, HostBinding, HostListener} from '@angular/core';

@Directive({
  selector: 'button[dir]',
  host: {
    '[attr.id]': 'exists + literalBindingDoesNotExist',
    '(click)': 'literalListenerDoesNotExist($event)',
  }
})
export class SomeDir {
  exists = 'exists';

  @HostBinding('foo') doesNotExistDecorator = 123;

  @HostListener('mousedown')
  directiveDecoratorHostListener(event: Event) {}
}
",
        )],
        errors: &[
            ("dir.ts", (7, 28, 26), "2339 literalBindingDoesNotExist"),
            ("dir.ts", (8, 17, 27), "2339 literalListenerDoesNotExist"),
            ("dir.ts", (17, 3, 30), "2554 directiveDecoratorHostListener"),
            ("dir.ts", (14, 17, 3), "NG8002 foo"),
        ],
    },
    Case {
        name: "should not check host bindings if the compiler flag is disabled",
        options: r#"{"typeCheckHostBindings":false}"#,
        files: &[(
            "test.ts",
            r"
import {Component} from '@angular/core';

@Component({
  template: '',
  host: {'[attr.id]': 'exists + doesNotExist'},
})
export class Comp {
  exists = 'exists';
}
",
        )],
        errors: &[],
    },
    Case {
        name: "host bindings > should check component listening to own output",
        options: r#"{"strictTemplates":true,"strictAttributeTypes":true,"strictDomEventTypes":true,"strictOutputEventTypes":true}"#,
        files: &[(
            "test.ts",
            r"
import {Component, Output, EventEmitter} from '@angular/core';

@Component({
  template: '',
  host: {'(customEvent)': 'expectsNumber($event)'},
})
export class Comp {
  @Output() customEvent = new EventEmitter<string>();

  expectsNumber(value: number) {}
}
",
        )],
        errors: &[("test.ts", (6, 42, 6), "2345 $event")],
    },
    Case {
        name: "should check component listening to output from host directive",
        options: r#"{"strictTemplates":true,"strictAttributeTypes":true,"strictDomEventTypes":true,"strictOutputEventTypes":true}"#,
        files: &[(
            "test.ts",
            r"
import {Component, Directive, Output, EventEmitter} from '@angular/core';

@Directive()
export class HostDir {
  @Output() customEvent = new EventEmitter<string>();
}

@Component({
  template: '',
  host: {'(alias)': 'expectsNumber($event)'},
  hostDirectives: [{directive: HostDir, outputs: ['customEvent: alias']}]
})
export class Comp {
  expectsNumber(value: number) {}
}
",
        )],
        errors: &[("test.ts", (11, 36, 6), "2345 $event")],
    },
    Case {
        name: "should check component listening to own output and from host directive",
        options: r#"{"strictTemplates":true,"strictAttributeTypes":true,"strictDomEventTypes":true,"strictOutputEventTypes":true}"#,
        files: &[(
            "test.ts",
            r"
import {Component, Directive, Output, EventEmitter} from '@angular/core';

@Directive()
export class HostDir {
  @Output() customEvent = new EventEmitter<string>();
}

@Component({
  template: '',
  host: {'(customEvent)': 'expectsNumber($event)'},
  hostDirectives: [{directive: HostDir, outputs: ['customEvent']}]
})
export class Comp {
  @Output() customEvent = new EventEmitter<boolean>();

  expectsNumber(value: number) {}
}
",
        )],
        errors: &[("test.ts", (11, 42, 6), "2345 $event"), ("test.ts", (11, 42, 6), "2345 $event")],
    },
    Case {
        name: "host bindings > should check directive listening to own output",
        options: r#"{"strictTemplates":true,"strictAttributeTypes":true,"strictDomEventTypes":true,"strictOutputEventTypes":true}"#,
        files: &[(
            "test.ts",
            r"
import {Directive, Output, EventEmitter} from '@angular/core';

@Directive({
  host: {'(customEvent)': 'expectsNumber($event)'},
})
export class Dir {
  @Output() customEvent = new EventEmitter<string>();

  expectsNumber(value: number) {}
}
",
        )],
        errors: &[("test.ts", (5, 42, 6), "2345 $event")],
    },
    Case {
        name: "should check directive listening to output from host directive",
        options: r#"{"strictTemplates":true,"strictAttributeTypes":true,"strictDomEventTypes":true,"strictOutputEventTypes":true}"#,
        files: &[(
            "test.ts",
            r"
import {Directive, Output, EventEmitter} from '@angular/core';

@Directive()
export class HostDir {
  @Output() customEvent = new EventEmitter<string>();
}

@Directive({
  host: {'(alias)': 'expectsNumber($event)'},
  hostDirectives: [{directive: HostDir, outputs: ['customEvent: alias']}]
})
export class Dir {
  expectsNumber(value: number) {}
}
",
        )],
        errors: &[("test.ts", (10, 36, 6), "2345 $event")],
    },
    Case {
        name: "should check directive listening to own output and from host directive",
        options: r#"{"strictTemplates":true,"strictAttributeTypes":true,"strictDomEventTypes":true,"strictOutputEventTypes":true}"#,
        files: &[(
            "test.ts",
            r"
import {Directive, Output, EventEmitter} from '@angular/core';

@Directive()
export class HostDir {
  @Output() customEvent = new EventEmitter<string>();
}

@Directive({
  host: {'(customEvent)': 'expectsNumber($event)'},
  hostDirectives: [{directive: HostDir, outputs: ['customEvent']}]
})
export class Dir {
  @Output() customEvent = new EventEmitter<boolean>();

  expectsNumber(value: number) {}
}
",
        )],
        errors: &[("test.ts", (10, 42, 6), "2345 $event"), ("test.ts", (10, 42, 6), "2345 $event")],
    },
    Case {
        name: "host bindings > should check generic component",
        options: r#"{"strictTemplates":true,"strictAttributeTypes":true,"strictDomEventTypes":true,"strictOutputEventTypes":true}"#,
        files: &[(
            "test.ts",
            r"
import { Component, output } from '@angular/core';

@Component({
  host: {
    '(customEvent)': 'doesNotExist()',
  },
  template: ''
})
export class App<T> {
  customEvent = output<T>();
}
",
        )],
        errors: &[("test.ts", (6, 23, 12), "2339 doesNotExist")],
    },
    Case {
        name: "initializer-based input() API > should error if a required input declares an initial value",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Directive, input} from '@angular/core';

@Directive()
export class TestDir {
  data = input.required({
    initialValue: 'bla',
  });
}
",
        )],
        errors: &[("test.ts", (7, 5, 12), "2769 initialValue")],
    },
    Case {
        name: "initializer-based input() API > should report mixed two-way binding with a signal input",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, input, Output, EventEmitter} from '@angular/core';

@Directive({selector: '[dir]'})
export class TestDir {
  value = input('hello');
  @Output() valueChange = new EventEmitter<string>();
}

@Component({
  template: `<div dir [(value)]="value"></div>`,
  imports: [TestDir],
})
export class TestComp {
  value = 1;
}
"#,
        )],
        errors: &[("test.ts", (11, 25, 5), "2322 value")],
    },
    Case {
        name: "initializer-based input() API > type checking > should work",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, input} from '@angular/core';

@Directive({
  selector: '[directiveName]',
})
export class TestDir {
  data = input(1);
}

@Component({
  template: `<div directiveName [data]="false"></div>`,
  imports: [TestDir],
})
export class TestComp {
}
"#,
        )],
        errors: &[("test.ts", (12, 34, 4), "2322 data")],
    },
    Case {
        name: "initializer-based input() API > type checking > should work with transforms",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, input} from '@angular/core';

@Directive({
  selector: '[directiveName]',
})
export class TestDir {
  data = input.required({
    transform: (v: string|number) => 'works',
  });
}

@Component({
  template: `<div directiveName [data]="false"></div>`,
  imports: [TestDir],
})
export class TestComp {
}
"#,
        )],
        errors: &[("test.ts", (14, 34, 4), "2322 data")],
    },
    Case {
        name: "initializer-based input() API > type checking > should allow text attributes for explicit signal inputs with booleanAttribute transform",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {booleanAttribute, Component, Directive, input} from '@angular/core';

@Directive({
  selector: '[directiveName]',
})
export class TestDir {
  dismissible = input<boolean>(true, {transform: booleanAttribute});
}

@Component({
  template: `
    <div directiveName [dismissible]="true"></div>
    <div directiveName dismissible="true"></div>
    <div directiveName dismissible></div>
  `,
  imports: [TestDir],
})
export class TestComp {}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "initializer-based input() API > type checking > should allow text attributes for explicit signal inputs with numberAttribute transform",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, input, numberAttribute} from '@angular/core';

@Directive({
  selector: '[directiveName]',
})
export class TestDir {
  count = input<number>(0, {transform: numberAttribute});
}

@Component({
  template: `
    <div directiveName [count]="1"></div>
    <div directiveName count="1"></div>
    <div directiveName count=""></div>
  `,
  imports: [TestDir],
})
export class TestComp {}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "initializer-based input() API > type checking > should report unset required inputs",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component, Directive, input} from '@angular/core';

@Directive({
  selector: '[directiveName]',
})
export class TestDir {
  data = input.required<boolean>();
}

@Component({
  template: `<div directiveName></div>`,
  imports: [TestDir],
})
export class TestComp {
}
",
        )],
        errors: &[("test.ts", (12, 15, 3), "NG8008 div")],
    },
    Case {
        name: "initializer-based input() API > diagnostics > should allow declaring using a `protected` field",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Directive, input} from '@angular/core';

@Directive({
  selector: '[directiveName]',
})
export class TestDir {
  protected data = input.required<boolean>();
}
",
        )],
        errors: &[],
    },
    Case {
        name: "initializer-based input() API > initializer-based model() API > should a diagnostic if a required model input declares an initial value",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Directive, model} from '@angular/core';

@Directive()
export class TestDir {
  value = model.required({
    initialValue: 'bla',
  });
}
",
        )],
        errors: &[("test.ts", (7, 5, 12), "2353 initialValue")],
    },
    Case {
        name: "initializer-based input() API > initializer-based model() API > should report if a signal getter is invoked in a two-way binding",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, model, signal} from '@angular/core';

@Directive({
  selector: '[dir]',
})
export class TestDir {
  value = model(1);
}

@Component({
  template: `<div dir [(value)]="value()"></div>`,
  imports: [TestDir],
})
export class TestComp {
  value = signal(0);
}
"#,
        )],
        errors: &[("test.ts", (12, 23, 19), r#"NG5002 [(value)]="value()""#)],
    },
    Case {
        name: "initializer-based input() API > initializer-based model() API > type checking > should check a primitive value bound to a model input",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, model} from '@angular/core';

@Directive({
  selector: '[dir]',
})
export class TestDir {
  value = model(1);
}

@Component({
  template: `<div dir [(value)]="value"></div>`,
  imports: [TestDir],
})
export class TestComp {
  value = false;
}
"#,
        )],
        errors: &[("test.ts", (12, 25, 5), "2322 value")],
    },
    Case {
        name: "initializer-based input() API > initializer-based model() API > type checking > should check a signal value bound to a model input via a two-way binding",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, model, signal} from '@angular/core';

@Directive({
  selector: '[dir]',
})
export class TestDir {
  value = model(1);
}

@Component({
  template: `<div dir [(value)]="value"></div>`,
  imports: [TestDir],
})
export class TestComp {
  value = signal(false);
}
"#,
        )],
        errors: &[("test.ts", (12, 25, 5), "2322 value")],
    },
    Case {
        name: "initializer-based input() API > initializer-based model() API > type checking > should check two-way binding of a signal to a decorator-based input/output pair",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, Input, Output, signal, EventEmitter} from '@angular/core';

@Directive({
  selector: '[dir]',
})
export class TestDir {
  @Input() value = 0;
  @Output() valueChange = new EventEmitter<number>();
}

@Component({
  template: `<div dir [(value)]="value"></div>`,
  imports: [TestDir],
})
export class TestComp {
  value = signal(false);
}
"#,
        )],
        errors: &[("test.ts", (13, 25, 5), "2322 value")],
    },
    Case {
        name: "initializer-based input() API > initializer-based model() API > type checking > should not allow a non-writable signal to be assigned to a model",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, model, input} from '@angular/core';

@Directive({
  selector: '[dir]',
})
export class TestDir {
  value = model(1);
}

@Component({
  template: `<div dir [(value)]="value"></div>`,
  imports: [TestDir],
})
export class TestComp {
  value = input(0);
}
"#,
        )],
        errors: &[("test.ts", (12, 23, 17), r#"2322 [(value)]="value""#)],
    },
    Case {
        name: "initializer-based input() API > initializer-based model() API > type checking > should allow a model signal to be bound to another model signal",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, model} from '@angular/core';

@Directive({
  selector: '[dir]',
})
export class TestDir {
  value = model(1);
}

@Component({
  template: `<div dir [(value)]="value"></div>`,
  imports: [TestDir],
})
export class TestComp {
  value = model(0);
}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "initializer-based input() API > initializer-based model() API > type checking > should check the event declared by a model input",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, model} from '@angular/core';

@Directive({
  selector: '[dir]',
})
export class TestDir {
  value = model(1);
}

@Component({
  template: `<div dir (valueChange)="acceptsString($event)"></div>`,
  imports: [TestDir],
})
export class TestComp {
  acceptsString(value: string) {}
}
"#,
        )],
        errors: &[("test.ts", (12, 52, 6), "2345 $event")],
    },
    Case {
        name: "initializer-based input() API > initializer-based model() API > type checking > should report unset required model inputs",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component, Directive, model} from '@angular/core';

@Directive({
  selector: '[dir]',
})
export class TestDir {
  value = model.required<number>();
}

@Component({
  template: `<div dir></div>`,
  imports: [TestDir],
})
export class TestComp {
}
",
        )],
        errors: &[("test.ts", (12, 15, 3), "NG8008 div")],
    },
    Case {
        name: "initializer-based input() API > initializer-based model() API > type checking > should check generic two-way model binding with a primitive value",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, model} from '@angular/core';

@Directive({
  selector: '[dir]',
})
export class TestDir<T extends {id: string}> {
  value = model.required<T>();
}

@Component({
  template: `<div dir [(value)]="value"></div>`,
  imports: [TestDir],
})
export class TestComp {
  value = {id: 1};
}
"#,
        )],
        errors: &[("test.ts", (12, 25, 5), "2322 value")],
    },
    Case {
        name: "initializer-based input() API > initializer-based model() API > type checking > should check generic two-way model binding with a signal value",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, model, signal} from '@angular/core';

@Directive({
  selector: '[dir]',
})
export class TestDir<T extends {id: string}> {
  value = model.required<T>();
}

@Component({
  template: `<div dir [(value)]="value"></div>`,
  imports: [TestDir],
})
export class TestComp {
  value = signal({id: 1});
}
"#,
        )],
        errors: &[("test.ts", (12, 25, 5), "2322 value")],
    },
    Case {
        name: "initializer-based input() API > initializer-based model() API > type checking > should report unwrapped signals assigned to a model in a one-way binding",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, model, signal} from '@angular/core';

@Directive({
  selector: '[dir]',
})
export class TestDir {
  value = model(0);
}

@Component({
  template: `<div dir [value]="value"></div>`,
  imports: [TestDir],
})
export class TestComp {
  value = signal(1);
}
"#,
        )],
        errors: &[("test.ts", (12, 23, 15), r#"2322 [value]="value""#)],
    },
    Case {
        name: "initializer-based input() API > initializer-based model() API > should allow two-way binding to a generic model input",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, model, signal} from '@angular/core';

@Directive({
  selector: '[dir]',
})
export class TestDir<T> {
  value = model.required<T>();
}

@Component({
  template: `<div dir [(value)]="value"></div>`,
  imports: [TestDir],
})
export class TestComp {
  value = signal(1);
}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "initializer-based input() API > initializer-based model() API > should widen the type of two-way bindings on supported Angular versions",
        options: r#"{"_angularCoreVersion":"17.2.0","strictTemplates":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, Input, Output, EventEmitter, signal} from '@angular/core';

@Directive({
  selector: '[dir]',
  standalone: true,
})
export class TestDir {
  @Input() value = 0;
  @Output() valueChange = new EventEmitter<number>();
}

@Component({
  standalone: true,
  template: `<div dir [(value)]="value"></div>`,
  imports: [TestDir],
})
export class TestComp {
  value = signal(1);
}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "initializer-based input() API > initializer-based model() API > should widen the type of two-way bindings on supported Angular versions (2)",
        options: r#"{"_angularCoreVersion":"17.2.0-rc.0","strictTemplates":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, Input, Output, EventEmitter, signal} from '@angular/core';

@Directive({
  selector: '[dir]',
  standalone: true,
})
export class TestDir {
  @Input() value = 0;
  @Output() valueChange = new EventEmitter<number>();
}

@Component({
  standalone: true,
  template: `<div dir [(value)]="value"></div>`,
  imports: [TestDir],
})
export class TestComp {
  value = signal(1);
}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "initializer-based input() API > initializer-based model() API > should widen the type of two-way bindings on supported Angular versions (3)",
        options: r#"{"_angularCoreVersion":"0.0.0-PLACEHOLDER","strictTemplates":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, Input, Output, EventEmitter, signal} from '@angular/core';

@Directive({
  selector: '[dir]',
  standalone: true,
})
export class TestDir {
  @Input() value = 0;
  @Output() valueChange = new EventEmitter<number>();
}

@Component({
  standalone: true,
  template: `<div dir [(value)]="value"></div>`,
  imports: [TestDir],
})
export class TestComp {
  value = signal(1);
}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "initializer-based input() API > initializer-based model() API > should widen the type of two-way bindings on supported Angular versions (4)",
        options: r#"{"_angularCoreVersion":"18.0.0","strictTemplates":true}"#,
        files: &[(
            "test.ts",
            r#"
import {Component, Directive, Input, Output, EventEmitter, signal} from '@angular/core';

@Directive({
  selector: '[dir]',
  standalone: true,
})
export class TestDir {
  @Input() value = 0;
  @Output() valueChange = new EventEmitter<number>();
}

@Component({
  standalone: true,
  template: `<div dir [(value)]="value"></div>`,
  imports: [TestDir],
})
export class TestComp {
  value = signal(1);
}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "initializer-based input() API > initializer-based model() API > diagnostics > should allow using a `protected` field",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Directive, model} from '@angular/core';

@Directive({
  selector: '[directiveName]',
})
export class TestDir {
  protected data = model.required<boolean>();
}
",
        )],
        errors: &[],
    },
    Case {
        name: "component-side > should compile a standalone component with schema support",
        options: STRICT,
        files: &[(
            "test.ts",
            r"
import {Component, NO_ERRORS_SCHEMA} from '@angular/core';

@Component({
  selector: 'test-cmp',
  template: '<is-unknown></is-unknown>',
  schemas: [NO_ERRORS_SCHEMA],
})
export class TestCmp {}
",
        )],
        errors: &[],
    },
    Case {
        name: "component-side > should type-check standalone component templates",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, Input, NgModule} from '@angular/core';

@Component({
  selector: 'not-standalone',
  template: '',
  standalone: false,
})
export class NotStandaloneCmp {
  @Input() value!: string;
}

@NgModule({
  declarations: [NotStandaloneCmp],
  exports: [NotStandaloneCmp],
})
export class NotStandaloneModule {}

@Component({
  selector: 'is-standalone',
  template: '',
})
export class IsStandaloneCmp {
  @Input() value!: string;
}

@Component({
  selector: 'test-cmp',
  imports: [NotStandaloneModule, IsStandaloneCmp],
  template: '<not-standalone [value]="3"></not-standalone><is-standalone [value]="true"></is-standalone>',
})
export class TestCmp {}
"#,
        )],
        errors: &[("test.ts", (30, 31, 5), "2322 value"), ("test.ts", (30, 75, 5), "2322 value")],
    },
    Case {
        name: "component-side > should handle a forwardRef used inside `imports`",
        options: STRICT,
        files: &[(
            "test.ts",
            r#"
import {Component, forwardRef} from '@angular/core';

@Component({
  selector: 'test',
  imports: [forwardRef(() => StandaloneComponent)],
  template: "<other-standalone></other-standalone>"
})
export class TestComponent {
}

@Component({selector: 'other-standalone', template: ""})
export class StandaloneComponent {
}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "should allow a no-arg directive",
        options: r#"{"strictTemplates":true,"strictStandalone":true}"#,
        files: &[(
            "app.ts",
            r"
import {Directive} from '@angular/core';

@Directive()
export class TestDir {}
",
        )],
        errors: &[],
    },
    Case {
        name: "ngtsc module scopes > diagnostics > declarations > should detect when a declaration is repeated within the same module",
        options: r"{}",
        files: &[(
            "test.ts",
            r"
import {Directive, NgModule} from '@angular/core';

@Directive({
  selector: '[test]',
  standalone: false,
})
export class TestDir {}


@NgModule({
  declarations: [TestDir, TestDir],
})
export class Module {}
",
        )],
        errors: &[],
    },
    Case {
        name: "ngtsc module scopes > diagnostics > imports > should resolve an `imports` entry that references a constant resolving to a tuple of modules in a .d.ts dependency",
        options: r"{}",
        files: &[
            (
                "dep.d.ts",
                r"
import {ɵɵNgModuleDeclaration, ɵɵComponentDeclaration} from '@angular/core';
export declare class CompA {
  static ɵcmp: ɵɵComponentDeclaration<CompA, 'comp-a', never, {}, {}, never, never, true, never>;
}
export declare class ModuleA {
  static ɵmod: ɵɵNgModuleDeclaration<ModuleA, [typeof CompA], never, [typeof CompA]>;
}
export declare const FOO: readonly [typeof ModuleA];
",
            ),
            (
                "lib.d.ts",
                r"
import {ɵɵNgModuleDeclaration} from '@angular/core';
import {FOO} from './dep';
export declare class LibModule {
  static ɵmod: ɵɵNgModuleDeclaration<LibModule, never, never, typeof FOO>;
}
",
            ),
            (
                "test.ts",
                r"
import {Component, NgModule} from '@angular/core';
import {LibModule} from './lib';

@Component({
  selector: 'test-cmp',
  template: '<comp-a></comp-a>',
  standalone: false,
})
export class TestCmp {}

@NgModule({
  declarations: [TestCmp],
  imports: [LibModule],
})
export class AppModule {}
",
            ),
        ],
        errors: &[],
    },
    Case {
        name: "ngtsc module scopes > diagnostics > imports > should resolve `ReturnType<typeof Foo.forRoot>` entries from a .d.ts dependency",
        options: r"{}",
        files: &[
            (
                "dep.d.ts",
                r"
import {ɵɵNgModuleDeclaration, ɵɵComponentDeclaration, ModuleWithProviders} from '@angular/core';
export declare class CompA {
  static ɵcmp: ɵɵComponentDeclaration<CompA, 'comp-a', never, {}, {}, never, never, true, never>;
}
export declare class ModuleA {
  static ɵmod: ɵɵNgModuleDeclaration<ModuleA, [typeof CompA], never, [typeof CompA]>;
}
export declare class FooModule {
  static forRoot(): ModuleWithProviders<ModuleA>;
}
",
            ),
            (
                "lib.d.ts",
                r"
import {ɵɵNgModuleDeclaration} from '@angular/core';
import {FooModule} from './dep';
export declare class LibModule {
  static ɵmod: ɵɵNgModuleDeclaration<LibModule, never, never, [ReturnType<typeof FooModule.forRoot>]>;
}
",
            ),
            (
                "test.ts",
                r"
import {Component, NgModule} from '@angular/core';
import {LibModule} from './lib';

@Component({
  selector: 'test-cmp',
  template: '<comp-a></comp-a>',
  standalone: false,
})
export class TestCmp {}

@NgModule({
  declarations: [TestCmp],
  imports: [LibModule],
})
export class AppModule {}
",
            ),
        ],
        errors: &[],
    },
    Case {
        name: "ngtsc module scopes > diagnostics > imports > should resolve `ReturnType<typeof Foo.forRoot>` when `ModuleWithProviders` wraps an `import(...)` type",
        options: r"{}",
        files: &[
            (
                "module_a.d.ts",
                r"
import {ɵɵNgModuleDeclaration, ɵɵComponentDeclaration} from '@angular/core';
export declare class CompA {
  static ɵcmp: ɵɵComponentDeclaration<CompA, 'comp-a', never, {}, {}, never, never, true, never>;
}
export declare class ModuleA {
  static ɵmod: ɵɵNgModuleDeclaration<ModuleA, [typeof CompA], never, [typeof CompA]>;
}
",
            ),
            (
                "dep.d.ts",
                r#"
import {ModuleWithProviders} from '@angular/core';
export declare class FooModule {
  static forRoot(): ModuleWithProviders<import("./module_a").ModuleA>;
}
"#,
            ),
            (
                "lib.d.ts",
                r"
import {ɵɵNgModuleDeclaration} from '@angular/core';
import {FooModule} from './dep';
export declare class LibModule {
  static ɵmod: ɵɵNgModuleDeclaration<LibModule, never, never, [ReturnType<typeof FooModule.forRoot>]>;
}
",
            ),
            (
                "test.ts",
                r"
import {Component, NgModule} from '@angular/core';
import {LibModule} from './lib';

@Component({
  selector: 'test-cmp',
  template: '<comp-a></comp-a>',
  standalone: false,
})
export class TestCmp {}

@NgModule({
  declarations: [TestCmp],
  imports: [LibModule],
})
export class AppModule {}
",
            ),
        ],
        errors: &[],
    },
    Case {
        name: "ngtsc module scopes > diagnostics > ngtsc host directives compilation > should produce a template diagnostic if a required input from a host directive is missing",
        options: r"{}",
        files: &[(
            "test.ts",
            r"
import {Directive, Component, Input} from '@angular/core';

@Directive({standalone: true})
export class HostDir {
  @Input({alias: 'inputAlias', required: true})
  input: any;
}

@Directive({
  selector: '[dir]',
  hostDirectives: [{directive: HostDir, inputs: ['inputAlias: customAlias']}]
})
export class Dir {}

@Component({
  template: '<div dir></div>',
  imports: [Dir]
})
export class App {}
",
        )],
        errors: &[("test.ts", (17, 15, 3), "NG8008 div")],
    },
    Case {
        name: "ngtsc module scopes > diagnostics > ngtsc host directives compilation > should not produce a template diagnostic if a required input from a host directive is bound",
        options: r"{}",
        files: &[(
            "test.ts",
            r#"
import {Directive, Component, Input} from '@angular/core';

@Directive({standalone: true})
export class HostDir {
  @Input({alias: 'inputAlias', required: true})
  input: any;
}

@Directive({
  selector: '[dir]',
  hostDirectives: [{directive: HostDir, inputs: ['inputAlias: customAlias']}]
})
export class Dir {}

@Component({
  template: '<div dir [customAlias]="value"></div>',
  imports: [Dir]
})
export class App {
  value = 123;
}
"#,
        )],
        errors: &[],
    },
    Case {
        name: "ngtsc module scopes > diagnostics > ngtsc host directives compilation > de-duplication > should expose original inputs if a directive matches both as a host directive and through the template",
        options: r"{}",
        files: &[(
            "test.ts",
            r#"
import {Directive, Component, Input} from '@angular/core';

@Directive({selector: '[dir]'})
export class HostDir {
  @Input() value = 0;
  @Input({alias: 'otherAlias'}) other = false;
}

@Directive({
  selector: '[dir]',
  hostDirectives: [{directive: HostDir, inputs: ['value: valueAlias']}]
})
export class Dir {}

@Component({
  selector: 'my-comp',
  template: '<div dir [value]="greeting" [valueAlias]="greeting" [otherAlias]="greeting"></div>',
  imports: [HostDir, Dir]
})
export class App {
  greeting = 'hi';
}
"#,
        )],
        errors: &[
            ("test.ts", (18, 24, 5), "2322 value"),
            ("test.ts", (18, 67, 10), "2322 otherAlias"),
            ("test.ts", (18, 42, 23), r#"NG8002 [valueAlias]="greeting""#),
        ],
    },
    Case {
        name: "ngtsc module scopes > diagnostics > ngtsc host directives compilation > de-duplication > should expose original outputs if a directive matches both as a host directive and through the template",
        options: r"{}",
        files: &[(
            "test.ts",
            r#"
import {Directive, Component, Output, EventEmitter} from '@angular/core';

@Directive({selector: '[dir]'})
export class HostDir {
  @Output() eventOne = new EventEmitter<number>();
  @Output('twoAlias') eventTwo = new EventEmitter<boolean>();
}

@Directive({
  selector: '[dir]',
  hostDirectives: [{directive: HostDir, outputs: ['eventOne: oneAlias']}]
})
export class Dir {}

@Component({
  selector: 'my-comp',
  template: '<div dir (eventOne)="expectsString($event)" (oneAlias)="expectsString($event)" (twoAlias)="expectsString($event)"></div>',
  imports: [HostDir, Dir]
})
export class App {
  expectsString(value: string) {}
}
"#,
        )],
        errors: &[
            ("test.ts", (18, 49, 6), "2345 $event"),
            ("test.ts", (18, 119, 6), "2345 $event"),
            ("test.ts", (18, 84, 6), "2345 $event"),
        ],
    },
    Case {
        name: "ngtsc module scopes > diagnostics > ngtsc host directives compilation > de-duplication > should combine inputs configuration if host directive is exposed multiple times with non-conflicting configurations",
        options: r"{}",
        files: &[(
            "test.ts",
            r#"
import {Directive, Component, Input} from '@angular/core';

@Directive()
export class HostDir {
  @Input() value = 0;
  @Input({alias: 'otherInput'}) other = false;
}

@Directive({
  selector: '[dir]',
  hostDirectives: [{directive: HostDir, inputs: ['value']}]
})
export class DirOne {}

@Directive({
  selector: '[dir]',
  hostDirectives: [{directive: HostDir, inputs: ['otherInput: otherAlias']}]
})
export class DirTwo {}

@Component({
  selector: 'my-comp',
  template: '<div dir [value]="greeting" [otherAlias]="greeting"></div>',
  imports: [DirOne, DirTwo]
})
export class App {
  greeting = 'hi';
}
"#,
        )],
        errors: &[
            ("test.ts", (24, 24, 5), "2322 value"),
            ("test.ts", (24, 43, 10), "2322 otherAlias"),
        ],
    },
    Case {
        name: "ngtsc module scopes > diagnostics > ngtsc host directives compilation > de-duplication > should combine inputs configuration if host directive is exposed multiple times with identical configurations",
        options: r"{}",
        files: &[(
            "test.ts",
            r#"
import {Directive, Component, Input} from '@angular/core';

@Directive()
export class HostDir {
  @Input() value = 0;
}

@Directive({
  selector: '[dir]',
  hostDirectives: [{directive: HostDir, inputs: ['value']}]
})
export class DirOne {}

@Directive({
  selector: '[dir]',
  hostDirectives: [{directive: HostDir, inputs: ['value']}]
})
export class DirTwo {}

@Component({
  selector: 'my-comp',
  template: '<div dir [value]="greeting"></div>',
  imports: [DirOne, DirTwo]
})
export class App {
  greeting = 'hi';
}
"#,
        )],
        errors: &[("test.ts", (23, 24, 5), "2322 value")],
    },
    Case {
        name: "ngtsc module scopes > diagnostics > ngtsc host directives compilation > de-duplication > should combine output configuration if host directive is exposed multiple times with non-conflicting configurations",
        options: r"{}",
        files: &[(
            "test.ts",
            r#"
import {Directive, Component, Output, EventEmitter} from '@angular/core';

@Directive()
export class HostDir {
  @Output() myEvent = new EventEmitter<number>();
  @Output('otherOutput') myOtherEvent = new EventEmitter<boolean>();
}

@Directive({
  selector: '[dir]',
  hostDirectives: [{directive: HostDir, outputs: ['myEvent']}]
})
export class DirOne {}

@Directive({
  selector: '[dir]',
  hostDirectives: [{directive: HostDir, outputs: ['otherOutput: otherAlias']}]
})
export class DirTwo {}

@Component({
  selector: 'my-comp',
  template: '<div dir (myEvent)="expectsString($event)" (otherAlias)="expectsString($event)"></div>',
  imports: [DirOne, DirTwo]
})
export class App {
  expectsString(value: string) {}
}
"#,
        )],
        errors: &[("test.ts", (24, 48, 6), "2345 $event"), ("test.ts", (24, 85, 6), "2345 $event")],
    },
    Case {
        name: "ngtsc module scopes > diagnostics > ngtsc host directives compilation > de-duplication > should combine outputs configuration if host directive is exposed multiple times with identical configurations",
        options: r"{}",
        files: &[(
            "test.ts",
            r#"
import {Directive, Component, Output, EventEmitter} from '@angular/core';

@Directive()
export class HostDir {
  @Output() myEvent = new EventEmitter<number>();
}

@Directive({
  selector: '[dir]',
  hostDirectives: [{directive: HostDir, outputs: ['myEvent']}]
})
export class DirOne {}

@Directive({
  selector: '[dir]',
  hostDirectives: [{directive: HostDir, outputs: ['myEvent']}]
})
export class DirTwo {}

@Component({
  selector: 'my-comp',
  template: '<div dir (myEvent)="expectsString($event)"></div>',
  imports: [DirOne, DirTwo]
})
export class App {
  expectsString(value: string) {}
}
"#,
        )],
        errors: &[("test.ts", (23, 48, 6), "2345 $event")],
    },
    Case {
        name: "ngtsc module scopes > diagnostics > ngtsc host directives compilation > validations > should not produce a diagnostic if a host directive input aliases to the same name",
        options: r"{}",
        files: &[(
            "test.ts",
            r"
import {Directive, Input} from '@angular/core';

@Directive({selector: '[host-dir]'})
export class HostDir {
  @Input('color') color?: string;
}

@Directive({
  selector: '[dir]',
  hostDirectives: [{directive: HostDir, inputs: ['color: buttonColor']}]
})
export class Dir {}
",
        )],
        errors: &[],
    },
    Case {
        name: "ngtsc module scopes > diagnostics > ngtsc host directives compilation > validations > should not produce a diagnostic if a host directive output aliases to the same name",
        options: r"{}",
        files: &[(
            "test.ts",
            r"
import {Directive, Output, EventEmitter} from '@angular/core';

@Directive({selector: '[host-dir]'})
export class HostDir {
  @Output('clicked') clicked = new EventEmitter();
}

@Directive({
  selector: '[dir]',
  hostDirectives: [{directive: HostDir, outputs: ['clicked: wasClicked']}]
})
export class Dir {}
",
        )],
        errors: &[],
    },
    Case {
        name: "ngtsc module scopes > diagnostics > ngtsc host directives compilation > validations > should not produce required input diagnostic when exposed through alias",
        options: r"{}",
        files: &[(
            "test.ts",
            r"
import {Directive, Component, Input} from '@angular/core';

@Directive({selector: '[dir-a]'})
export class HostDir {
  @Input({required: true, alias: 'inputAlias'}) input: any;
}

@Component({
  selector: 'my-comp',
  template: '',
  hostDirectives: [{directive: HostDir, inputs: ['inputAlias']}]
})
export class MyComp {}
",
        )],
        errors: &[],
    },
    Case {
        name: "ngtsc module scopes > diagnostics > ngtsc host directives compilation > validations > should not produce required input diagnostic when exposed through alias to another alias",
        options: r"{}",
        files: &[(
            "test.ts",
            r"
import {Directive, Component, Input} from '@angular/core';

@Directive({selector: '[dir-a]'})
export class HostDir {
  @Input({required: true, alias: 'inputAlias'}) input: any;
}

@Component({
  selector: 'my-comp',
  template: '',
  hostDirectives: [{directive: HostDir, inputs: ['inputAlias: customAlias']}]
})
export class MyComp {}
",
        )],
        errors: &[],
    },
    Case {
        name: "ngtsc module scopes > diagnostics > ngtsc host directives compilation > validations > should not produce a diagnostic when exposing an aliased binding",
        options: r"{}",
        files: &[(
            "test.ts",
            r"
import {Directive, EventEmitter} from '@angular/core';

@Directive({
  outputs: ['opened: triggerOpened'],
  selector: '[trigger]',
})
export class Trigger {
  opened = new EventEmitter();
}

@Directive({
  selector: '[host]',
  hostDirectives: [{directive: Trigger, outputs: ['triggerOpened']}]
})
export class Host {}
",
        )],
        errors: &[],
    },
    Case {
        name: "ngtsc module scopes > diagnostics > ngtsc host directives compilation > validations > should not produce a diagnostic when exposing an inherited aliased binding",
        options: r"{}",
        files: &[(
            "test.ts",
            r"
import {Directive, EventEmitter} from '@angular/core';

@Directive({standalone: true})
export abstract class Base {
  opened = new EventEmitter();
}

@Directive({
  outputs: ['opened: triggerOpened'],
  selector: '[trigger]',
})
export class Trigger extends Base {}

@Directive({
  selector: '[host]',
  hostDirectives: [{directive: Trigger, outputs: ['triggerOpened: hostOpened']}]
})
export class Host {}
",
        )],
        errors: &[],
    },
    Case {
        name: "ngtsc module scopes > diagnostics > ngtsc host directives compilation > validations > should produce a diagnostic if an input is exposed under multiple names in a chain of host directives",
        options: r"{}",
        files: &[(
            "test.ts",
            r"
import {Directive, Component, Input} from '@angular/core';

@Directive()
export class DuplicateHostDir {
  @Input() inp: any;
}

@Directive({hostDirectives: [{directive: DuplicateHostDir, inputs: ['inp: alias']}]})
export class HostOne {}

@Directive({hostDirectives: [HostOne, {directive: DuplicateHostDir, inputs: ['inp']}]})
export class HostTwo {}

@Directive({
  selector: '[dir]',
  hostDirectives: [HostTwo, {directive: DuplicateHostDir, inputs: ['inp: alias2']}],
})
export class Dir {}

@Component({
  template: '<div dir></div>',
  imports: [Dir],
})
export class App {}
",
        )],
        errors: &[("test.ts", (22, 15, 3), "NG8024 div")],
    },
    Case {
        name: "ngtsc module scopes > diagnostics > ngtsc host directives compilation > validations > should produce a diagnostic if an aliased input is exposed under multiple names in a chain of host directives",
        options: r"{}",
        files: &[(
            "test.ts",
            r"
import {Directive, Component, Input} from '@angular/core';

@Directive()
export class DuplicateHostDir {
  @Input({alias: 'foo'}) inp: any;
}

@Directive({hostDirectives: [{directive: DuplicateHostDir, inputs: ['foo']}]})
export class HostDir {}

@Directive({
  selector: '[dir]',
  hostDirectives: [HostDir, {directive: DuplicateHostDir, inputs: ['foo: alias']}],
})
export class Dir {}

@Component({
  template: '<div dir></div>',
  imports: [Dir],
})
export class App {}
",
        )],
        errors: &[("test.ts", (19, 15, 3), "NG8024 div")],
    },
    Case {
        name: "ngtsc module scopes > diagnostics > ngtsc host directives compilation > validations > should produce a diagnostic if an output is exposed under multiple names in a chain of host directives",
        options: r"{}",
        files: &[(
            "test.ts",
            r"
import {Directive, Component, Output, EventEmitter} from '@angular/core';

@Directive()
export class DuplicateHostDir {
  @Output() myEvent = new EventEmitter<void>();
}

@Directive({hostDirectives: [{directive: DuplicateHostDir, outputs: ['myEvent']}]})
export class HostDir {}

@Directive({
  selector: '[dir]',
  hostDirectives: [HostDir, {directive: DuplicateHostDir, outputs: ['myEvent: alias']}],
})
export class Dir {}

@Component({
  template: '<div dir></div>',
  imports: [Dir],
})
export class App {}
",
        )],
        errors: &[("test.ts", (19, 15, 3), "NG8024 div")],
    },
    Case {
        name: "ngtsc module scopes > diagnostics > ngtsc host directives compilation > validations > should produce a diagnostic if an aliased output is exposed under multiple names in a chain of host directives",
        options: r"{}",
        files: &[(
            "test.ts",
            r"
import {Directive, Component, Output, EventEmitter} from '@angular/core';

@Directive()
export class DuplicateHostDir {
  @Output('foo') myEvent = new EventEmitter<void>();
}

@Directive({hostDirectives: [{directive: DuplicateHostDir, outputs: ['foo']}]})
export class HostDir {}

@Directive({
  selector: '[dir]',
  hostDirectives: [HostDir, {directive: DuplicateHostDir, outputs: ['foo: alias']}],
})
export class Dir {}

@Component({
  template: '<div dir></div>',
  imports: [Dir],
})
export class App {}
",
        )],
        errors: &[("test.ts", (19, 15, 3), "NG8024 div")],
    },
];
