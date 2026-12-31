//! Problems of stylesheets and HTML, and their fixes.

use tsrs_core::collections::OrderedMap;
use tsrs_lsproto::{self as lsproto, CodeActionKind, DiagnosticSeverity};
use web_index::FileKind;
use web_syntax::Span;
use web_syntax::css::{self, Dialect, WordKind};
use web_syntax::markup::{self, Language};

use crate::Workspace;
use crate::color::NAMED;
use crate::data;
use crate::document::Document;
use crate::features::language_id;

/// How many names a fix suggests for a misspelled one.
const MAX_SUGGESTIONS: usize = 3;

const UNITS: &str = "px rem em ex rex cap rcap ch rch ic ric lh rlh vw svw lvw dvw vh svh lvh dvh vi svi lvi dvi vb \
                     svb lvb dvb vmin svmin lvmin dvmin vmax svmax lvmax dvmax cqw cqh cqi cqb cqmin cqmax cm mm q in \
                     pc pt deg grad rad turn s ms hz khz dpi dpcm dppx x fr db st";

/// Values every property takes.
const GLOBAL_VALUES: &str = "inherit initial unset revert revert-layer";

/// Values the table lacks for some of their properties.
const VALUES: &str = "start end left right center top bottom inline-grid inline-flex inline-table flow-root contents \
                      grid flex block inline ruby math normal none auto clip hidden visible scroll stretch baseline \
                      safe unsafe self-start self-end flex-start flex-end middle all both static sticky fixed";

const SYSTEM_COLORS: &str = "currentcolor transparent accentcolor accentcolortext activetext buttonborder buttonface \
                             buttontext canvas canvastext field fieldtext graytext highlight highlighttext linktext \
                             mark marktext selecteditem selecteditemtext visitedtext activeborder activecaption \
                             appworkspace background buttonhighlight buttonshadow captiontext inactiveborder \
                             inactivecaption inactivecaptiontext infobackground infotext menu menutext scrollbar \
                             threeddarkshadow threedface threedhighlight threedlightshadow threedshadow window \
                             windowframe windowtext";

/// At-rules the table lacks: of Sass, of tools for CSS and those in `@page` and `@font-feature-values`.
const AT_RULES: &str = "at-root warn content else function color-profile mixin apply tailwind layer screen variants \
                        responsive config plugin source utility variant custom-variant theme reference custom-media \
                        custom-selector define-mixin add-mixin mixin-content nest value extend include if each for \
                        while return top-left-corner top-left top-center top-right top-right-corner bottom-left-corner \
                        bottom-left bottom-center bottom-right bottom-right-corner left-top left-middle left-bottom \
                        right-top right-middle right-bottom stylistic historical-forms styleset character-variant \
                        swash ornaments annotation viewport unocss import-glob position-try function result";

/// Pseudo-classes and elements the table lacks: those of frameworks and tools, and new ones.
const PSEUDO: &str = "deep v-deep v-slotted v-global slotted global local export import ng-deep extend nth-col \
                      nth-last-col heading interest-source interest-target target-before target-after column \
                      search-text scroll-button checkmark before after first-letter first-line contains external \
                      snapped has-slotted interest-button current target-text unresolved cue backdrop";

/// Elements that end without a closing tag.
const OPTIONAL_END: &str =
    "html head body li p dt dd td th tr thead tbody tfoot option optgroup colgroup caption rt rp";

pub struct Problem {
    pub span: Span,
    pub severity: DiagnosticSeverity,
    pub message: String,
    pub source: &'static str,
    pub code: Option<&'static str>,
    /// Other places that have to do with it, with what is there.
    pub related: Vec<(String, Span)>,
    /// Each with its title and what to write in place of ranges.
    pub fixes: Vec<(String, Vec<(Span, String)>)>,
}

impl Problem {
    pub fn new(
        span: Span,
        severity: DiagnosticSeverity,
        message: String,
        source: &'static str,
    ) -> Problem {
        Problem {
            span,
            severity,
            message,
            source,
            code: None,
            related: Vec::new(),
            fixes: Vec::new(),
        }
    }
}

fn has_word(list: &str, word: &str) -> bool {
    list.split_ascii_whitespace().any(|known| known == word)
}

/// The number of letters to change, add, remove or swap; at most `limit` + 1.
fn distance(a: &str, b: &str, limit: usize) -> usize {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len().abs_diff(b.len()) > limit {
        return limit + 1;
    }
    let mut before: Vec<usize> = Vec::new();
    let mut previous: Vec<usize> = (0..=b.len()).collect();
    for i in 0..a.len() {
        let mut row = vec![i + 1];
        for j in 0..b.len() {
            let mut cost =
                (previous[j] + usize::from(a[i] != b[j])).min(previous[j + 1] + 1).min(row[j] + 1);
            if i > 0 && j > 0 && a[i] == b[j - 1] && a[i - 1] == b[j] {
                cost = cost.min(before[j - 1] + 1);
            }
            row.push(cost);
        }
        before = std::mem::replace(&mut previous, row);
    }
    previous[b.len()]
}

/// The names most like a misspelled one.
fn similar<'a>(name: &str, names: impl Iterator<Item = &'a str>) -> Vec<&'a str> {
    let limit = if name.len() < 4 { 1 } else { 2 };
    let mut found: Vec<(usize, &str)> = names
        .filter(|known| !known.starts_with('-') || name.starts_with('-'))
        .map(|known| known.trim_end_matches("()"))
        .map(|known| (distance(name, known, limit), known))
        .filter(|&(distance, _)| distance <= limit)
        .collect();
    found.sort_unstable();
    found.dedup();
    found.into_iter().take(MAX_SUGGESTIONS).map(|(_, name)| name).collect()
}

struct Check<'a> {
    source: &'a str,
    /// Where the source starts in the document.
    offset: u32,
    dialect: Dialect,
    found: &'a mut Vec<Problem>,
}

impl Check<'_> {
    fn unknown<'n>(&mut self, span: Span, what: &str, names: impl Iterator<Item = &'n str>) {
        let name = span.text(self.source);
        let lower = name.trim_start_matches('@').to_ascii_lowercase();
        let sigil = if name.starts_with('@') { "@" } else { "" };
        let span = span.shifted(self.offset);
        let fixes = similar(&lower, names)
            .into_iter()
            .map(|other| {
                (format!("Change to '{sigil}{other}'"), vec![(span, format!("{sigil}{other}"))])
            })
            .collect();
        let message = format!("Unknown {what} '{name}'.");
        let source = language_id(self.dialect);
        self.found.push(Problem {
            fixes,
            ..Problem::new(span, DiagnosticSeverity::WARNING, message, source)
        });
    }

    fn run(&mut self, is_attribute: bool) {
        let checked = css::check(self.source, self.dialect, is_attribute);
        for error in &checked.errors {
            let span = error.span.shifted(self.offset);
            let fixes = match error.message {
                "';' expected." => {
                    let end = Span { start: span.end, end: span.end };
                    vec![("Add ';'".to_string(), vec![(end, ";".to_string())])]
                }
                "'important' expected." => {
                    vec![(
                        "Change to 'important'".to_string(),
                        vec![(span, "important".to_string())],
                    )]
                }
                _ => Vec::new(),
            };
            let source = language_id(self.dialect);
            self.found.push(Problem {
                fixes,
                ..Problem::new(span, DiagnosticSeverity::ERROR, error.message.to_string(), source)
            });
        }
        for word in &checked.words {
            self.word(word.kind, word.span);
        }
    }

    fn word(&mut self, kind: WordKind, span: Span) {
        let css = data::css();
        let name = span.text(self.source).to_ascii_lowercase();
        // The names of one browser, or of a hack.
        let is_private = name.starts_with(['-', '_']) || name.contains('\\');
        match kind {
            WordKind::Property if !css.is_property(&name) => {
                self.unknown(span, "property", css.properties.iter().map(|p| p.item.name));
            }
            WordKind::AtRule => {
                let name = name.trim_start_matches('@');
                let is_sass = self.dialect == Dialect::Scss;
                let names = || {
                    let sass = data::SCSS_AT_RULES.iter().copied();
                    css.at_rules.iter().map(|rule| rule.name).chain(sass.filter(move |_| is_sass))
                };
                if !name.starts_with('-')
                    && !has_word(AT_RULES, name)
                    && !names().any(|known| known == name)
                {
                    self.unknown(span, "at-rule", names());
                }
            }
            WordKind::PseudoClass | WordKind::PseudoElement if !is_private => {
                let all = || css.pseudo_classes.iter().chain(&css.pseudo_elements);
                if !has_word(PSEUDO, &name)
                    && !all().any(|known| known.name.trim_end_matches("()") == name)
                {
                    let is_class = kind == WordKind::PseudoClass;
                    let list = if is_class { &css.pseudo_classes } else { &css.pseudo_elements };
                    let what = if is_class { "pseudo-class" } else { "pseudo-element" };
                    self.unknown(span, what, list.iter().map(|known| known.name));
                }
            }
            WordKind::Unit if !has_word(UNITS, &name) => {
                self.unknown(span, "unit", UNITS.split_ascii_whitespace());
            }
            WordKind::Color => {
                let digits = &name[1..];
                if !matches!(digits.len(), 3 | 4 | 6 | 8)
                    || !digits.bytes().all(|b| b.is_ascii_hexdigit())
                {
                    self.found.push(Problem::new(
                        span.shifted(self.offset),
                        DiagnosticSeverity::ERROR,
                        "A color has 3, 4, 6 or 8 hexadecimal digits.".to_string(),
                        language_id(self.dialect),
                    ));
                }
            }
            WordKind::Keyword { property } if !is_private => {
                let property = property.text(self.source).to_ascii_lowercase();
                let Some(property) = css.property(&property) else {
                    return;
                };
                let is_color = property.is_only("color");
                if !is_color && (!property.is_only("enum") || property.values.is_empty())
                    || property.item.name.starts_with('-')
                {
                    return;
                }
                let colors = NAMED.split_ascii_whitespace().step_by(2);
                let names: Vec<&str> = property
                    .values
                    .iter()
                    .map(|value| value.name)
                    .chain(colors.filter(|_| is_color))
                    .collect();
                // The table lacks some values: without a similar one this can be one of those.
                if !is_color
                    && (has_word(VALUES, &name) || similar(&name, names.iter().copied()).is_empty())
                {
                    return;
                }
                let is_known = has_word(GLOBAL_VALUES, &name)
                    || is_color && has_word(SYSTEM_COLORS, &name)
                    || names.iter().any(|known| known.eq_ignore_ascii_case(&name));
                if !is_known {
                    self.unknown(span, if is_color { "color" } else { "value" }, names.into_iter());
                }
            }
            WordKind::EmptyRule => self.found.push(Problem::new(
                span.shifted(self.offset),
                DiagnosticSeverity::HINT,
                "The rule is empty.".to_string(),
                language_id(self.dialect),
            )),
            _ => {}
        }
    }
}

fn problems(document: &Document) -> Vec<Problem> {
    let mut found = Vec::new();
    let text = &*document.text;
    let mut check = |source: &str, offset: u32, dialect: Dialect, is_attribute: bool| {
        // A template that something else fills in.
        if ["${", "{{", "{%", "<%", "<?"].iter().any(|mark| source.contains(mark)) {
            return;
        }
        Check { source, offset, dialect, found: &mut found }.run(is_attribute);
    };
    match document.kind {
        FileKind::Style(dialect) => check(text, 0, dialect, false),
        FileKind::Script => {}
        FileKind::Markup => {
            for style in web_syntax::html::parse(text).styles {
                check(style.content.text(text), style.content.start, style.dialect, false);
            }
            let Some(language) = document.language else {
                return found;
            };
            let tree = markup::parse(text, language);
            for element in &tree.elements {
                for attribute in &element.attributes {
                    if attribute.name.text(text) == "style"
                        && let Some(value) = attribute.value
                        // An expression, or a character reference.
                        && !value.text(text).contains(['{', '}', '&', '<', '$'])
                    {
                        check(value.text(text), value.start, Dialect::Css, true);
                    }
                }
            }
            if language == Language::Html {
                tags(text, &tree, &mut found);
            }
        }
    }
    found
}

fn tags(text: &str, tree: &markup::Tree, found: &mut Vec<Problem>) {
    let mut add = |span: Span, message: String| {
        found.push(Problem::new(span, DiagnosticSeverity::WARNING, message, "html"));
    };
    for element in &tree.elements {
        let tag = element.tag.text(text);
        if element.close.is_none()
            && !element.is_self_closing
            && element.open.text(text).ends_with('>')
            && !markup::is_void(tag)
            && !has_word(OPTIONAL_END, &tag.to_ascii_lowercase())
        {
            add(element.tag, format!("'<{tag}>' is not closed."));
        }
    }
    for &close in &tree.stray {
        add(close, format!("'</{}>' closes nothing.", close.text(text)));
    }
}

fn all_problems(workspace: &Workspace, document: &Document) -> Vec<Problem> {
    let mut found = problems(document);
    found.extend(workspace.utility_problems(document));
    found
}

pub fn diagnostics(workspace: &Workspace, document: &Document) -> Vec<lsproto::Diagnostic> {
    let problems = all_problems(workspace, document);
    problems.iter().map(|problem| to_diagnostic(document, problem)).collect()
}

fn to_diagnostic(document: &Document, problem: &Problem) -> lsproto::Diagnostic {
    lsproto::Diagnostic {
        range: document.range(problem.span),
        severity: Some(problem.severity),
        code: problem.code.map(|code| lsproto::IntegerOrString {
            string: Some(code.to_string()),
            ..Default::default()
        }),
        source: Some(problem.source.to_string()),
        related_information: (!problem.related.is_empty()).then(|| {
            let places = problem.related.iter().map(|(message, span)| {
                lsproto::DiagnosticRelatedInformation {
                    location: document.location(*span),
                    message: message.clone(),
                }
            });
            places.collect()
        }),
        message: lsproto::StringOrMarkupContent {
            string: Some(problem.message.clone()),
            ..Default::default()
        },
        ..Default::default()
    }
}

/// The fixes for the problems in the range.
pub fn fixes(
    workspace: &Workspace,
    document: &Document,
    range: lsproto::Range,
    only: Option<&[CodeActionKind]>,
) -> Vec<lsproto::CommandOrCodeAction> {
    let kind = CodeActionKind::QUICK_FIX;
    if only.is_some_and(|only| !only.is_empty() && !only.iter().any(|asked| asked.contains(kind))) {
        return Vec::new();
    }
    let (start, end) = (document.offset(range.start), document.offset(range.end));
    let mut actions = Vec::new();
    for problem in all_problems(workspace, document) {
        if problem.span.start > end || problem.span.end < start {
            continue;
        }
        let diagnostic = to_diagnostic(document, &problem);
        let count = problem.fixes.len();
        for (title, edits) in problem.fixes {
            let edits = edits.into_iter().map(|(span, new_text)| lsproto::TextEdit {
                range: document.range(span),
                new_text,
            });
            let mut changes = OrderedMap::default();
            changes.insert(document.uri(), edits.collect());
            actions.push(lsproto::CommandOrCodeAction {
                code_action: Some(lsproto::CodeAction {
                    title,
                    kind: Some(kind),
                    diagnostics: Some(vec![diagnostic.clone()]),
                    is_preferred: (count == 1).then_some(true),
                    edit: Some(lsproto::WorkspaceEdit {
                        changes: Some(changes),
                        ..Default::default()
                    }),
                    ..Default::default()
                }),
                ..Default::default()
            });
        }
    }
    actions
}
