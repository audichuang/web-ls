//! A fix for properties that an object literal has to have.

use tsrs_ast::{self as ast, Kind, ModifierFlags, Node, SymbolFlags};
use tsrs_checker::{Checker, ContextFlags, ObjectFlags, SignatureKind, Type, TypeFlags};
use tsrs_core::P;

use crate::extract_function::printed;
use crate::move_to_file::quote_of;
use crate::quick_fixes::{Fix, Problem};
use crate::types::parts;
use crate::{Edit, end_of, indentation_at, indentation_unit, inside_braces, new_line_of, start_of};

impl Problem<'_> {
    /// Adds what the type of an object literal requires, with a value to start from.
    pub fn add_properties(&self) -> Option<Fix> {
        let file = self.selection.file;
        let text = self.text();
        let literal = self.object_literal()?;
        let (open, close) = inside_braces(literal, file)?;
        let quote = quote_of(file);
        let unit = indentation_unit(text);
        let added: Vec<String> = {
            let program = self.selection.ls.get_program();
            let mut checker = program.get_type_checker_for_file(self.selection.ctx, file);
            let target = checker.get_contextual_type_exported(literal, ContextFlags::None)?;
            let own = checker.get_type_at_location(literal);
            // Of a union, what is closest to the properties that are there; an async function returns a promise or its value.
            let missing = parts(target)
                .into_iter()
                .filter(|part| !part.flags().intersects(TypeFlags::Primitive))
                .filter(|&part| checker.get_property_of_type(part, "then").is_none())
                .collect::<Vec<_>>()
                .into_iter()
                .map(|part| {
                    let is_other = checker.get_properties_of_type(own).iter().any(|&property| {
                        let kind = checker.get_type_of_symbol(property);
                        checker.get_type_of_property_of_type(part, property.name()).is_none_or(
                            |expected| !checker.is_type_assignable_to_exported(kind, expected),
                        )
                    });
                    (is_other, required_properties(&mut checker, part, Some(own)))
                })
                .min_by_key(|(is_other, missing)| (*is_other, missing.len()))?
                .1;
            missing
                .into_iter()
                .map(|(name, kind)| {
                    let value = self.value_of(&mut checker, kind, literal, unit, quote, &[]);
                    property(&name, value, quote)
                })
                .collect()
        };
        if added.is_empty() {
            return None;
        }

        let content = &text[open as usize..close as usize];
        let last = literal.properties().last().copied();
        let is_multi_line = content.contains('\n');
        let title = "Add missing properties".to_string();
        if let Some(last) = last
            && !is_multi_line
            && added.iter().all(|property| !property.contains('\n'))
        {
            return Some((
                title,
                vec![Edit::insert(end_of(last), format!(", {}", added.join(", ")))],
            ));
        }

        let new_line = new_line_of(text);
        let outer = indentation_at(text, open);
        let inner = match last {
            Some(last) if is_multi_line => indentation_at(text, start_of(last, file)).to_string(),
            _ => format!("{outer}{unit}"),
        };
        let line = format!("{new_line}{inner}");
        let added = added.join(",\n").replace('\n', &line);
        let Some(last) = last.filter(|_| is_multi_line) else {
            let kept = match last.map(end_of) {
                Some(end) => {
                    let next = tsrs_scanner::skip_trivia(text, end) as usize;
                    let comma = if text[next..].starts_with(',') { "" } else { "," };
                    format!(
                        "{}{comma}{}",
                        &text[open as usize..end as usize],
                        &text[end as usize..close as usize]
                    )
                }
                None => content.to_string(),
            };
            let kept = if kept.trim().is_empty() {
                String::new()
            } else {
                format!("{line}{}", kept.trim())
            };
            let content = format!("{kept}{line}{added}{new_line}{outer}");
            return Some((title, vec![Edit::replace(open, close, content)]));
        };
        // After the comma and the comment that follow the last property.
        let end = end_of(last);
        let next = tsrs_scanner::skip_trivia(text, end);
        let has_comma = text[next as usize..].starts_with(',');
        let after = if has_comma { next + 1 } else { end };
        let rest = &text[after as usize..close as usize];
        let rest = &rest[..rest.find(['\r', '\n']).unwrap_or(rest.len())];
        let at =
            if rest.trim_start().starts_with("//") { after + rest.len() as u32 } else { after };
        let edits = if has_comma {
            vec![Edit::insert(at, format!("{line}{added},"))]
        } else if at == end {
            vec![Edit::insert(end, format!(",{line}{added}"))]
        } else {
            vec![Edit::insert(end, ","), Edit::insert(at, format!("{line}{added}"))]
        };
        Some((title, edits))
    }

    /// The literal whose type is wrong; the problem is often reported for what gets the value.
    fn object_literal(&self) -> Option<P<Node>> {
        let node = ast::skip_parentheses(self.node());
        if node.kind() == Kind::ObjectLiteralExpression {
            return Some(node);
        }
        let parent = node.parent()?;
        let value = match parent.kind() {
            Kind::ReturnStatement | Kind::SatisfiesExpression => parent.expression(),
            Kind::BinaryExpression => {
                let assignment = parent.as_binary_expression();
                (assignment.left == node && assignment.operator_token.kind() == Kind::EqualsToken)
                    .then(|| assignment.right.get())
            }
            Kind::JsxAttribute => parent
                .initializer()
                .filter(|value| value.kind() == Kind::JsxExpression)
                .and_then(|value| value.expression()),
            Kind::VariableDeclaration
            | Kind::PropertyDeclaration
            | Kind::PropertyAssignment
            | Kind::Parameter
            | Kind::BindingElement => parent.initializer(),
            _ => None,
        }?;
        let value = ast::skip_parentheses(value);
        (value.kind() == Kind::ObjectLiteralExpression).then_some(value)
    }

    /// A value of the type to start from, as TypeScript chooses it. None if there is no obvious one. `outer` are the
    /// types it is part of.
    fn value_of(
        &self,
        checker: &mut Checker,
        kind: P<Type>,
        scope: P<Node>,
        unit: &str,
        quote: char,
        outer: &[P<Node>],
    ) -> Option<String> {
        let flags = kind.flags();
        if flags.intersects(TypeFlags::EnumLiteral) {
            let member = parts(kind)[0];
            let name = printed(self.selection, checker, member, scope)?;
            return (name.contains('.') && !name.starts_with("import(")).then_some(name);
        }
        let simple = [
            (TypeFlags::String | TypeFlags::TemplateLiteral, format!("{quote}{quote}")),
            (TypeFlags::Number, "0".to_string()),
            (TypeFlags::BigInt, "0n".to_string()),
            (TypeFlags::Boolean, "false".to_string()),
            (TypeFlags::Null, "null".to_string()),
        ];
        if let Some((_, value)) = simple.into_iter().find(|(known, _)| flags.intersects(*known)) {
            return Some(value);
        }
        if flags.intersects(TypeFlags::StringLiteral) {
            let value = printed(self.selection, checker, kind, scope)?;
            let content = &value[1..value.len() - 1];
            let is_plain = !content.contains(['\\', '"', '\'']);
            return Some(if is_plain { format!("{quote}{content}{quote}") } else { value });
        }
        if flags.intersects(TypeFlags::Literal) {
            return printed(self.selection, checker, kind, scope);
        }
        if flags.intersects(TypeFlags::Union) {
            let (null, others): (Vec<_>, Vec<_>) =
                parts(kind).into_iter().partition(|part| part.flags().intersects(TypeFlags::Null));
            return others
                .into_iter()
                .chain(null)
                .find_map(|part| self.value_of(checker, part, scope, unit, quote, outer));
        }
        let is_anonymous = kind.object_flags().intersects(ObjectFlags::Anonymous);
        if !is_anonymous && checker.is_array_like_type_exported(kind) {
            return Some("[]".to_string());
        }
        let symbol = kind.symbol().filter(|_| flags.intersects(TypeFlags::Object))?;
        let [declaration, ..] = symbol.declarations() else {
            return None;
        };
        if matches!(declaration.kind(), Kind::TypeLiteral | Kind::ObjectLiteralExpression) {
            // `type T = { next: T }` has no end.
            if outer.contains(declaration) {
                return None;
            }
            let outer = &[outer, &[*declaration]].concat();
            let properties: Vec<String> = required_properties(checker, kind, None)
                .into_iter()
                .map(|(name, kind)| {
                    let value = self.value_of(checker, kind, scope, unit, quote, outer);
                    property(&name, value, quote).replace('\n', &format!("\n{unit}"))
                })
                .collect();
            if properties.is_empty() {
                return Some("{}".to_string());
            }
            return Some(format!("{{\n{unit}{}\n}}", properties.join(&format!(",\n{unit}"))));
        }
        if is_anonymous
            && let [signature] = checker.get_signatures_of_type(kind, SignatureKind::Call)
        {
            let last = signature.parameters().len().saturating_sub(1);
            let parameters: Vec<String> = signature
                .parameters()
                .iter()
                .enumerate()
                .map(|(i, parameter)| {
                    let is_rest = signature.has_rest_parameter() && i == last;
                    // A pattern is called `__0`.
                    let is_named =
                        is_identifier(parameter.name()) && !parameter.name().starts_with("__");
                    let name =
                        if is_named { parameter.name().to_string() } else { format!("arg{i}") };
                    format!("{}{name}", if is_rest { "..." } else { "" })
                })
                .collect();
            return Some(format!(
                "({}) => {{\n{unit}throw new Error({quote}Function not implemented.{quote});\n}}",
                parameters.join(", ")
            ));
        }
        // The type of the class itself is anonymous.
        if !is_anonymous
            && ast::is_class_like(*declaration)
            && !ast::has_abstract_modifier(*declaration)
        {
            let class = checker.get_type_of_symbol(symbol);
            let is_simple = checker
                .get_signatures_of_type(class, SignatureKind::Construct)
                .iter()
                .any(|signature| {
                    let hidden = ModifierFlags::Private | ModifierFlags::Protected;
                    signature.min_argument_count() == 0
                        && !signature.declaration().is_some_and(|d| ast::has_modifier(d, hidden))
                });
            let name = printed(self.selection, checker, kind, scope)?;
            let is_named = is_simple && !name.starts_with("import(");
            let name = name.split('<').next()?;
            return is_named.then(|| format!("new {name}()"));
        }
        None
    }
}

/// The names and types of the properties that `kind` requires and `own` lacks.
fn required_properties(
    checker: &mut Checker,
    kind: P<Type>,
    own: Option<P<Type>>,
) -> Vec<(String, P<Type>)> {
    let mut required = Vec::new();
    for &property in checker.get_properties_of_type(kind) {
        let name = property.name();
        if property.flags().intersects(SymbolFlags::Optional)
            // A symbol, not a name.
            || name.starts_with(ast::INTERNAL_SYMBOL_NAME_PREFIX)
            || own.is_some_and(|own| checker.get_property_of_type(own, name).is_some())
        {
            continue;
        }
        required.push((name.to_string(), checker.get_type_of_symbol(property)));
    }
    required
}

fn property(name: &str, value: Option<String>, quote: char) -> String {
    let value = value.unwrap_or_else(|| "undefined".to_string());
    if is_identifier(name) {
        format!("{name}: {value}")
    } else {
        format!("{quote}{}{quote}: {value}", name.escape_debug())
    }
}

fn is_identifier(name: &str) -> bool {
    tsrs_scanner::is_identifier_text(name, tsrs_core::LanguageVariant::Standard)
}
