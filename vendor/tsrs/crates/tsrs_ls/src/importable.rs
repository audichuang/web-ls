//! The exports a file can import, for documents whose completion is not TypeScript's (tsrs-only, no Go counterpart).

use tsrs_ast::SourceFile;
use tsrs_core::P;
use tsrs_core::context::Context;
use tsrs_lsproto as lsproto;
use tsrs_modulespecifiers::{ModuleSpecifierOptions, get_module_specifiers_for_file_with_info};

use crate::LanguageService;
use crate::autoimport::{Export, QueryKind};

/// An export with the import declaration that makes it available.
pub struct Importable {
    pub name: String,
    pub module_specifier: String,
    /// Whether it is the default export of the module.
    pub is_default: bool,
    /// The file that exports it, which need not declare it.
    pub module_file: String,
}

impl Export {
    /// Whether it is the default export of the module. `name()` is one for an import then.
    pub fn is_default(&self) -> bool {
        self.is_renameable()
    }
}

impl LanguageService {
    /// How an automatic import in a file of the program names another file of the project, which need not be in the
    /// program.
    pub fn module_specifier(&self, from: P<SourceFile>, file_name: &str) -> Option<String> {
        let program = self.get_program();
        let (specifiers, _) = get_module_specifiers_for_file_with_info(
            from,
            file_name,
            &program.options(),
            program,
            &self.user_preferences().module_specifier_preferences(),
            ModuleSpecifierOptions::default(),
            true,
        );
        specifiers.into_iter().find(|specifier| !specifier.contains("/node_modules/"))
    }

    /// The exports that match one of the queries, the closest matches first, and whether there are more than `limit`.
    /// With `is_exact` a query is a name, otherwise the letters of one in their order.
    ///
    /// Fails like completion does while the exports are not indexed; the server then indexes them and asks again.
    pub fn importable_exports(
        &self,
        ctx: &Context,
        uri: &lsproto::DocumentUri,
        queries: &[&str],
        is_exact: bool,
        limit: usize,
        is_wanted: &dyn Fn(&Export) -> bool,
    ) -> Result<(Vec<Importable>, bool), lsproto::Error> {
        let (program, file) = self.get_program_and_file(uri);
        let mut checker = program.get_type_checker_for_file(ctx, file);
        let view = self.get_prepared_auto_import_view(file, &mut checker)?;
        let kind = if is_exact { QueryKind::ExactMatch } else { QueryKind::WordPrefix };
        let mut found = Vec::new();
        for query in queries {
            let mut exports = view.search(query, kind);
            exports.retain(|export| is_wanted(export));
            if !is_exact {
                let query = query.to_lowercase();
                exports.sort_by_cached_key(|export| {
                    let name = export.name().to_lowercase();
                    (!name.starts_with(&query), !name.contains(&query), name)
                });
            }
            found.extend(exports);
        }
        let is_cut = found.len() > limit;
        found.truncate(limit);
        let importable = view
            .get_fixes_of(found, None, false, false)
            .into_iter()
            .filter(|found| {
                let kind = found.fix.import_kind;
                kind == lsproto::ImportKind::NAMED || kind == lsproto::ImportKind::DEFAULT
            })
            .map(|found| Importable {
                name: found.fix.name.clone(),
                module_specifier: found.fix.module_specifier.clone(),
                is_default: found.fix.import_kind == lsproto::ImportKind::DEFAULT,
                module_file: found.export.module_file_name.clone(),
            })
            .collect();
        Ok((importable, is_cut))
    }
}
