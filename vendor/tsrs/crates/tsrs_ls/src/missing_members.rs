//! Declarations of members that a class needs, for fixes outside of this crate (tsrs-only, no Go counterpart).

use std::sync::Arc;

use tsrs_ast::{Node, SourceFile, Symbol};
use tsrs_core::context::{Context, locale_from_context};
use tsrs_core::{P, TextRange};
use tsrs_lsproto as lsproto;

use crate::codeactions::CodeFixContext;
use crate::codeactions_fixclassincorrectlyimplementsinterface::{create_import_adder, get_changes};
use crate::codeactions_missingmemberfixer::{new_missing_member_fixer, preserveOptionalFlags};
use crate::{LanguageService, change};

impl LanguageService {
    /// Declares `members` at the start of the class, as the fix for interfaces does, and imports their types. Empty if
    /// the class cannot be edited.
    ///
    /// Fails like completion does while the exports are not indexed; the server then indexes them and asks again.
    pub fn declare_members(
        &self,
        ctx: &Context,
        file: P<SourceFile>,
        class: P<Node>,
        members: &[P<Symbol>],
    ) -> Result<Vec<lsproto::TextEdit>, lsproto::Error> {
        let program = self.get_program();
        let fix_context = CodeFixContext {
            source_file: file,
            span: TextRange::default(),
            error_code: 0,
            program,
            ls: self,
            diagnostic: None,
        };
        let mut checker = program.get_type_checker_for_file(ctx, file);
        let mut import_adder = create_import_adder(ctx, &fix_context, &mut checker)?;
        let mut tracker = change::new_tracker(
            ctx,
            &program.options(),
            self.format_options(),
            Arc::clone(&self.converters),
        );
        for &member in members {
            let nodes = new_missing_member_fixer(
                &tracker,
                program,
                &mut checker,
                self.user_preferences().clone(),
                import_adder.as_deref_mut(),
                locale_from_context(ctx),
            )
            .create_member_from_symbol(
                member,
                class,
                file,
                None, /*body*/
                preserveOptionalFlags::All,
                false, /*abstract*/
            );
            for node in nodes {
                tracker.insert_member_at_start(file, class, node);
            }
        }
        Ok(get_changes(&mut tracker, import_adder.as_deref_mut(), file))
    }
}
