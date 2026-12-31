//! The best way to write a class, of those that generate the same CSS. The steps and their order are those of
//! `canonicalizeCandidates` in Tailwind. What is not known here is left alone: no suggestion is better than a wrong one.

use std::sync::Arc;

use rustc_hash::FxHashMap;

use super::class::{self, Class};
use super::design::Design;
use super::expression::{self, Node};
use super::table::table;
use super::value;

/// The longest length that is written as a number, in pixels.
const MAX_LENGTH: f64 = 1536.0;

const REM: f64 = 16.0;

const BREAKPOINT: &str = "@media (width >= ";

/// `max-w-screen-md` is only there for old projects.
const HIDDEN_ROOT: &str = "max-w-screen";

/// The classes that a project's own names make, by what they generate.
pub type Names = FxHashMap<String, Vec<Box<str>>>;

pub fn canonical(name: &str, design: &Design) -> Option<Arc<str>> {
    if let Some(known) = design.canonical.lock().unwrap().get(name) {
        return known.clone();
    }
    let found = find(name, design).filter(|found| found != name).map(Arc::from);
    design.canonical.lock().unwrap().insert(name.into(), found.clone());
    found
}

fn find(name: &str, design: &Design) -> Option<String> {
    let parts: Class = class::parse(name, design)?;
    class::generate(parts.base, design)?;
    if !class::has_variants(&parts, design) || name.contains("theme(") || has_odd_name(&parts) {
        return None;
    }
    let mut result = String::new();
    if let Some(prefix) = &design.prefix {
        result.push_str(prefix);
        result.push(':');
    }
    for written in &parts.variants {
        for variant in variant(Variant::parse(written)?, design)? {
            result.push_str(&variant.print());
            result.push(':');
        }
    }
    result.push_str(&utility(parts.base, design)?);
    if parts.is_important {
        result.push('!');
    }
    Some(result).filter(|result| !design.blocked.contains(&**result))
}

/// `data-[a_b]`, which has no name without its brackets.
fn has_odd_name(class: &Class) -> bool {
    class.variants.iter().any(|variant| {
        let value = variant.split_once("data-[").and_then(|(_, rest)| rest.split(']').next());
        value.is_some_and(|value| value.contains('_') && !value.contains('='))
    })
}

/// The declarations in the form that all classes with the same ones have.
fn signature(base: &str, design: &Design) -> Option<String> {
    let generated = class::generate(base, design)?;
    if generated.sets.is_empty() {
        return None;
    }
    let mut found: Vec<(&str, String)> = Vec::new();
    for declaration in generated.declarations.split("; ") {
        let (name, value) = declaration.split_once(": ")?;
        let mut value = expression::normalize(value, design);
        // The digits of colors.
        if value.contains('#') && !name.starts_with("--") {
            value.make_ascii_lowercase();
        }
        found.retain(|(other, _)| *other != name);
        found.push((name, value));
    }
    let is_double = |(name, value): &(&str, String)| {
        let property = match *name {
            "--tw-duration" => "transition-duration",
            "--tw-ease" => "transition-timing-function",
            "--tw-leading" => "line-height",
            "--tw-tracking" => "letter-spacing",
            _ => match name.strip_prefix("--tw-") {
                Some(property) => property,
                None => return false,
            },
        };
        found.iter().any(|(other, known)| *other == property && known == value)
    };
    let mut kept: Vec<String> = found
        .iter()
        .filter(|own| !is_double(own))
        .map(|(name, value)| format!("{name}: {value}"))
        .collect();
    kept.sort_unstable();
    let mut result = kept.join("; ");
    // With other rules than the declarations of the class itself.
    let rules = generated.sets.split('\r').filter(|rule| !rule.starts_with("@property"));
    for rule in rules.filter(|rule| rule.contains('|')) {
        result.push('\0');
        result.push_str(rule);
    }
    Some(result)
}

fn first_property(signature: &str) -> &str {
    signature.split(':').next().unwrap_or_default()
}

/// The names that completion offers and that set the property.
fn names(property: &str, design: &Design) -> Arc<Names> {
    if let Some(known) = design.names.lock().unwrap().get(property) {
        return Arc::clone(known);
    }
    let table = table();
    let sets = |declarations: &str| {
        declarations
            .split("; ")
            .any(|text| text.strip_prefix(property).is_some_and(|rest| rest.starts_with(':')))
    };
    let mut result = Names::default();
    let mut add = |name: String| {
        let Some(own) = signature(&name, design) else {
            return;
        };
        if name.ends_with("-0")
            && let Some(positive) = name.strip_prefix('-')
            && signature(positive, design).as_deref() == Some(&*own)
        {
            return;
        }
        let list = result.entry(own).or_default();
        if !list.iter().any(|known| **known == *name) {
            list.push(name.into());
        }
    };
    // The order does not matter: of two with the same CSS none is chosen.
    let own = design.utilities.iter().filter(|(_, own)| sets(&own.declarations));
    own.for_each(|(name, _)| add(name.to_string()));
    for name in &table.names {
        if !table.classes[name].is_hidden && sets(table.classes[name].declarations) {
            add((*name).to_string());
        }
    }
    for root in table.roots.iter().filter(|root| **root != HIDDEN_ROOT) {
        for utility in table.utilities[root].iter().filter(|utility| sets(utility.declarations)) {
            if utility.flags.contains(['o', 'l']) {
                continue;
            }
            for namespace in utility.namespaces() {
                let names = design.theme.names(namespace.trim_end_matches('+'));
                names.for_each(|(name, _)| add(format!("{root}-{name}")));
            }
            utility
                .values
                .split_ascii_whitespace()
                .for_each(|value| add(format!("{root}-{value}")));
        }
    }
    let result = Arc::new(result);
    design.names.lock().unwrap().insert(property.into(), Arc::clone(&result));
    result
}

/// A utility in its parts.
#[derive(Clone)]
struct Utility {
    /// The root, or the property of `[color:red]`.
    root: String,
    is_property: bool,
    /// The type before the value.
    hint: Option<String>,
    /// The value in brackets, decoded.
    value: String,
    modifier: Option<Modifier>,
}

#[derive(Clone)]
enum Modifier {
    Named(String),
    Written(String),
}

/// `[…]`, or `(…)` for a variable.
fn in_brackets(hint: Option<&str>, value: &str) -> String {
    let nodes = expression::parse(value);
    let hint = hint.map_or_else(String::new, |hint| format!("{hint}:"));
    match &*nodes {
        [Node::Call(name, inner)] if name == "var" => {
            format!("({hint}{})", expression::write(inner.clone()))
        }
        _ => format!("[{hint}{}]", expression::write(nodes)),
    }
}

impl Modifier {
    fn parse(text: &str) -> Option<Modifier> {
        Some(if let Some(inner) = text.strip_prefix('[') {
            Modifier::Written(value::decode(inner.strip_suffix(']')?)?)
        } else if let Some(inner) = text.strip_prefix('(') {
            Modifier::Written(format!("var({})", inner.strip_suffix(')')?))
        } else {
            Modifier::Named(text.to_string())
        })
    }

    fn print(&self) -> String {
        match self {
            Modifier::Named(name) => format!("/{name}"),
            Modifier::Written(value) => format!("/{}", in_brackets(None, value)),
        }
    }
}

impl Utility {
    /// None for one without a value in brackets.
    fn parse(base: &str) -> Option<Utility> {
        let parts = value::segment(base, b'/');
        let name = *parts.first()?;
        let modifier = match parts.get(1) {
            Some(text) => Some(Modifier::parse(text)?),
            None => None,
        };
        if let Some(written) = name.strip_prefix('[') {
            let (property, written) = written.strip_suffix(']')?.split_once(':')?;
            let value = value::decode(written)?;
            return Some(Utility {
                root: property.to_string(),
                is_property: true,
                hint: None,
                value,
                modifier,
            });
        }
        let is_variable = name.ends_with(')');
        let at = name.find(if is_variable { "-(" } else { "-[" })?;
        let written = &name[at + 2..name.len() - 1];
        let (hint, written) = match written.split_once(':') {
            Some((hint, rest)) if hint.bytes().all(|b| b == b'-' || b.is_ascii_lowercase()) => {
                (Some(hint.to_string()), rest)
            }
            _ => (None, written),
        };
        let value = if is_variable { format!("var({written})") } else { value::decode(written)? };
        Some(Utility { root: name[..at].to_string(), is_property: false, hint, value, modifier })
    }

    fn print(&self) -> String {
        let modifier = self.modifier.as_ref().map_or_else(String::new, Modifier::print);
        if self.is_property {
            format!(
                "[{}:{}]{modifier}",
                self.root,
                expression::write(expression::parse(&self.value))
            )
        } else {
            format!("{}-{}{modifier}", self.root, in_brackets(self.hint.as_deref(), &self.value))
        }
    }

    fn named(&self, root: &str, value: &str) -> String {
        let modifier = self.modifier.as_ref().map_or_else(String::new, Modifier::print);
        format!("{root}-{value}{modifier}")
    }
}

/// The class with its value in steps of the spacing scale.
fn in_spacing(value: &str, design: &Design) -> Option<f64> {
    let fold = |text: &str| {
        let mut nodes = expression::parse(text);
        expression::fold(&mut nodes, Some(REM), true, false);
        expression::print(&nodes)
    };
    let (step, value) = (fold(design.theme.value("--spacing")?), fold(value));
    let ((step, step_unit), (value, unit)) =
        (expression::dimension(&step)?, expression::dimension(&value)?);
    (step != 0.0 && step_unit == unit).then_some(value / step)
}

fn is_step(value: f64, design: &Design) -> bool {
    let length = in_spacing("1px", design).map_or(f64::MAX, |pixel| value / pixel);
    value >= 0.0 && (value * 4.0).fract() == 0.0 && length <= MAX_LENGTH
}

fn utility(base: &str, design: &Design) -> Option<String> {
    let mut result = base.to_string();
    if let Some(direction) = base.strip_prefix("bg-gradient-to-")
        && value::has_word("t tr r br b bl l tl", direction)
        && !design.utilities.contains_key(base)
    {
        return Some(format!("bg-linear-to-{direction}"));
    }
    if let Some(parts) = Utility::parse(base) {
        result = written(parts, design)?;
    } else if !is_offered(base, design) {
        result = same_name(&result, design).unwrap_or(result);
    }
    // The old names.
    let negative = if result.starts_with('-') { "-" } else { "" };
    let positive = &result[negative.len()..];
    let renamed = match positive {
        "order-none" => Some("order-0".to_string()),
        "flex-shrink" => Some("shrink".to_string()),
        "flex-grow" => Some("grow".to_string()),
        "break-words" => Some("wrap-break-word".to_string()),
        "overflow-ellipsis" => Some("text-ellipsis".to_string()),
        _ => {
            let start =
                positive.strip_prefix("start-").map(|rest| format!("{negative}inset-s-{rest}"));
            start.or_else(|| {
                positive.strip_prefix("end-").map(|rest| format!("{negative}inset-e-{rest}"))
            })
        }
    };
    if let Some(renamed) = renamed
        && let Some(own) = signature(&result, design)
        && signature(&renamed, design) == Some(own)
    {
        result = renamed;
    }
    if let Some(parts) = Utility::parse(&result).filter(|parts| !parts.is_property) {
        result = without_brackets(&parts, design);
    }
    Some(better_modifier(result, design))
}

/// Whether completion has the name, which makes it the best one for what it is.
fn is_offered(base: &str, design: &Design) -> bool {
    design.utilities.contains_key(base)
        // What a stylesheet defines for all values has no other name.
        || base.match_indices('-').any(|(at, _)| design.families.contains_key(&base[..at]))
        || table().classes.get(base).is_some_and(|class| !class.is_hidden)
        || class::generate(base, design).and_then(|generated| generated.source).is_some_and(
            |source| {
                if source.value.is_empty() {
                    return true;
                }
                !base.starts_with('-')
                    && !base.starts_with(HIDDEN_ROOT)
                    && source.modifier.is_empty()
                    && !source.utility.takes("ratio")
                    && (source.value.starts_with("var(")
                        || value::has_word(source.utility.values, &source.value))
            },
        )
}

/// The name of the theme for a number that comes to the same.
fn same_name(base: &str, design: &Design) -> Option<String> {
    let own = signature(base, design)?;
    let (plain, modifier) = match base.split_once('/') {
        Some((plain, modifier)) => (plain, format!("/{modifier}")),
        None => (base, String::new()),
    };
    let known = names(first_property(&own), design);
    if let Some(found) = known.get(&own) {
        return only(found).map(str::to_string);
    }
    if modifier.is_empty() {
        return None;
    }
    let found = format!("{}{modifier}", only(known.get(&signature(plain, design)?)?)?);
    (signature(&found, design)? == own).then_some(found)
}

/// The class to suggest of those with the same CSS. A positive one is better; with more of them it is not known which.
fn only(names: &[Box<str>]) -> Option<&str> {
    if let [name] = names {
        return Some(name);
    }
    let mut positive = names.iter().filter(|name| !name.starts_with('-'));
    let first = positive.next()?;
    positive.next().is_none().then_some(first)
}

/// Whether the replacement has all variables that the value has.
fn has_variables(value: &str, replacement: &str, design: &Design) -> bool {
    let Some(generated) = class::generate(replacement, design) else {
        return false;
    };
    value.match_indices("var(--").all(|(at, _)| {
        let name = value[at + 4..].split([',', ')', ' ']).next().unwrap_or_default();
        let used = [format!("var({name})"), format!("var({name},")];
        used.iter().any(|used| generated.declarations.contains(used))
            && !generated.declarations.contains(&format!("{name}:"))
    })
}

/// A class with a value in brackets.
fn written(mut parts: Utility, design: &Design) -> Option<String> {
    let same = |parts: &Utility, other: &Utility| {
        let own = signature(&parts.print(), design);
        own.is_some() && own == signature(&other.print(), design)
    };
    let mut nodes = expression::parse(&parts.value);
    if with_spacing_function(&mut nodes, design) {
        parts.value = expression::print(&nodes);
    }
    if !parts.is_property {
        if matches!(&*nodes, [Node::Call(name, _)] if name == "calc")
            && expression::fold(&mut nodes, None, false, false)
        {
            let folded = Utility { value: expression::print(&nodes), ..parts.clone() };
            if same(&parts, &folded) {
                parts = folded;
            }
        }
        if let Some(root) = parts.root.strip_prefix('-')
            && !parts.value.starts_with("var(")
        {
            let mut nodes = expression::parse(&format!("calc({} * -1)", parts.value));
            if expression::fold(&mut nodes, None, false, false) {
                let positive = Utility {
                    root: root.to_string(),
                    value: expression::print(&nodes),
                    ..parts.clone()
                };
                if same(&parts, &positive) {
                    parts = positive;
                }
            }
        }
        if let [Node::Call(name, inner)] = &*expression::parse(&parts.value)
            && name == "calc"
            && let [left, _, Node::Word(operator), _, right] = &**inner
            && operator == "*"
        {
            let is_minus = |node: &Node| *node == Node::Word("-1".to_string());
            let other = if is_minus(right) { Some(left) } else { is_minus(left).then_some(right) };
            if let Some(other) = other {
                let negative = Utility {
                    root: format!("-{}", parts.root),
                    value: expression::print(std::slice::from_ref(other)),
                    ..parts.clone()
                };
                if same(&parts, &negative) {
                    parts = negative;
                }
            }
        }
    }
    let result = parts.print();
    let own = signature(&result, design)?;
    let is_same = |other: &str| {
        signature(other, design).as_ref() == Some(&own)
            && has_variables(&parts.value, other, design)
    };
    let known = names(first_property(&own), design);
    if known.contains_key(&own) || parts.modifier.is_some() {
        if let Some(name) = same_name(&result, design)
            && is_same(&name)
        {
            return Some(name);
        }
        if known.contains_key(&own) {
            return Some(without_hint(&parts, &own, design));
        }
    }
    let steps = in_spacing(&parts.value, design);
    if !parts.is_property
        && let Some(steps) = steps.filter(|steps| is_step(*steps, design))
    {
        let name = parts.named(&parts.root, &expression::number(steps));
        if is_same(&name) {
            return Some(name);
        }
    }
    let is_negative = steps.is_some_and(|steps| steps < 0.0);
    let steps = steps.map(f64::abs).filter(|steps| is_step(*steps, design)).map(expression::number);
    let property = first_property(&own);
    let has_property = |root: &&&str| {
        table().utilities[**root].iter().any(|utility| utility.declarations.contains(property))
    };
    let roots = table().roots.iter().filter(|root| root.starts_with('-') == is_negative);
    let others = table().roots.iter().filter(|root| root.starts_with('-') && !is_negative);
    for root in roots.chain(others).filter(has_property) {
        let plain = format!("{root}-{}", parts.value);
        if !parts.value.contains(' ') && is_same(&plain) {
            return Some(plain);
        }
        if let Some(steps) = &steps {
            let name = parts.named(root, steps);
            if is_same(&name) {
                return Some(name);
            }
        }
        let other =
            Utility { root: (*root).to_string(), is_property: false, hint: None, ..parts.clone() };
        let name = other.print();
        if is_same(&name) {
            return Some(name);
        }
    }
    Some(without_hint(&parts, &own, design))
}

fn without_hint(parts: &Utility, own: &str, design: &Design) -> String {
    let plain = Utility { hint: None, ..parts.clone() }.print();
    if parts.hint.is_some() && signature(&plain, design).as_deref() == Some(own) {
        plain
    } else {
        parts.print()
    }
}

/// `calc(var(--spacing) * 4)` as `--spacing(4)`.
fn with_spacing_function(nodes: &mut [Node], design: &Design) -> bool {
    let variable = design
        .prefix
        .as_ref()
        .map_or("--spacing".to_string(), |prefix| format!("--{prefix}-spacing"));
    let spacing = Node::Call("var".to_string(), vec![Node::Word(variable)]);
    let mut is_changed = false;
    for node in nodes {
        let Node::Call(name, inner) = node else {
            continue;
        };
        if let [left, _, Node::Word(operator), _, right] = &**inner
            && name == "calc"
            && *left == spacing
            && operator == "*"
        {
            *node = Node::Call("--spacing".to_string(), vec![right.clone()]);
            is_changed = true;
        } else {
            is_changed |= with_spacing_function(inner, design);
        }
    }
    is_changed
}

/// `aspect-[3/4]` as `aspect-3/4`: what is in the brackets, or a number of it, without them.
fn without_brackets(parts: &Utility, design: &Design) -> String {
    let result = parts.print();
    let Some(own) = signature(&result, design) else {
        return result;
    };
    let mut values = vec![parts.value.clone()];
    if let Some(number) = parts.value.strip_suffix('%') {
        values.push(number.to_string());
    }
    let is_part = |c: char| c.is_ascii_digit() || matches!(c, '.' | '/');
    let mut numbers: Vec<&str> = parts
        .value
        .split(|c| !is_part(c))
        .filter(|number| number.len() > 1 && number.starts_with(|c: char| c.is_ascii_digit()))
        .collect();
    numbers.sort_by_key(|number| number.len());
    values.extend(numbers.into_iter().map(str::to_string));
    let same = values
        .into_iter()
        .filter(|value| !value.contains(' '))
        .map(|value| parts.named(&parts.root, &value))
        .find(|name| signature(name, design).as_ref() == Some(&own));
    same.unwrap_or(result)
}

fn better_modifier(base: String, design: &Design) -> String {
    let parts = value::segment(&base, b'/');
    let [plain, modifier] = &*parts else {
        return base;
    };
    let is_ratio = class::generate(&base, design)
        .and_then(|generated| generated.source)
        .is_some_and(|source| source.utility.takes("ratio"));
    let (Some(own), Some(modifier)) = (signature(&base, design), Modifier::parse(modifier)) else {
        return base;
    };
    if is_ratio {
        return base;
    }
    let (Modifier::Named(value) | Modifier::Written(value)) = &modifier;
    let percent = value.strip_suffix('%');
    let mut options = vec![(*plain).to_string()];
    options.push(match percent {
        Some(number) if number.contains('.') => {
            format!(
                "{plain}/{}",
                number.parse().map_or_else(|_| number.to_string(), expression::number)
            )
        }
        _ => format!("{plain}/{}", percent.unwrap_or(value)),
    });
    if let Ok(share) = value.parse::<f64>() {
        options.push(format!("{plain}/{}", expression::number(share * 100.0)));
    }
    let same = options.into_iter().find(|name| signature(name, design).as_ref() == Some(&own));
    same.unwrap_or_else(|| format!("{plain}{}", modifier.print()))
}

#[derive(Clone, Debug)]
enum Variant {
    /// `hover`, `max-md`, `data-open/name`
    Named(String),
    /// `[&_p]`, decoded.
    Selector(String),
    /// `data-[state=open]`: the root, the value and the modifier with its slash.
    Written(String, String, String),
    /// `group-hover/name`
    Compound(&'static str, Box<Variant>, String),
}

impl Variant {
    fn parse(text: &str) -> Option<Variant> {
        if let Some(inner) = text.strip_prefix('[') {
            return Some(Variant::Selector(value::decode(inner.strip_suffix(']')?)?));
        }
        let parts = value::segment(text, b'/');
        let modifier = match parts.get(1) {
            Some(text) => Modifier::parse(text)?.print(),
            None => String::new(),
        };
        let name = parts[0];
        for root in ["group", "peer", "not", "has", "in"] {
            if let Some(inner) = name.strip_prefix(root).and_then(|rest| rest.strip_prefix('-')) {
                return Some(Variant::Compound(root, Box::new(Variant::parse(inner)?), modifier));
            }
        }
        if let Some(inner) = name.strip_suffix(']') {
            let (root, written) = inner.split_once('[')?;
            return Some(Variant::Written(root.to_string(), value::decode(written)?, modifier));
        }
        Some(Variant::Named(text.to_string()))
    }

    fn print(&self) -> String {
        match self {
            Variant::Named(name) => name.clone(),
            Variant::Selector(selector) => {
                let inner = selector.strip_prefix("&:is(").and_then(|rest| rest.strip_suffix(')'));
                format!("[{}]", expression::write(expression::parse(inner.unwrap_or(selector))))
            }
            Variant::Written(root, value, modifier) => {
                format!("{root}{}{modifier}", in_brackets(None, value))
            }
            Variant::Compound(root, inner, modifier) => {
                format!("{root}-{}{modifier}", inner.print())
            }
        }
    }
}

/// The parts of a selector: compounds and, between them, what combines them.
fn selector_parts(selector: &str) -> Option<Vec<String>> {
    let mut parts: Vec<String> = Vec::new();
    let mut depth = 0;
    for c in selector.trim().chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '"' | '\'' | '\\' | ',' if depth == 0 => return None,
            _ => {}
        }
        let is_combinator = depth == 0 && matches!(c, ' ' | '>' | '+' | '~');
        let was_combinator =
            parts.last().is_some_and(|part| matches!(part.trim(), "" | ">" | "+" | "~"));
        match parts.last_mut() {
            Some(last) if is_combinator == was_combinator => last.push(c),
            _ => parts.push(c.to_string()),
        }
    }
    for part in &mut parts {
        if part.len() > 1 && matches!(part.trim(), "" | ">" | "+" | "~") {
            *part = if part.trim().is_empty() { " ".to_string() } else { part.trim().to_string() };
        }
    }
    Some(parts)
}

/// `&[a]:b(c)` as `&`, `[a]` and `:b(c)`.
fn simple_selectors(compound: &str) -> Vec<&str> {
    let mut result = Vec::new();
    let (mut depth, mut start) = (0, 0);
    for (i, c) in compound.char_indices() {
        let is_start = matches!(c, '[' | ':' | '.' | '#' | '&') && !compound[..i].ends_with(':');
        if depth == 0 && i > start && is_start {
            result.push(&compound[start..i]);
            start = i;
        }
        depth += i32::from(matches!(c, '(' | '[')) - i32::from(matches!(c, ')' | ']'));
    }
    result.push(&compound[start..]);
    result
}

/// `:not(a)` as its name and argument.
fn function(selector: &str) -> Option<(&str, &str)> {
    selector.strip_suffix(')')?.split_once('(')
}

/// Whether it is one simple selector that is not a function.
fn is_simple(selector: &str) -> bool {
    !selector.is_empty()
        && !selector.contains([',', '('])
        && selector_parts(selector).is_some_and(|parts| parts.len() == 1)
        && simple_selectors(selector).len() == 1
}

fn is_attribute(selector: &str) -> bool {
    selector.starts_with('[') && selector.ends_with(']')
}

/// `[data-state=open]` as a variant.
fn attribute(selector: &str) -> Option<Variant> {
    let inner = selector[1..selector.len() - 1].trim();
    let end = inner.find(['=', '~', '|', '^', '$', '*']).unwrap_or(inner.len());
    let (name, rest) = (inner[..end].trim(), inner[end..].trim());
    if name.contains(' ') {
        return None;
    }
    let written =
        |root: &str, value: String| Variant::Written(format!("{root}-"), value, String::new());
    Some(if let Some(data) = name.strip_prefix("data-") {
        if rest.is_empty() {
            Variant::Named(format!("data-{data}"))
        } else {
            written("data", format!("{data}{rest}"))
        }
    } else if let Some(aria) = name.strip_prefix("aria-") {
        match rest {
            "" => written("aria", aria.to_string()),
            "=true" | "=\"true\"" | "='true'" => Variant::Named(format!("aria-{aria}")),
            // Tailwind says `aria-[aria-sort=none]`, which is another attribute.
            _ => return None,
        }
    } else {
        Variant::Selector(selector.to_string())
    })
}

/// The better forms of a variant, which can be two. None if it is not known what Tailwind makes of it.
fn variant(variant: Variant, design: &Design) -> Option<Vec<Variant>> {
    let (prefix, variant) = modern(without_variant_brackets(variant), true)?;
    let variant = with_name(variant, design)?;
    Some(
        prefix
            .map(|prefix| Variant::Named(prefix.to_string()))
            .into_iter()
            .chain([variant])
            .collect(),
    )
}

/// `data-[open]` as `data-open`
fn without_variant_brackets(variant: Variant) -> Variant {
    match variant {
        Variant::Compound(root, inner, modifier) => {
            Variant::Compound(root, Box::new(without_variant_brackets(*inner)), modifier)
        }
        Variant::Written(root, value, modifier) => {
            let name = match &*root {
                "data-" if !value.contains('=') => Some(&*value),
                "aria-" => {
                    let name = ["=true", "=\"true\"", "='true'"]
                        .iter()
                        .find_map(|end| value.strip_suffix(end));
                    name.filter(|name| !name.ends_with(['~', '|', '^', '$', '*']))
                }
                "supports-" if value.bytes().all(|b| b == b'-' || b.is_ascii_alphanumeric()) => {
                    Some(&*value)
                }
                _ => None,
            };
            match name {
                Some(name) => Variant::Named(format!("{root}{name}{modifier}")),
                None => Variant::Written(root, value, modifier),
            }
        }
        other => other,
    }
}

/// The selector of a variant as another variant, with the one that comes before it.
fn modern(variant: Variant, is_outer: bool) -> Option<(Option<&'static str>, Variant)> {
    let selector = match variant {
        Variant::Compound(root, inner, modifier) => {
            if matches!(root, "has" | "not" | "in") && !modifier.is_empty() {
                return None;
            }
            let (_, inner) = modern(*inner, false)?;
            return Some((None, Variant::Compound(root, Box::new(inner), modifier)));
        }
        Variant::Selector(selector) => selector,
        other => return Some((None, other)),
    };
    let same = Some((None, Variant::Selector(selector.clone())));
    if selector.starts_with(['>', '+', '~']) {
        return same;
    }
    if selector.starts_with('@') {
        return if selector.contains("not") { None } else { same };
    }
    let Some(parts) = selector_parts(&selector) else {
        return if selector.contains(['"', '\'', '\\']) { None } else { same };
    };
    let mut target = &*selector;
    let mut prefix = None;
    let inner = |root, inner: &str| {
        let (_, inner) = modern(Variant::Selector(inner.to_string()), false)?;
        Some((None, Variant::Compound(root, Box::new(inner), String::new())))
    };
    if is_outer {
        match &*parts {
            [one, combinator, last] if one == "&" && matches!(&**combinator, " " | ">") => {
                let name = if combinator == ">" { "*" } else { "**" };
                if last == "*" {
                    return Some((None, Variant::Named(name.to_string())));
                }
                if is_simple(last) && last.starts_with([':', '[']) {
                    target = last;
                    prefix = Some(name);
                }
            }
            [one, combinator, last] if combinator == " " && last == "&" && is_simple(one) => {
                return inner("in", one);
            }
            [only] => {
                if let ["&", has] = &*simple_selectors(only)
                    && let Some((":has", argument)) = function(has)
                    && is_simple(argument.trim())
                {
                    return inner("has", argument.trim());
                }
            }
            _ => {}
        }
    }
    if prefix.is_none() && parts.len() != 1 {
        return same;
    }
    let left: Vec<&str> =
        simple_selectors(target).into_iter().filter(|part| *part != "&").collect();
    let [mut target] = *left else {
        return same;
    };
    if let Some((":is", argument)) = function(target) {
        if !(is_simple(argument) && is_attribute(argument)) {
            return same;
        }
        target = argument;
    }
    let result = if is_attribute(target) {
        attribute(target)?
    } else if target.starts_with(':') {
        match pseudo(target) {
            Some(variant) => variant,
            None if prefix.is_some() && target.starts_with("::") => {
                Variant::Selector(format!("&{target}"))
            }
            None if prefix.is_some() => Variant::Selector(target.to_string()),
            None => return same,
        }
    } else {
        return same;
    };
    Some((prefix, result))
}

/// `:nth-child(odd)` and `:not(:first-child)` as variants.
fn pseudo(target: &str) -> Option<Variant> {
    let (mut inner, mut is_not) = (target, false);
    if let Some((":not", argument)) = function(target) {
        inner = argument.trim();
        is_not = true;
        if !inner.starts_with(':')
            || inner.starts_with("::")
            || inner.contains(',')
            || simple_selectors(inner).len() != 1
        {
            return None;
        }
    }
    let wrap = |variant: Variant, is_not: bool| {
        if is_not { Variant::Compound("not", Box::new(variant), String::new()) } else { variant }
    };
    let Some((name, argument)) = function(inner) else {
        return is_not.then(|| wrap(Variant::Selector(format!("&{inner}")), true));
    };
    let argument = argument.trim();
    let root = match name {
        ":nth-child" => "nth",
        ":nth-last-child" => "nth-last",
        ":nth-of-type" => "nth-of-type",
        // For `:nth-last-of-type` Tailwind says `nth-of-last-type`, which it does not have.
        _ => return None,
    };
    if root == "nth" && matches!(argument, "odd" | "even") {
        let name = if (argument == "odd") == is_not { "even" } else { "odd" };
        return Some(wrap(Variant::Named(name.to_string()), false));
    }
    if argument.parse::<u32>().is_ok() {
        return Some(wrap(Variant::Named(format!("{root}-{argument}")), is_not));
    }
    let written = Variant::Written(format!("{root}-"), argument.replace(' ', ""), String::new());
    Some(wrap(written, is_not))
}

/// A rule in the form that all ways to write it have. A space can be what combines two selectors.
pub fn plain_rule(rule: &str) -> String {
    let words: Vec<&str> = rule.split_whitespace().collect();
    let text = words.join(" ").replace(['"', '\''], "");
    let mut rule = String::new();
    for (i, c) in text.char_indices() {
        let is_next = |marks: &[char]| text[i + 1..].starts_with(marks);
        let is_plain = c == ' '
            && (rule.ends_with([',', '(', '>', '<', '=', '+', '~', ':'])
                || is_next(&[',', ')', '>', '<', '=', '+', '~']));
        if !is_plain {
            rule.push(c);
        }
    }
    let inner = rule.strip_prefix("&:is(").and_then(|rest| rest.strip_suffix(')'));
    match inner {
        Some(inner) if is_simple(inner) => format!("&{inner}"),
        _ => rule,
    }
}

/// The rule of a variant without a name of its own.
fn rule_of(variant: &Variant) -> Option<String> {
    let rule = match variant {
        Variant::Selector(selector) if selector.contains('&') || selector.starts_with('@') => {
            selector.clone()
        }
        Variant::Selector(selector) => format!("&:is({selector})"),
        Variant::Written(root, value, modifier) if modifier.is_empty() => match &**root {
            "data-" => format!("&[data-{value}]"),
            "aria-" => format!("&[aria-{value}]"),
            "nth-" => format!("&:nth-child({value})"),
            _ => return None,
        },
        Variant::Named(name) => match name.split_once('-') {
            Some(("data", value)) => format!("&[data-{value}]"),
            Some(("aria", value)) => format!("&[aria-{value}=true]"),
            _ => return None,
        },
        _ => return None,
    };
    Some(plain_rule(&rule))
}

/// The variant with the name that its rule has.
fn with_name(variant: Variant, design: &Design) -> Option<Variant> {
    if let Variant::Compound(root, inner, modifier) = variant {
        return Some(Variant::Compound(root, Box::new(with_name(*inner, design)?), modifier));
    }
    if let Variant::Written(root, value, modifier) = &variant
        && modifier.is_empty()
        && matches!(&**root, "min-" | "max-" | "@" | "@min-" | "@max-")
    {
        let namespace = if root.starts_with('@') { "--container" } else { "--breakpoint" };
        let own = expression::normalize(value, design);
        let is_same = |variable: &str| {
            design
                .theme
                .value(variable)
                .is_some_and(|value| expression::normalize(value, design) == own)
        };
        if let Some((name, _)) =
            design.theme.names(namespace).find(|(_, variable)| is_same(variable))
        {
            // A variant of the project can have the name.
            let short = root.strip_suffix("min-").unwrap_or(root);
            let names = [short, root].map(|root| format!("{root}{name}"));
            let free = names.into_iter().find(|name| !design.variants.contains_key(&**name));
            return Some(free.map_or(variant, Variant::Named));
        }
        return Some(variant);
    }
    let Some(rule) = rule_of(&variant) else {
        return Some(variant);
    };
    let table = table();
    let known = table.variant_names.iter().map(|name| (*name, table.variants[name].rule));
    let known = known
        .filter(|(name, own)| {
            !own.is_empty()
                && !own.starts_with(BREAKPOINT)
                && !design.variants.contains_key(*name)
                && plain_rule(own) == rule
        })
        .map(|(name, _)| name);
    // The breakpoints are of the theme.
    let breakpoints = design.theme.names("--breakpoint").filter(|(name, variable)| {
        let width = design.theme.value(variable).unwrap_or_default();
        !design.variants.contains_key(*name) && plain_rule(&format!("{BREAKPOINT}{width})")) == rule
    });
    let known = known.chain(breakpoints.map(|(name, _)| name));
    let own = design.variants.iter().filter(|(_, own)| ***own == *rule).map(|(name, _)| &**name);
    let found: Vec<&str> = known.chain(own).collect();
    let printed = variant.print();
    if found.is_empty() || found.contains(&&*printed) {
        // A query in other words can be the same as one with a name.
        return if rule.starts_with('@') && found.is_empty() { None } else { Some(variant) };
    }
    Some(Variant::Named(found[0].to_string()))
}
