//! Fixes for members and calls that a class needs.

use tsrs_ast::{self as ast, Kind, ModifierFlags};
use tsrs_checker::get_declaration_modifier_flags_from_symbol_exported;
use tsrs_lsproto::{CodeActionKind, Error};

use crate::quick_fixes::{Fix, Problem};
use crate::{
    Edit, Refactoring, indentation_at, indentation_unit, inside_braces, is_script_with_types,
    new_line_of, start_of,
};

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
}
