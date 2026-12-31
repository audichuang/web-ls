//! What brings a component, directive or pipe into the scope of a template: an import declaration, and an item in the
//! `imports` of the component or of the module that declares it. Completion does this for what it inserts, and there are
//! fixes for the names that `angular_names` reports.

use std::cell::RefCell;
use std::sync::Arc;

use rustc_hash::FxHashSet;
use tsrs_ast::{Kind as SyntaxKind, Node, SourceFile, get_source_file_of_node};
use tsrs_checker::Checker;
use tsrs_core::P;
use tsrs_ls::autoimport::Export;
use tsrs_ls::lsconv::file_name_to_document_uri;
use tsrs_lsproto::{self as lsproto, CodeActionKind, Json};
use tsrs_scanner::get_token_pos_of_node;
use web_mapper::{TemplateElement, angular_imports_of, declared_names, template_names};
use web_syntax::Span;

use crate::Workspace;
use crate::angular::{Declaration, EDIT_COMMAND, Entries, Exported, Origin, Scope, Way};
use crate::angular_names::Reader;
use crate::document::Document;
use crate::imports::{Insertion, quote_of, statement};
use crate::items::Added;
use crate::project::Project;
use crate::rename::offsets;

/// The edits of a script that import something, and what they say they do.
pub struct AngularImport {
    pub title: String,
    path: Box<str>,
    edits: Vec<lsproto::TextEdit>,
}

impl AngularImport {
    fn edit(&self) -> lsproto::WorkspaceEdit {
        let changes = (file_name_to_document_uri(&self.path), self.edits.clone());
        lsproto::WorkspaceEdit {
            changes: Some(std::iter::once(changes).collect()),
            ..Default::default()
        }
    }

    /// Makes an item of completion in the document import it. An item can only edit its own file, and a command comes after
    /// what the item inserts, which moves the places in that.
    pub fn add_to<'a>(&self, item: Added<'a>, document: &Document) -> Added<'a> {
        if *document.path == *self.path {
            return item.edits(Some(self.edits.clone()));
        }
        item.command(Some(lsproto::Command {
            title: self.title.clone(),
            command: EDIT_COMMAND.to_string(),
            arguments: Some(vec![self.edit().to_json()]),
            ..Default::default()
        }))
    }
}

/// How a script can name a class of another module.
struct Source {
    specifier: String,
    /// The name that the module has for it.
    name: String,
    is_default: bool,
    /// The name that an import gives it already.
    local: Option<String>,
}

/// What a template lacks.
enum Missing<'a> {
    Element(&'a TemplateElement),
    Property(&'a TemplateElement, &'a str),
    Pipe(&'a str),
    /// By the tokens of the template that `*name` makes.
    Structural(&'a [String]),
}

impl Missing<'_> {
    fn is_in(&self, own: &Declaration, source: &str, entries: &Entries) -> bool {
        let matches = |tokens: &[String]| own.matched_by.iter().any(|one| one.is_match(tokens));
        match self {
            Missing::Element(element) => {
                let tag = element.tag.text(source);
                let mut named =
                    own.matched_by.iter().filter(|one| one.tokens.iter().any(|token| token == tag));
                named.any(|one| one.is_match(&element.tokens))
            }
            Missing::Property(element, name) => {
                matches(&element.tokens) && entries.has_input(own, name)
            }
            Missing::Pipe(name) => own.pipe.as_deref() == Some(name),
            Missing::Structural(tokens) => own.is_structural && matches(tokens),
        }
    }
}

/// Whether a script has a name at its top, also for a type.
fn is_declared(file: P<SourceFile>, name: &str) -> bool {
    let is_name = |node: Option<P<Node>>| {
        node.is_some_and(|node| node.kind() == SyntaxKind::Identifier && node.text() == name)
    };
    file.statements().nodes().iter().any(|&statement| {
        let mut is_value = false;
        declared_names(statement, &mut |own| is_value |= own.text() == name);
        is_value
            || match statement.kind() {
                SyntaxKind::ImportDeclaration => statement.import_clause().is_some_and(|clause| {
                    let clause = clause.as_import_clause();
                    is_name(clause.name)
                        || clause.named_bindings.is_some_and(|bindings| match bindings.kind() {
                            SyntaxKind::NamespaceImport => is_name(bindings.name()),
                            _ => bindings.elements().iter().any(|own| is_name(own.name())),
                        })
                }),
                _ => is_name(statement.name()),
            }
    })
}

/// The imports of values that a script has: the clause and the module.
fn value_imports(file: P<SourceFile>) -> impl Iterator<Item = (P<Node>, P<Node>)> {
    let statements = file.statements().nodes().iter();
    statements.filter(|own| own.kind() == SyntaxKind::ImportDeclaration).filter_map(|own| {
        // It can still be being written.
        let module = own.module_specifier().filter(|own| own.kind() == SyntaxKind::StringLiteral);
        Some((own.import_clause().filter(|clause| !clause.is_type_only())?, module?))
    })
}

/// The names between the braces of an import.
fn named_imports(clause: P<Node>) -> &'static [P<Node>] {
    let bindings = clause.as_import_clause().named_bindings;
    let named = bindings.filter(|own| own.kind() == SyntaxKind::NamedImports);
    named.map_or(&[], |own| own.elements())
}

/// The name that an import gives to one that it takes from a module.
fn local_name(clause: P<Node>, name: &str) -> Option<String> {
    let mut own = named_imports(clause).iter().filter(|own| !own.is_type_only());
    let own =
        own.find(|own| own.property_name().or(own.name()).is_some_and(|own| own.text() == name))?;
    Some(own.name()?.text().to_string())
}

/// Whether a file of the program exports the class of a way under a name, as a value.
fn is_exported(checker: &mut Checker, module: P<SourceFile>, name: &str, way: &Way) -> bool {
    let Some(symbol) = module.symbol() else {
        return false;
    };
    let symbol = checker.get_merged_symbol(symbol);
    let Some(export) = checker.try_get_member_in_module_exports(name, symbol) else {
        return false;
    };
    // The files of a package can go through a link.
    let inside = |path: &str| {
        path.rsplit_once("/node_modules/").map_or_else(|| path.to_string(), |(_, own)| own.into())
    };
    checker.get_type_only_alias_declaration(export).is_none()
        && checker.skip_alias(export).declarations().iter().any(|&own| {
            own.kind() == SyntaxKind::ClassDeclaration
                && own.name().is_some_and(|name| name.text() == way.class)
                && get_source_file_of_node(own)
                    .is_some_and(|file| inside(file.file_name()) == inside(way.file))
        })
}

/// The import of a class that a script has, or else a module that it imports from and that has the class, too.
fn imported(
    reader: &Reader,
    file: P<SourceFile>,
    names: &[&str],
    has: &dyn Fn(&str, &str) -> bool,
) -> Option<Source> {
    let mut module_with_it = None;
    for (clause, module) in value_imports(file) {
        let Some(exporting) = reader.module(file, module.text()) else {
            continue;
        };
        let has = |name: &str| has(exporting.file_name(), name);
        let clause = clause.as_import_clause();
        let default = clause.name.filter(|_| has("default")).map(|own| own.text().to_string());
        let bindings = clause.named_bindings;
        let public = names.iter().find(|name| has(name));
        let local = default.or_else(|| match bindings?.kind() {
            SyntaxKind::NamespaceImport => {
                Some(format!("{}.{}", bindings?.name()?.text(), public?))
            }
            SyntaxKind::NamedImports => {
                let mut own = bindings?.elements().iter().filter(|own| !own.is_type_only());
                let own = own.find(|own| {
                    own.property_name().or(own.name()).is_some_and(|name| has(name.text()))
                })?;
                Some(own.name()?.text().to_string())
            }
            _ => None,
        });
        if local.is_none() && public.is_none() {
            continue;
        }
        let source = Source {
            specifier: module.text().to_string(),
            name: public.unwrap_or(&names[0]).to_string(),
            is_default: false,
            local,
        };
        if source.local.is_some() {
            return Some(source);
        }
        module_with_it.get_or_insert(source);
    }
    module_with_it
}

/// Adds an item after the last one of a list, in the form of that. A comma and a comment can follow there.
fn append(file: P<SourceFile>, text: &str, last: P<Node>, item: &str) -> Option<Insertion> {
    let start = get_token_pos_of_node(last, file, false) as usize;
    let end = last.end().source_offset()? as usize;
    let line = &text[text[..start].rfind('\n').map_or(0, |at| at + 1)..start];
    let added = if line.trim().is_empty() {
        format!(",{}{line}{item}", new_line(text))
    } else {
        format!(", {item}")
    };
    Some((end, added))
}

fn new_line(text: &str) -> &'static str {
    if text.contains("\r\n") { "\r\n" } else { "\n" }
}

/// Imports a name, with the others from the same module if there are any, or else after the last import.
fn add_import(
    file: P<SourceFile>,
    text: &str,
    binding: &str,
    source: &Source,
) -> Option<Insertion> {
    let mut imports = value_imports(file).filter(|(_, module)| module.text() == source.specifier);
    if !source.is_default
        && let Some(last) = imports.find_map(|(clause, _)| named_imports(clause).last())
    {
        return append(file, text, *last, binding);
    }
    let mut statements = file.statements().nodes().iter().rev();
    let last = statements.find(|own| own.kind() == SyntaxKind::ImportDeclaration)?;
    let end = last.end().source_offset()? as usize;
    let semicolon = if text[..end].ends_with(';') { ";" } else { "" };
    let statement = statement(binding, &source.specifier, !source.is_default, quote_of(text));
    let new_line = new_line(text);
    let rest = text[end..].split_inclusive('\n').next().unwrap_or_default();
    let comment = rest.trim();
    let is_comment = comment.starts_with("//")
        || comment
            .strip_prefix("/*")
            .and_then(|own| own.strip_suffix("*/"))
            .is_some_and(|own| !own.contains("*/"));
    Some(if rest.ends_with('\n') && (comment.is_empty() || is_comment) {
        (end + rest.len(), format!("{statement}{semicolon}{new_line}"))
    } else {
        (end, format!("{new_line}{statement}{semicolon}"))
    })
}

/// Adds an item to the `imports` of a decorator, in the form of the list.
fn register(
    file: P<SourceFile>,
    text: &str,
    (options, list): (P<Node>, Option<P<Node>>),
    item: &str,
) -> Option<Insertion> {
    let Some(list) = list else {
        let brace = get_token_pos_of_node(options, file, false) as usize + 1;
        let after = text.get(brace..)?;
        let space = &after[..after.len() - after.trim_start().len()];
        let space = if space.is_empty() { " " } else { space };
        return Some((brace, format!("{space}imports: [{item}],")));
    };
    match list.elements().last() {
        Some(last) => append(file, text, *last, item),
        None => Some((get_token_pos_of_node(list, file, false) as usize + 1, item.to_string())),
    }
}

impl Workspace {
    /// The imports that bring each of the declarations into the scope, the most direct first. There are none for a class
    /// that its package does not export, and if the `imports` are not a list that is written in the decorator.
    pub(crate) fn angular_imports(
        &self,
        project: &Project,
        scope: &Scope,
        wanted: &[&Declaration],
    ) -> Result<Vec<Vec<AngularImport>>, lsproto::Error> {
        let none = || wanted.iter().map(|_| Vec::new()).collect();
        let (program, _) = project.ls.get_program_and_file(project.uri);
        let mut reader = self.angular_reader(program);
        let own = (&*scope.own.0, &*scope.own.1);
        // Another class can have the name of the component.
        let mut owners = scope.owners.iter().map(|(file, class)| (&**file, &**class));
        let target = match owners.len() {
            0 => Some(own),
            _ => owners.find(|own_module| {
                reader.lists(*own_module, |module| &module.declarations, own) == Some(true)
            }),
        };
        let Some((path, class)) = target else {
            return Ok(none());
        };
        let Some(file) = program.get_source_file(path) else {
            return Ok(none());
        };
        let Some(list) = angular_imports_of(file, class) else {
            return Ok(none());
        };
        let text = file.original_text();
        let document = self.other_document(path, text.into());
        let entries = scope.entries();
        let ways: Vec<Vec<Way>> = wanted.iter().map(|own| scope.ways(own)).collect();

        let others = || {
            let ways = ways.iter().flatten();
            ways.filter(|way| *way.file != *path && !way.is_internal())
        };
        let names: FxHashSet<&str> = others().flat_map(|way| entries.names(way.class)).collect();
        let mut names: Vec<&str> = names.into_iter().collect();
        names.sort_unstable();
        let is_wanted = |export: &Export| {
            let name = if export.is_default() { "default" } else { export.name() };
            !export.is_type_only
                && others().any(|way| entries.has(&export.module_file_name, name, way))
        };
        let mut found = Vec::new();
        if !names.is_empty() {
            (found, _) = project.ls.importable_exports(
                project.ctx,
                project.uri,
                &names,
                true,
                usize::MAX,
                &is_wanted,
            )?;
        }

        let checker = RefCell::new(program.get_type_checker_for_file(project.ctx, file));
        let has = |module: &str, name: &str, way: &Way| {
            entries.has(module, name, way)
                && program
                    .get_source_file(module)
                    .is_none_or(|file| is_exported(&mut checker.borrow_mut(), file, name, way))
        };
        let import = |reader: &Reader, way: &Way| -> Option<AngularImport> {
            let mut insertions = Vec::new();
            let mut add = |source: Source| {
                if source.local.is_some() {
                    return source.local;
                }
                let name = &source.name;
                let mut names = (1..).map(|i| format!("{name}_{i}"));
                let mut local = name.clone();
                while is_declared(file, &local) {
                    local = names.next().unwrap_or_default();
                }
                let binding = if source.is_default || local == *name {
                    local.clone()
                } else {
                    format!("{name} as {local}")
                };
                insertions.push(add_import(file, text, &binding, &source)?);
                Some(local)
            };
            let (title, item) = if *way.file == *path {
                let title = format!("Import {} on {class}", way.class);
                let start = |name: &str| {
                    let mut statements = file.statements().nodes().iter();
                    let class = statements.find(|own| {
                        own.kind() == SyntaxKind::ClassDeclaration
                            && own.name().is_some_and(|own| own.text() == name)
                    })?;
                    class.pos().source_offset()
                };
                // A decorator cannot use a class that comes after it.
                if start(way.class)? < start(class)? {
                    (title, way.class.to_string())
                } else {
                    let source = Source {
                        specifier: "@angular/core".to_string(),
                        name: "forwardRef".to_string(),
                        is_default: false,
                        local: value_imports(file)
                            .filter(|(_, module)| module.text() == "@angular/core")
                            .find_map(|(clause, _)| local_name(clause, "forwardRef")),
                    };
                    let function = add(source)?;
                    (title, format!("{function}(() => {})", way.class))
                }
            } else {
                // The paths are those for this script, and not for the template, which can be elsewhere.
                let source = |module: &str, name: &str, is_default: bool| {
                    let specifier = project.ls.module_specifier(file, module)?;
                    Some(Source { specifier, name: name.to_string(), is_default, local: None })
                };
                let exported = || {
                    let exports = found.iter().filter(|own| {
                        let name = if own.is_default { "default" } else { &own.name };
                        has(&own.module_file, name, way)
                    });
                    let sources = exports.filter_map(|own| {
                        let name = if own.is_default { way.class } else { &own.name };
                        if matches!(way.origin, Origin::File(_)) {
                            return source(&own.module_file, name, own.is_default);
                        }
                        Some(Source {
                            specifier: own.module_specifier.clone(),
                            name: name.to_string(),
                            is_default: own.is_default,
                            local: None,
                        })
                    });
                    // Like TypeScript: the shortest path, but not the index of a directory that this file is in, as that
                    // can import this file.
                    sources.min_by_key(|own| {
                        let path = own.specifier.trim_end_matches("/index");
                        let is_around = path.split('/').all(|part| part == "." || part == "..");
                        (own.name != way.class, is_around, own.specifier.matches('/').count())
                    })
                };
                // Nothing of the program imports it yet, or it is in a package that TypeScript's index leaves out, as its
                // types add to those of another package that is not installed.
                let unlisted = || {
                    let is_unlisted = way.export != Exported::No
                        && (matches!(way.origin, Origin::Package(_))
                            || program.get_source_file(way.file).is_none());
                    let is_default = way.export == Exported::Default;
                    is_unlisted.then(|| source(way.file, way.class, is_default))?
                };
                let has = |module: &str, name: &str| has(module, name, way);
                let source = imported(reader, file, &entries.names(way.class), &has);
                let source = source.or_else(exported).or_else(unlisted)?;
                let specifier = source.specifier.clone();
                let local = add(source)?;
                (format!("Import {local} from '{specifier}' on {class}"), local)
            };
            insertions.push(register(file, text, list, &item)?);
            let edits = insertions.into_iter().map(|(at, new_text)| lsproto::TextEdit {
                range: document.range(Span::new(at, at)),
                new_text,
            });
            Some(AngularImport { title, path: path.into(), edits: edits.collect() })
        };
        let imports = wanted.iter().zip(&ways).map(|(declaration, ways)| {
            let class = (declaration.file(), declaration.class());
            let mut imports = Vec::new();
            // Whether one is there, or the one that it is for.
            let mut is_found: Vec<bool> = Vec::with_capacity(ways.len());
            for way in ways {
                let mut found = way.instead_of.is_some_and(|other| is_found[other]);
                // The names of modules in `paths` are only known to the program.
                let mut is_other = || {
                    let module = (way.file, way.class);
                    module != class
                        && !reader
                            .lists(module, |own| &own.exports, class)
                            .unwrap_or_else(|| entries.is_clear(way))
                };
                if !found && !way.is_internal() && !is_other() {
                    let import = import(&reader, way);
                    found = import.is_some();
                    imports.extend(import);
                }
                is_found.push(found);
            }
            imports
        });
        Ok(imports.collect())
    }

    /// The fixes for names of a template that the scope of its component lacks: elements (8001), properties (8002) and
    /// pipes (8004). `*name` has one without a problem, as Angular only warns about it.
    pub(crate) fn import_fixes(
        &self,
        project: &Project,
        path: &str,
        params: &lsproto::CodeActionParams,
        actions: &mut Vec<lsproto::CommandOrCodeAction>,
    ) -> Result<(), lsproto::Error> {
        let kind = CodeActionKind::QUICK_FIX;
        let mut only = params.context.only.iter().flatten().peekable();
        if only.peek().is_some() && !only.any(|asked| asked.contains(kind)) {
            return Ok(());
        }
        let asked: Vec<&lsproto::Diagnostic> = params
            .context
            .diagnostics
            .iter()
            .filter(|own| own.source.as_deref() == Some(crate::template::SOURCE))
            .filter(|own| {
                let code = own.code.as_ref().and_then(|code| code.integer);
                // The scope below is that of the first component.
                let is_of_other = own
                    .message
                    .string
                    .as_deref()
                    .is_some_and(|text| text.contains(crate::angular_names::OTHER_COMPONENT));
                matches!(code, Some(8001 | 8002 | 8004)) && !is_of_other
            })
            .collect();
        let (program, file) = project.ls.get_program_and_file(project.uri);
        let text = file.original_text();
        let line = text.split('\n').nth(params.range.start.line as usize);
        if asked.is_empty() && line.is_none_or(|line| !line.contains('*')) {
            return Ok(());
        }
        let Some(document) = self.templates_in(path, text).filter(|own| self.is_angular(own))
        else {
            return Ok(());
        };
        let templates = template_names(file, text);
        let elements = || templates.iter().flat_map(|own| &own.elements);
        let mut missing = Vec::new();
        for diagnostic in asked {
            let (start, end) = offsets(&document, diagnostic.range);
            let span = web_mapper::Span::new(start, end);
            let element = elements().find(|own| own.tag == span).map(Missing::Element);
            let property = || {
                let element = elements().find(|own| own.bound.contains(&span))?;
                Some(Missing::Property(element, span.text(text)))
            };
            let pipe = || {
                let mut pipes = templates.iter().flat_map(|own| &own.pipes);
                pipes.any(|own| *own == span).then(|| Missing::Pipe(span.text(text)))
            };
            if let Some(found) = element.or_else(property).or_else(pipe) {
                missing.push((found, start as u32, Some(diagnostic)));
            }
        }
        let cursor = document.offset(params.range.start);
        for (name, tokens) in templates.iter().flat_map(|own| &own.structural) {
            if name.start <= cursor + 1 && cursor <= name.end {
                missing.push((Missing::Structural(tokens), name.start, None));
            }
        }
        let mut fixes: Vec<lsproto::CodeAction> = Vec::new();
        for (missing, offset, diagnostic) in missing {
            let scope = self.angular_scope(&document, offset, Some(program));
            let entries = scope.entries();
            let of = |list: &'_ [Arc<Declaration>]| -> Vec<Arc<Declaration>> {
                let list = list.iter().filter(|own| missing.is_in(own, text, &entries));
                list.cloned().collect()
            };
            let mut wanted = of(&scope.available);
            // Without a problem nothing says that it is not in the scope.
            if diagnostic.is_none() && !wanted.is_empty() {
                continue;
            }
            wanted.append(&mut of(&scope.importable));
            // Another application in the workspace can have one like it.
            let is_known = |own: &Declaration| program.get_source_file(own.file()).is_some();
            let is_own = |own: &Declaration| !own.file().contains("/node_modules/");
            if wanted.iter().any(|own| is_own(own) && is_known(own)) {
                wanted.retain(|own| !is_own(own) || is_known(own));
            }
            let wanted: Vec<&Declaration> = wanted.iter().map(|own| &**own).collect();
            let imports = self.angular_imports(project, &scope, &wanted)?;
            for import in imports.iter().flatten() {
                // An element and its properties can lack the same one.
                if let Some(fix) = fixes.iter_mut().find(|own| {
                    own.title == import.title && own.edit.as_ref() == Some(&import.edit())
                }) {
                    let own = fix.diagnostics.get_or_insert_default();
                    own.extend(diagnostic.filter(|new| !own.contains(new)).cloned());
                    continue;
                }
                fixes.push(lsproto::CodeAction {
                    title: import.title.clone(),
                    kind: Some(kind),
                    diagnostics: diagnostic.map(|own| vec![own.clone()]),
                    edit: Some(import.edit()),
                    ..Default::default()
                });
            }
        }
        if let [fix] = &mut *fixes {
            fix.is_preferred = Some(true);
        }
        actions.extend(fixes.into_iter().map(|fix| lsproto::CommandOrCodeAction {
            code_action: Some(fix),
            ..Default::default()
        }));
        Ok(())
    }
}
