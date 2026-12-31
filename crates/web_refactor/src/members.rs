//! Fixes for members that a class needs.

use tsrs_ast::{self as ast, ModifierFlags};
use tsrs_checker::get_declaration_modifier_flags_from_symbol_exported;
use tsrs_lsproto::{CodeActionKind, Error};

use crate::quick_fixes::Problem;
use crate::{Refactoring, is_script_with_types};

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
}
