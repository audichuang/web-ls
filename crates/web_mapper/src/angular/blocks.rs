//! The rules that Angular has for `@let` and the blocks of the control flow, which are not those of the TypeScript that
//! templates become.
//!
//! What depends on types is left to that code: whether a list can be iterated, or a `@switch` has all cases. What a name
//! stands for and how blocks are put together Angular knows before there are types (`t2_binder.ts`,
//! `r3_control_flow.ts` and `r3_deferred_blocks.ts` in `packages/compiler/src/render3`), and so do these.

use rustc_hash::{FxHashMap, FxHashSet};
use tsrs_ast as ast;
use tsrs_core::ScriptKind;

use super::{
    Expression, KEYWORDS, Variable, Writer, bound, exported_name, is_html_attribute, is_word,
    keyword_names, pipes_of, reference_name, split_top_level, without_parentheses,
};
use crate::angular_html::{Element, Node};
use crate::code::Span;
use crate::expression::is_identifier;
use crate::scope::free_names;
use crate::{Options, with_syntax_tree};

/// A mistake that Angular reports itself, by its `NG` code.
pub struct Problem {
    pub span: Span,
    pub code: i32,
    pub message: String,
    /// Whether Angular only looks for it with `Options::FULL`.
    is_in_view: bool,
}

const SYNTAX: i32 = 5002;
const DUPLICATE_VARIABLE: i32 = 8006;
const TRACK_ACCESS: i32 = 8009;
const TRIGGER_REFERENCE: i32 = 8010;
const LET_WRITE: i32 = 8015;
const LET_BEFORE_DEFINITION: i32 = 8016;
const LET_CONFLICT: i32 = 8017;
const TRIGGER_WITHOUT_PLACEHOLDER: i32 = 8019;
const TRIGGER_PLACEHOLDER: i32 = 8020;

/// What Angular declares in each `@for`.
pub(super) const LOOP_VARIABLES: [&str; 6] =
    ["$index", "$first", "$last", "$even", "$odd", "$count"];

/// What a name in a template stands for.
#[derive(Clone, Copy)]
pub(super) enum Entity {
    /// And whether it is the item or the index of a loop.
    Variable { is_key: bool },
    /// `#name`, and whether it is on an element, which can be a trigger of `@defer`. Its type can be unknown here, unless
    /// it `is_any` for Angular, too.
    Reference { is_element: bool, is_any: bool },
    /// `@let name`, and whether the position is after it.
    Let { is_defined: bool },
}

/// The names that a block or a template declares. The first one with a name has it.
#[derive(Clone, Default)]
pub(super) struct Scope<'a> {
    names: FxHashMap<&'a str, Entity>,
    /// Those that `track` can use.
    keys: Vec<&'a str>,
    /// The view it is a part of. `@defer` has names of its own, but Angular checks it with what is around it.
    view: usize,
    is_in_view: bool,
}

/// What Angular has found in the template so far.
#[derive(Default)]
pub(super) struct Found<'a> {
    pub problems: Vec<Problem>,
    views: usize,
    /// The first `@let` of each name in a view, and the other names of views.
    lets: Vec<((usize, &'a str), Span, bool)>,
    let_names: FxHashSet<(usize, &'a str)>,
    others: FxHashSet<(usize, &'a str)>,
}

/// A `#name` or `@let name`, where the template has it.
enum Declaration<'n> {
    Reference { element: &'n Element, name: Span, value: Option<Span>, is_twice: bool },
    Let { name: Span, value: Span, whole: Span },
}

/// `name` and `value` in `@let name = value`.
fn let_parts(source: &str, parameters: Option<Span>) -> Option<(Span, Span)> {
    let span = parameters?;
    let equals = span.start + span.text(source).find('=')? as u32;
    let name = Span { start: span.start, end: equals }.trimmed(source);
    is_identifier(name.text(source)).then_some((name, Span { start: equals + 1, end: span.end }))
}

/// What a view declares, without the views in it.
fn declarations<'n>(source: &str, nodes: &'n [Node], found: &mut Vec<Declaration<'n>>) {
    for node in nodes {
        match node {
            Node::Element(element) => {
                let tag = element.tag.text(source);
                let is_view =
                    element.attributes.iter().any(|(name, _)| name.text(source).starts_with('*'));
                if !is_view && tag != "ng-content" {
                    references(source, element, found);
                }
                if !is_view && !matches!(tag, "ng-template" | "ng-content") {
                    declarations(source, element.bound_children(), found);
                }
            }
            Node::Block { name: "let", head, parameters, .. } => {
                if let Some((name, value)) = let_parts(source, *parameters) {
                    found.push(Declaration::Let { name, value, whole: *head });
                }
            }
            _ => {}
        }
    }
}

fn references<'n>(source: &str, element: &'n Element, found: &mut Vec<Declaration<'n>>) {
    let mut names = Vec::new();
    for &(name, value) in &element.attributes {
        if let Some(own) = reference_name(name.text(source)) {
            let is_twice = names.contains(&own);
            names.push(own);
            let name = Span { start: name.end - own.len() as u32, end: name.end };
            found.push(Declaration::Reference { element, name, value, is_twice });
        }
    }
}

/// Where the values start of inputs that need the element they are of: `<app-rows #rows [items]="rows.data">`, also by way
/// of others. `found` has the declarations that count, one for each name.
fn circular(source: &str, found: &[&Declaration]) -> FxHashSet<u32> {
    let mut places = FxHashMap::default();
    for (index, declaration) in found.iter().enumerate() {
        let (Declaration::Reference { name, .. } | Declaration::Let { name, .. }) = declaration;
        places.insert(name.text(source), index);
    }
    // The values of each, with the declarations that they use.
    let uses = found.iter().map(|declaration| {
        let values = match declaration {
            Declaration::Reference { element, .. } => {
                let inputs = element.attributes.iter().filter(|(name, _)| {
                    bound(name.text(source)).is_some_and(|(key, _)| !key.contains(['.', '@']))
                });
                let is_plain = !element.tag.text(source).contains('-');
                let is_native = |name: Span| {
                    is_plain
                        && bound(name.text(source)).is_some_and(|(key, _)| is_html_attribute(key))
                };
                let inputs = inputs.filter_map(|&(name, value)| Some((value?, is_native(name))));
                inputs.collect()
            }
            Declaration::Let { value, .. } => vec![(*value, false)],
        };
        let uses = values.into_iter().map(|(value, is_native)| {
            let mut names = Vec::new();
            // Whether they are names, and not those of parameters or members, takes a parser.
            if value.text(source).split(|c| !is_word(c)).any(|word| places.contains_key(word)) {
                used_names(source, &pipes_of(source, value), &mut names);
            }
            let used = names.iter().filter_map(|(name, ..)| places.get(name.text(source)).copied());
            (value.start, is_native, used.collect())
        });
        uses.collect()
    });
    let mut uses: Vec<Vec<(u32, bool, Vec<usize>)>> = uses.collect();
    let place = |index: usize| match found[index] {
        Declaration::Reference { element, .. } => Some(element.tag.start),
        Declaration::Let { .. } => None,
    };
    let mut result = FxHashSet::default();
    // Those that are most likely only properties of an element end a circle first: its type does not need them.
    for is_native in [true, false] {
        for index in (0..found.len()).filter(|&index| place(index).is_some()) {
            for at in 0..uses[index].len() {
                let (start, is_own, used) = &uses[index][at];
                if *is_own != is_native {
                    continue;
                }
                let start = *start;
                let mut seen = vec![false; found.len()];
                let mut open = used.clone();
                while let Some(next) = open.pop() {
                    if place(next) == place(index) {
                        result.insert(start);
                        break;
                    }
                    if !std::mem::replace(&mut seen[next], true) {
                        open.extend(uses[next].iter().flat_map(|(.., used)| used));
                    }
                }
                if is_native && result.contains(&start) {
                    uses[index][at].2.clear();
                }
            }
        }
    }
    result
}

/// The blocks of one of these names that belong to the node before `nodes`.
fn connected<'n>(nodes: &'n [Node], names: &[&str]) -> impl Iterator<Item = &'n Node> {
    nodes.iter().take_while(|node| matches!(node, Node::Block { name, .. } if names.contains(name)))
}

/// What comes after a word and whitespace.
fn after_word(source: &str, span: Span, word: &str) -> Option<Span> {
    let rest = span.text(source).strip_prefix(word)?;
    rest.starts_with(char::is_whitespace)
        .then(|| Span { start: span.end - rest.len() as u32, end: span.end }.trimmed(source))
}

/// The names in an expression that are not those of members or of its own parameters, and whether each is the short form
/// of a property, or written to. Whatever a pipe takes is an expression of its own.
fn used_names(source: &str, expression: &Expression, found: &mut Vec<(Span, bool, bool)>) {
    let from = expression.span.start as usize;
    let text = expression.span.text(source);
    let mut code = text.as_bytes().to_vec();
    // A `@let class` is a name in Angular. `Class` is one for the parser, too.
    for (at, _) in keyword_names(text, |word| KEYWORDS.contains(&word)) {
        code[at].make_ascii_uppercase();
    }
    for pipe in &expression.pipes {
        used_names(source, &pipe.value, found);
        for argument in &pipe.arguments {
            used_names(source, argument, found);
        }
        // Nothing moves: `{ a: b | c, d }` is read as `{ a: 0    , d }`.
        let hidden = &mut code[pipe.span.start as usize - from..pipe.span.end as usize - from];
        hidden.fill(b' ');
        if let Some(first) = hidden.first_mut() {
            *first = b'0';
        }
    }
    let end = code.len() + 1;
    let code = format!("({}\n)", String::from_utf8_lossy(&code));
    with_syntax_tree("/expression", &code, ".ts", ScriptKind::TS, |file| {
        free_names(file.as_node(), &mut |free| {
            let name = free.node.text();
            let to = free.node.end().source_offset().unwrap_or_default() as usize;
            let start = to.saturating_sub(name.len());
            if start > 0 && code.get(start..to) == Some(name) && to <= end {
                let place = Span::new(from + start - 1, from + to - 1);
                found.push((place, free.is_shorthand, ast::is_assignment_target(free.node)));
            }
        });
    });
}

impl<'a> Writer<'a> {
    pub(super) fn problem(&mut self, span: Span, code: i32, message: impl Into<String>) {
        // What is `track`ed is checked with what is around the loop.
        let scope = self.scopes.iter().rev().nth(usize::from(self.is_track));
        // Problems with the syntax are there whatever is checked.
        let is_in_view = code != SYNTAX && scope.is_some_and(|scope| scope.is_in_view);
        self.found.problems.push(Problem { span, code, message: message.into(), is_in_view });
    }

    /// The problems of the template, after all of it is written.
    pub(super) fn into_problems(self) -> Vec<Problem> {
        let mut problems = self.found.problems;
        for (key, span, is_in_view) in self.found.lets {
            if self.found.others.contains(&key) {
                problems.push(conflict(key.1, span, is_in_view));
            }
        }
        let is_full = self.options.has(Options::FULL);
        problems.retain(|problem| is_full || !problem.is_in_view);
        problems.sort_by_key(|problem| (problem.span.start, problem.span.end, problem.code));
        problems.dedup_by_key(|problem| (problem.span.start, problem.span.end, problem.code));
        problems
    }

    /// Starts the names of a block or a template. The caller ends them by restoring the length of `scopes`.
    pub(super) fn open_scope(&mut self, block: &str) {
        let outer = self.scopes.last().cloned().unwrap_or_default();
        let is_part = matches!(
            block,
            "defer" | "placeholder" | "loading" | "error" | "empty" | "content" | "ng-content"
        );
        if !is_part {
            self.found.views += 1;
        }
        let is_checked =
            matches!(block, "defer" | "placeholder" | "loading" | "error" | "ng-content");
        self.scopes.push(Scope {
            names: FxHashMap::default(),
            keys: Vec::new(),
            view: if is_part { outer.view } else { self.found.views },
            is_in_view: outer.is_in_view || !is_checked,
        });
    }

    /// The names of what is in the block, unlike the one that its head has (`@if (value; as name)`), are in another view.
    pub(super) fn open_view(&mut self) {
        self.found.views += 1;
        if let Some(scope) = self.scopes.last_mut() {
            scope.view = self.found.views;
        }
    }

    /// Adds a name to the scope. Returns whether it is the first one.
    fn add(&mut self, name: &'a str, entity: Entity) -> bool {
        let Some(scope) = self.scopes.last_mut() else {
            return true;
        };
        if !matches!(entity, Entity::Let { .. }) {
            self.found.others.insert((scope.view, name));
        }
        if scope.names.contains_key(name) {
            return false;
        }
        scope.names.insert(name, entity);
        if matches!(entity, Entity::Variable { is_key: true }) {
            scope.keys.push(name);
        }
        true
    }

    /// Writes `const name` for a variable. Returns false, and writes nothing, if there is one of that name: that is the
    /// one that counts.
    pub(super) fn declare(&mut self, name: Span, is_key: bool) -> bool {
        let is_new = self.add(name.text(self.source), Entity::Variable { is_key });
        if is_new {
            self.write_name(name);
        }
        is_new
    }

    /// Adds a variable whose declaration is written by the caller.
    pub(super) fn add_variable(&mut self, name: &'a str, is_key: bool) -> bool {
        let is_new = self.add(name, Entity::Variable { is_key });
        if is_new {
            self.declared.push(name);
        }
        is_new
    }

    /// Reports the variables that an attribute declares again.
    pub(super) fn check_variables(&mut self, variables: &[Variable]) {
        for (index, variable) in variables.iter().enumerate() {
            let name = variable.name.text(self.source);
            if variables[..index].iter().any(|other| other.name.text(self.source) == name) {
                self.problem(
                    variable.whole,
                    DUPLICATE_VARIABLE,
                    format!(
                        "Cannot redeclare variable '{name}' as it was previously declared elsewhere for the same template."
                    ),
                );
            }
        }
    }

    /// Declares the `#name` and `@let` of a view, and those of the element that the view is of. A `@let` can be used in the
    /// views before it, so all of them are at the start: nothing in the view itself changes what their values are.
    pub(super) fn declarations(&mut self, own: Option<&Element>, nodes: &[Node]) {
        let mut found = Vec::new();
        if let Some(element) = own {
            references(self.source, element, &mut found);
        }
        declarations(self.source, nodes, &mut found);
        // An input can use any of them for the type parameters of a `#name`, so all are known before the first is written.
        let mut references = Vec::new();
        let mut lets = Vec::new();
        let mut counting = Vec::new();
        for declaration in &found {
            match *declaration {
                Declaration::Reference { element, name, value, is_twice } => {
                    let tag = element.tag.text(self.source);
                    let is_element = tag != "ng-template";
                    let is_any = exported_name(self.source, value).is_none()
                        && is_element
                        && (!tag.contains('-') || tag == "ng-container")
                        && !self.options.has(Options::ELEMENTS);
                    let entity = Entity::Reference { is_element, is_any };
                    let is_new = self.add(name.text(self.source), entity);
                    counting.extend(is_new.then_some(declaration));
                    // Twice in one element is a mistake.
                    if is_new || is_twice {
                        self.reserve(name);
                        references.push((element, name, value));
                    }
                }
                Declaration::Let { name, value, whole } => {
                    let text = name.text(self.source);
                    let is_new = self.add(text, Entity::Let { is_defined: false });
                    if is_new {
                        self.reserve(name);
                        counting.push(declaration);
                    }
                    lets.push((name, value, whole, is_new));
                    let (view, is_in_view) = self
                        .scopes
                        .last()
                        .map_or((0, false), |scope| (scope.view, scope.is_in_view));
                    if self.found.let_names.insert((view, text)) {
                        self.found.lets.push(((view, text), whole, is_in_view));
                    } else {
                        self.found.problems.push(conflict(text, whole, is_in_view));
                    }
                }
            }
        }
        if !references.is_empty()
            && self.options.has(Options::FULL)
            && self.options.has(Options::INPUTS)
        {
            self.circular.extend(circular(self.source, &counting));
        }
        for (element, name, value) in references {
            // The inputs of the element are read where it is.
            for &(own, _, whole, is_new) in &lets {
                if is_new {
                    self.define(own, whole.start < element.tag.start);
                }
            }
            self.reference(element, name, value);
        }
        for &(name, _, _, is_new) in &lets {
            if is_new {
                self.define(name, false);
            }
        }
        for &(name, value, _, is_new) in &lets {
            if is_new {
                self.write_name(name);
                self.code.push(" = ");
            }
            self.statement(value);
            if is_new {
                self.define(name, true);
            }
        }
        for (name, _, _, is_new) in lets {
            if is_new {
                self.define(name, false);
            }
        }
    }

    /// Notes whether the position is after a `@let`.
    fn define(&mut self, name: Span, is_after: bool) {
        let scope = self.scopes.last_mut();
        let entity = scope.and_then(|scope| scope.names.get_mut(name.text(self.source)));
        if let Some(Entity::Let { is_defined }) = entity {
            *is_defined = is_after;
        }
    }

    pub(super) fn after_let(&mut self, parameters: Option<Span>) {
        if let Some((name, _)) = let_parts(self.source, parameters) {
            self.define(name, true);
        }
    }

    /// What a name in an expression at the position stands for, and the scope that has it. None is a member of the
    /// component.
    fn resolve(&self, name: &str) -> Option<(usize, Entity)> {
        let mut scopes = self.scopes.iter().enumerate().rev();
        scopes.find_map(|(index, scope)| Some((index, *scope.names.get(name)?)))
    }

    /// Whether a name in an expression at the position is a `#name` whose type can be unknown here.
    pub(super) fn is_reference(&self, name: &str) -> bool {
        matches!(self.resolve(name), Some((_, Entity::Reference { is_any: false, .. })))
    }

    /// Whether a `@let` that is not defined yet has the name, in the same view: those inside are updated later.
    fn is_too_early(&self, (index, entity): (usize, Entity)) -> bool {
        !self.is_handler
            && matches!(entity, Entity::Let { is_defined: false })
            && self.scopes.last().is_some_and(|scope| scope.view == self.scopes[index].view)
    }

    /// Whether `track` cannot use the name.
    fn is_not_for_track(&self, (index, entity): (usize, Entity)) -> bool {
        self.is_track
            && !(index + 1 == self.scopes.len()
                && matches!(entity, Entity::Variable { is_key: true }))
    }

    /// Reports the names in an expression that Angular does not allow there. Notes those that TypeScript would report, too,
    /// with the code to put around them.
    pub(super) fn check_names(&mut self, expression: &Expression) {
        self.misused.clear();
        let span = expression.span;
        let text = span.text(self.source);
        if self.found.lets.is_empty() && !self.is_track && self.reserved.is_empty() {
            return;
        }
        let has_assignment = text.contains(['=', '+', '-']);
        let is_suspect = |name: &str| {
            self.is_reserved(name)
                || self.resolve(name).is_some_and(|found| {
                    self.is_too_early(found)
                        || self.is_not_for_track(found)
                        || has_assignment && matches!(found.1, Entity::Let { .. })
                })
        };
        if !text.split(|c| !is_word(c)).any(is_suspect) {
            return;
        }
        // Whether they are names, and not those of parameters or members, takes a parser.
        let mut names = Vec::new();
        used_names(self.source, expression, &mut names);
        for (place, is_shorthand, is_written) in names {
            let name = place.text(self.source);
            let Some(found) = self.resolve(name) else {
                continue;
            };
            if self.is_not_for_track(found) {
                let keys = self.scopes.last().into_iter().flat_map(|scope| &scope.keys);
                let keys: Vec<_> = keys.map(|name| format!("'{name}'")).collect();
                self.problem(
                    place,
                    TRACK_ACCESS,
                    format!(
                        "Cannot access '{name}' inside of a track expression. Only {} and properties on the containing component are available to this expression.",
                        keys.join(", ")
                    ),
                );
            }
            let is_early = self.is_too_early(found);
            let after = if is_written && matches!(found.1, Entity::Let { .. }) {
                self.problem(
                    place,
                    LET_WRITE,
                    format!("Cannot assign to @let declaration '{name}'."),
                );
                "; }).value"
            } else if is_early {
                self.problem(
                    place,
                    LET_BEFORE_DEFINITION,
                    format!("Cannot read @let declaration '{name}' before it has been defined."),
                );
                "; })"
            } else {
                // The name in the code is another one than that of the property.
                if is_shorthand && self.is_reserved(name) {
                    self.misused.push((place, format!("{name}: "), ""));
                }
                continue;
            };
            let key = if is_shorthand { format!("{name}: ") } else { String::new() };
            self.misused.push((place, format!("{key}__VLS_misused(() => {{ "), after));
        }
        self.misused.sort_by_key(|(place, ..)| place.start);
    }

    /// Checks which blocks are in `nodes`, in the block `parent`, and what is in their heads.
    pub(super) fn check_blocks(&mut self, nodes: &[Node], parent: &str) {
        let source = self.source;
        // The block that the next one can belong to.
        let mut primary = "";
        let mut has_last = false;
        let mut has_default = false;
        for (index, node) in nodes.iter().enumerate() {
            let is_case = |name| matches!(name, "case" | "default" | "default never");
            let is_for_switch = matches!(node, Node::Block { name, .. } if is_case(name));
            if parent == "switch" && !is_for_switch {
                let span = match node {
                    Node::Element(element) => element.tag,
                    Node::Interpolation(span) | Node::Text(span) => {
                        let start = span.end - span.text(source).trim_start().len() as u32;
                        Span { start, end: span.end }
                    }
                    Node::Block { head, end, .. } => Span { start: head.start, end: *end },
                };
                self.problem(
                    span,
                    SYNTAX,
                    "@switch block can only contain @case and @default blocks",
                );
            }
            let &Node::Block { name, head, parameters, end, .. } = node else {
                primary = "";
                continue;
            };
            let whole = Span { start: head.start, end };
            let has_parameters =
                parameters.is_some_and(|span| !span.text(source).trim().is_empty());
            let owner = match name {
                "else" | "else if" => "if",
                "empty" => "for",
                "placeholder" | "loading" | "error" => "defer",
                "case" | "default" | "default never" if parent != "switch" => {
                    self.problem(whole, SYNTAX, format!("Unrecognized block @{name}."));
                    continue;
                }
                _ => "",
            };
            if owner.is_empty() {
                primary = name;
                has_last = false;
            } else if owner != primary {
                let owner = if owner == "if" { "if or @else if" } else { owner };
                let article = format!("@{name} block can only be used after an @{owner} block.");
                self.problem(whole, SYNTAX, article);
                primary = "";
                continue;
            }
            match name {
                "if" | "else if" => {
                    self.check_condition(head, parameters.filter(|_| has_parameters));
                }
                "else" => {
                    let mut rest = connected(&nodes[index + 1..], &["else", "else if"]);
                    if has_last {
                        self.problem(head, SYNTAX, "Conditional can only have one @else block");
                    } else if rest.next().is_some() {
                        let message = "@else block must be last inside the conditional";
                        self.problem(head, SYNTAX, message);
                    } else if has_parameters {
                        self.problem(head, SYNTAX, "@else block cannot have parameters");
                    }
                    has_last = true;
                }
                "empty" => {
                    if has_last {
                        self.problem(whole, SYNTAX, "@for loop can only have one @empty block");
                    } else if has_parameters {
                        self.problem(whole, SYNTAX, "@empty block cannot have parameters");
                    }
                    has_last = true;
                }
                "placeholder" | "loading" | "error" => {
                    let owned = ["placeholder", "loading", "error"];
                    let mut before = nodes[..index].iter().rev().take_while(
                        |node| matches!(node, Node::Block { name, .. } if owned.contains(name)),
                    );
                    if before.any(
                        |node| matches!(node, Node::Block { name: other, .. } if *other == name),
                    ) {
                        let message = format!("@defer block can only have one @{name} block");
                        self.problem(head, SYNTAX, message);
                    }
                }
                "for" => self.check_loop(head, parameters),
                "defer" => self.check_triggers(parameters, node, &nodes[index + 1..]),
                "switch" if !has_parameters => {
                    self.problem(head, SYNTAX, "@switch block must have exactly one parameter");
                }
                "case" if !has_parameters => {
                    self.problem(head, SYNTAX, "@case block must have exactly one parameter");
                }
                "default" | "default never" => {
                    if has_default {
                        self.problem(
                            head,
                            SYNTAX,
                            "@switch block can only have one @default block",
                        );
                    } else if name == "default" && has_parameters {
                        self.problem(head, SYNTAX, "@default block cannot have parameters");
                    }
                    has_default = true;
                }
                _ => {}
            }
        }
    }

    /// `@if (condition; as name)`
    fn check_condition(&mut self, head: Span, parameters: Option<Span>) {
        if parameters.is_none() {
            self.problem(head, SYNTAX, "Conditional block does not have an expression");
        }
        let mut has_alias = false;
        for part in self.statements_of(parameters).into_iter().skip(1) {
            let part = part.trimmed(self.source);
            if part.start == part.end {
                continue;
            }
            match after_word(self.source, part, "as") {
                None => {
                    let text = part.text(self.source);
                    let message = format!("Unrecognized conditional parameter \"{text}\"");
                    self.problem(part, SYNTAX, message);
                }
                Some(_) if has_alias => {
                    self.problem(part, SYNTAX, "Conditional can only have one \"as\" expression");
                }
                Some(name) => {
                    has_alias = true;
                    if !is_identifier(name.text(self.source)) {
                        let message = "\"as\" expression must be a valid JavaScript identifier";
                        self.problem(part, SYNTAX, message);
                    }
                }
            }
        }
    }

    /// `@for (item of list; track key; let name = $index)`
    fn check_loop(&mut self, head: Span, parameters: Option<Span>) {
        let source = self.source;
        let parts = self.statements_of(parameters);
        let Some(first) = parts.first().filter(|part| !part.text(source).trim().is_empty()) else {
            self.problem(head, SYNTAX, "@for loop does not have an expression");
            return;
        };
        let loop_head = without_parentheses(source, *first);
        let text = loop_head.text(source);
        let item = &text[..text.find(|c| !is_word(c)).unwrap_or(text.len())];
        let list = text[item.len()..].trim_start().strip_prefix("of");
        let has_list = list
            .is_some_and(|list| list.starts_with(char::is_whitespace) && !list.trim().is_empty());
        if !has_list {
            self.problem(
                first.trimmed(source),
                SYNTAX,
                "Cannot parse expression. @for loop expression must match the pattern \"<identifier> of <expression>\"",
            );
            return;
        }
        if LOOP_VARIABLES.contains(&item) {
            let message =
                format!("@for loop item name cannot be one of {}.", LOOP_VARIABLES.join(", "));
            self.problem(first.trimmed(source), SYNTAX, message);
        }
        let mut names = LOOP_VARIABLES.to_vec();
        let mut key = None;
        for part in &parts[1..] {
            let part = part.trimmed(source);
            let text = part.text(source);
            if text.is_empty() {
                continue;
            }
            if let Some(list) = after_word(source, part, "let") {
                for declaration in split_top_level(source, list, b',') {
                    let (name, value) =
                        declaration.text(source).split_once('=').unwrap_or_default();
                    let (name, value) = (name.trim(), value.trim());
                    let message = if name.is_empty() || value.is_empty() {
                        "Invalid @for loop \"let\" parameter. Parameter should match the pattern \"<name> = <variable name>\"".to_string()
                    } else if !LOOP_VARIABLES.contains(&value) {
                        format!(
                            "Unknown \"let\" parameter variable \"{value}\". The allowed variables are: {}",
                            LOOP_VARIABLES.join(", ")
                        )
                    } else if name == item {
                        format!(
                            "Invalid @for loop \"let\" parameter. Variable cannot be called \"{item}\""
                        )
                    } else if names.contains(&name) {
                        format!("Duplicate \"let\" parameter variable \"{value}\"")
                    } else {
                        names.push(name);
                        continue;
                    };
                    self.problem(part, SYNTAX, message);
                }
            } else if let Some(value) = after_word(source, part, "track") {
                if key.is_some() {
                    self.problem(part, SYNTAX, "@for loop can only have one \"track\" expression");
                    continue;
                }
                key = Some(value);
                if !pipes_of(source, value).pipes.is_empty() {
                    let word = Span { start: part.start, end: part.start + "track".len() as u32 };
                    self.problem(word, SYNTAX, "Cannot use pipes in track expressions");
                }
            } else if text != "track" {
                // Without a value the problem below says enough.
                let message = format!("Unrecognized @for loop parameter \"{text}\"");
                self.problem(part, SYNTAX, message);
            }
        }
        if key.is_none_or(|key| key.start == key.end) {
            self.problem(head, SYNTAX, "@for loop must have a \"track\" expression");
        }
    }

    /// Checks what `@defer (on trigger(name), trigger; prefetch on trigger)` waits for.
    fn check_triggers(&mut self, parameters: Option<Span>, block: &Node, rest: &[Node]) {
        let source = self.source;
        let mut seen = Vec::new();
        for part in self.statements_of(parameters) {
            let part = part.trimmed(source);
            let hydrate = after_word(source, part, "hydrate");
            let prefetch = after_word(source, part, "prefetch");
            let inner = hydrate.or(prefetch).unwrap_or(part);
            let Some(list) = after_word(source, inner, "on") else {
                let is_known = after_word(source, inner, "when").is_some()
                    || hydrate.is_some() && inner.text(source) == "never";
                let name = after_word(source, part, "name");
                if name.is_some_and(|name| name.text(source).starts_with(['"', '\''])) {
                    let message = "Block names cannot be quoted in @defer blocks";
                    self.problem(part, SYNTAX, message);
                } else if part.start < part.end && !is_known && name.is_none() {
                    self.problem(part, SYNTAX, "Unrecognized trigger");
                }
                continue;
            };
            for (index, trigger) in split_top_level(source, list, b',').into_iter().enumerate() {
                let trigger = trigger.trimmed(source);
                let text = trigger.text(source);
                let name = &text[..text.find(|c| !is_word(c)).unwrap_or(text.len())];
                if name.is_empty() {
                    continue;
                }
                if !["idle", "timer", "interaction", "immediate", "hover", "viewport"]
                    .contains(&name)
                {
                    let place =
                        Span { start: trigger.start, end: trigger.start + name.len() as u32 };
                    let message = format!("Unrecognized trigger type \"{name}\"");
                    self.problem(place, SYNTAX, message);
                    continue;
                }
                let start = if index == 0 { part.start } else { trigger.start };
                let whole = Span { start, end: trigger.end };
                let kind = (hydrate.is_some(), prefetch.is_some(), name);
                if seen.contains(&kind) {
                    let message = format!("Duplicate \"{name}\" trigger is not allowed");
                    self.problem(whole, SYNTAX, message);
                    continue;
                }
                seen.push(kind);
                if hydrate.is_some() || !matches!(name, "interaction" | "hover" | "viewport") {
                    continue;
                }
                let value = self.trigger_reference(trigger);
                self.check_trigger(whole, value.map(|value| value.text(source)), block, rest);
            }
        }
    }

    /// The name in `viewport(name)` or `viewport({ trigger: name })`. Writes the other options, which have types.
    fn trigger_reference(&mut self, trigger: Span) -> Option<Span> {
        let source = self.source;
        let text = trigger.text(source);
        let start = trigger.start + text.find('(')? as u32 + 1;
        let end = trigger.end - u32::from(text.ends_with(')'));
        let value = Span { start, end: end.max(start) }.trimmed(source);
        let Some(options) = value.text(source).strip_prefix('{').and_then(|v| v.strip_suffix('}'))
        else {
            return Some(value).filter(|value| value.start < value.end);
        };
        let start = value.start as usize + 1;
        let mut reference = None;
        let is_typed = self.options.has(Options::LITERALS);
        self.code.push(if is_typed { "new IntersectionObserver(null!, {" } else { "({" });
        for option in split_top_level(source, Span::new(start, start + options.len()), b',') {
            let option = option.trimmed(source);
            match option.text(source).split_once(':') {
                Some((key, name)) if key.trim_end().trim_matches(['"', '\'']) == "trigger" => {
                    let start = option.end - name.len() as u32;
                    reference = Some(Span { start, end: option.end }.trimmed(source));
                }
                None if option.text(source) == "trigger" => reference = Some(option),
                _ if option.start < option.end => {
                    self.copy(option);
                    self.code.push(", ");
                }
                _ => {}
            }
        }
        self.code.push("});\n");
        reference
    }

    fn check_trigger<'n>(
        &mut self,
        whole: Span,
        name: Option<&str>,
        block: &'n Node,
        rest: &'n [Node],
    ) {
        let source = self.source;
        let mut parts = connected(rest, &["placeholder", "loading", "error"]);
        let content = |node: &'n Node| match node {
            Node::Block { children, .. } => &children[..],
            _ => &[],
        };
        let placeholder =
            parts.find(|node| matches!(node, Node::Block { name: "placeholder", .. })).map(content);
        let Some(name) = name else {
            let is_plain = |node: &Node| match node {
                Node::Element(element) => {
                    !matches!(element.tag.text(source), "ng-template" | "ng-content")
                        && element
                            .attributes
                            .iter()
                            .all(|(name, _)| !name.text(source).starts_with('*'))
                }
                _ => false,
            };
            match placeholder {
                None => self.problem(
                    whole,
                    TRIGGER_WITHOUT_PLACEHOLDER,
                    "Trigger with no target can only be placed on an @defer that has a @placeholder block",
                ),
                Some([node]) if is_plain(node) => {}
                Some(_) => self.problem(
                    whole,
                    TRIGGER_PLACEHOLDER,
                    "Trigger with no target can only be placed on an @defer that has a @placeholder block with exactly one root element node",
                ),
            }
            return;
        };
        // What the name is in a part of the block, if that has it.
        let find = |nodes: &[Node]| {
            let mut found = Vec::new();
            declarations(source, nodes, &mut found);
            found.iter().find_map(|declaration| match declaration {
                Declaration::Reference { element, name: other, .. }
                    if other.text(source) == name =>
                {
                    Some(element.tag.text(source) != "ng-template")
                }
                Declaration::Let { name: other, .. } if other.text(source) == name => Some(false),
                _ => None,
            })
        };
        let around = match self.resolve(name) {
            Some((_, Entity::Reference { is_element, .. })) => Some(is_element),
            _ => None,
        };
        // What is in the block itself is not there yet.
        let outside = if find(content(block)).is_some() { None } else { around };
        let is_found = outside.unwrap_or_else(|| {
            placeholder.is_some_and(|nodes| find(nodes).or(around).unwrap_or(false))
        });
        if !is_found {
            self.problem(
                whole,
                TRIGGER_REFERENCE,
                format!(
                    "Trigger cannot find reference \"{name}\".\nCheck that an element with #{name} exists in the same template and it's accessible from the @defer block.\nDeferred blocks can only access triggers in same view, a parent embedded view or the root view of the @placeholder block."
                ),
            );
        }
    }
}

fn conflict(name: &str, span: Span, is_in_view: bool) -> Problem {
    Problem {
        span,
        code: LET_CONFLICT,
        message: format!(
            "Cannot declare @let called '{name}' as there is another symbol in the template with the same name."
        ),
        is_in_view,
    }
}
