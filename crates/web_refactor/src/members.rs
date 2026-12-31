//! Fixes for members and calls that a class needs.

use tsrs_ast::{self as ast, Kind, ModifierFlags, Node};
use tsrs_checker::{ContextFlags, get_declaration_modifier_flags_from_symbol_exported};
use tsrs_core::P;
use tsrs_lsproto::{CodeActionKind, Error};

use crate::extract_function::{mentions_type_parameter, printed};
use crate::move_to_file::quote_of;
use crate::quick_fixes::{Fix, Problem};
use crate::{
    Edit, Refactoring, end_of, indentation_at, indentation_unit, inside_braces,
    is_script_with_types, new_line_of, start_of,
};

/// `this.name` with the class that `this` is of, and whether it is the class itself rather than an instance.
pub fn own_access(name: P<Node>) -> Option<(P<Node>, P<Node>, bool)> {
    let access = name.parent()?;
    if access.kind() != Kind::PropertyAccessExpression
        || access.as_property_access_expression().expression.kind() != Kind::ThisKeyword
        || name.kind() != Kind::Identifier
    {
        return None;
    }
    let member = ast::get_this_container(access, false, false);
    let class = member.parent().filter(|&parent| ast::is_class_like(parent))?;
    Some((access, class, ast::is_static(member)))
}

impl Problem<'_> {
    /// Declares the abstract members of the base that the class does not have.
    pub fn implement_abstract(&self) -> Result<Option<Refactoring>, Error> {
        let selection = self.selection;
        let file = selection.file;
        let token = tsrs_astnav::get_token_at_position(file, self.start);
        let Some(class) = ast::get_containing_class(token) else {
            return Ok(None);
        };
        let (Some(symbol), Some(base)) =
            (class.symbol(), ast::get_class_extends_heritage_element(class))
        else {
            return Ok(None);
        };
        if !is_script_with_types(file) {
            return Ok(None);
        }
        let missing: Vec<_> = {
            let program = selection.ls.get_program();
            let mut checker = program.get_type_checker_for_file(selection.ctx, file);
            let class = checker.get_declared_type_of_symbol(symbol);
            // The class says what is missing, the base has the types as written, such as `this`.
            let base = checker.get_type_at_location(base);
            let members = checker.get_properties_of_type(base).iter().copied();
            members
                .filter(|member| {
                    checker.get_property_of_type(class, member.name()).is_some_and(|own| {
                        let flags = get_declaration_modifier_flags_from_symbol_exported(own);
                        flags.intersects(ModifierFlags::Abstract)
                            && !flags.intersects(ModifierFlags::Private)
                    })
                })
                .collect()
        };
        let edits = selection.ls.declare_members(selection.ctx, file, class, &missing)?;
        if edits.is_empty() {
            return Ok(None);
        }
        let title = "Implement inherited abstract class";
        let mut fix = Refactoring::new(title, CodeActionKind::QUICK_FIX, Vec::new());
        fix.declarations = edits;
        Ok(Some(fix))
    }

    /// Calls the constructor of the base first, with the parameters it needs if this one has them.
    pub fn call_super(&self) -> Option<Fix> {
        let file = self.selection.file;
        let text = self.text();
        let token = tsrs_astnav::get_token_at_position(file, self.start);
        let constructor = ast::find_ancestor(token, |node| node.kind() == Kind::Constructor)?;
        let body = constructor.body()?;
        let base = ast::get_class_extends_heritage_element(constructor.parent()?)?;
        let arguments = {
            let program = self.selection.ls.get_program();
            let mut checker = program.get_type_checker_for_file(self.selection.ctx, file);
            let signatures = checker.get_base_constructors(base);
            let own = constructor.parameters();
            let mut passed = signatures.iter().filter_map(|signature| {
                let needed = &signature.parameters()[..signature.min_argument_count()];
                let is_passed = needed.iter().all(|&parameter| {
                    let own = own.iter().find(|own| {
                        own.name().is_some_and(|name| {
                            name.kind() == Kind::Identifier && name.text() == parameter.name()
                        })
                    });
                    own.is_some_and(|&own| {
                        let own = checker.get_type_at_location(own);
                        let parameter = checker.get_type_of_symbol(parameter);
                        checker.is_type_assignable_to_exported(own, parameter)
                    })
                });
                is_passed.then(|| {
                    needed.iter().map(|parameter| parameter.name()).collect::<Vec<_>>().join(", ")
                })
            });
            passed.next().unwrap_or_default()
        };
        let call = format!("super({arguments});");
        let (open, close) = inside_braces(body, file)?;
        let new_line = new_line_of(text);
        let outer = indentation_at(text, start_of(constructor, file));
        let inner = format!("{new_line}{outer}{}", indentation_unit(text));
        let content = &text[open as usize..close as usize];
        let edit = if content.trim().is_empty() {
            Edit::replace(open, close, format!("{inner}{call}{new_line}{outer}"))
        } else if content.contains('\n') {
            Edit::insert(open, format!("{inner}{call}"))
        } else {
            Edit::insert(open, format!(" {call}"))
        };
        Some(("Add missing 'super()' call".to_string(), vec![edit]))
    }

    /// `this.f(a, 1)` where the class has no `f`.
    pub fn declare_method(&self) -> Option<Fix> {
        let file = self.selection.file;
        let text = self.text();
        let name = self.node();
        let (access, class, is_static) = own_access(name)?;
        let call = access.parent().filter(|call| {
            call.kind() == Kind::CallExpression && call.expression() == Some(access)
        })?;
        if !call.type_arguments().is_empty() {
            return None;
        }
        let parameters = self.parameters_for(call, class)?;
        let user = call.parent()?;
        let user = if user.kind() == Kind::AwaitExpression { user.parent()? } else { user };
        let result = if user.kind() == Kind::ExpressionStatement || !is_script_with_types(file) {
            String::new()
        } else {
            let program = self.selection.ls.get_program();
            let mut checker = program.get_type_checker_for_file(self.selection.ctx, file);
            let kind = checker
                .get_contextual_type_exported(call, ContextFlags::None)
                .filter(|&kind| !mentions_type_parameter(kind))
                .and_then(|kind| printed(self.selection, &mut checker, kind, class));
            format!(": {}", kind.as_deref().unwrap_or("any"))
        };
        let new_line = new_line_of(text);
        let unit = indentation_unit(text);
        let quote = quote_of(file);
        let member = ast::find_ancestor(access, |node| node.parent() == Some(class))?;
        let follows = matches!(
            member.kind(),
            Kind::MethodDeclaration | Kind::Constructor | Kind::GetAccessor | Kind::SetAccessor
        );
        let next = if follows { member } else { *class.members().first()? };
        let start = tsrs_scanner::get_token_pos_of_node(next, file, true);
        let indentation = indentation_at(text, start);
        let method = format!(
            "{}{}({parameters}){result} {{{new_line}{indentation}{unit}throw new Error({quote}Method not implemented.{quote});{new_line}{indentation}}}",
            if is_static { "static " } else { "" },
            name.text(),
        );
        let edit = if follows {
            Edit::insert(end_of(member), format!("{new_line}{indentation}{method}"))
        } else {
            Edit::insert(start, format!("{method}{new_line}{indentation}"))
        };
        Some((format!("Declare method '{}'", name.text()), vec![edit]))
    }
}
