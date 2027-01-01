//! Other forms of imports and exports.

use rustc_hash::FxHashSet;
use tsrs_ast::{self as ast, Kind, ModifierFlags, Node, SourceFile};
use tsrs_core::P;
use tsrs_core::collections::OrderedMap;
use tsrs_lsproto::CodeActionKind;

use crate::extract_variable::unique_name;
use crate::signature::references;
use crate::{Edit, Refactoring, Selection, end_of, module_path, start_of, text_of, walk};

/// `import * as a from "b"` and `import { c } from "b"`, with the cursor in the names.
pub fn convert_import(selection: &Selection) -> Option<Refactoring> {
    let file = selection.file;
    if file.is_content_mapped() {
        return None;
    }
    let token = tsrs_astnav::get_token_at_position(file, selection.start);
    let bindings = ast::find_ancestor(token, |node| {
        matches!(node.kind(), Kind::NamespaceImport | Kind::NamedImports)
    })?;
    if bindings.kind() == Kind::NamespaceImport {
        to_named(selection, bindings)
    } else {
        to_namespace(selection, bindings)
    }
}

fn to_named(selection: &Selection, bindings: P<Node>) -> Option<Refactoring> {
    let file = selection.file;
    // `import a, * as b`
    let clause = bindings.parent()?;
    if clause.as_import_clause().name.is_some() {
        return None;
    }
    let name = bindings.name()?;
    let mut accesses = Vec::new();
    for reference in references(selection, name)? {
        if reference == name {
            continue;
        }
        let parent = reference.parent()?;
        let member = match parent.kind() {
            Kind::PropertyAccessExpression if parent.expression() == Some(reference) => {
                parent.name()?
            }
            Kind::QualifiedName if parent.as_qualified_name().left == reference => {
                parent.as_qualified_name().right
            }
            // The namespace itself is a value here.
            _ => return None,
        };
        if member.kind() != Kind::Identifier || member.text() == "default" {
            return None;
        }
        accesses.push((parent, member.text()));
    }
    let mut names: OrderedMap<&str, String> = OrderedMap::default();
    let mut edits = Vec::new();
    for (access, member) in accesses {
        let local = names.entry(member).or_insert_with(|| {
            if is_name_free(file, member) {
                member.to_string()
            } else {
                unique_name(selection, member)
            }
        });
        edits.push(Edit::replace(start_of(access, file), end_of(access), local.as_str()));
    }
    if names.is_empty() {
        return None;
    }
    let list: Vec<String> = names
        .iter()
        .map(
            |(&member, local)| {
                if *member == **local { local.clone() } else { format!("{member} as {local}") }
            },
        )
        .collect();
    let list = format!("{{ {} }}", list.join(", "));
    edits.push(Edit::replace(start_of(bindings, file), end_of(bindings), list));
    Some(Refactoring::new(
        "Convert namespace import to named imports",
        CodeActionKind::REFACTOR_REWRITE,
        edits,
    ))
}

/// Whether the file has no variable or type with the name.
fn is_name_free(file: P<SourceFile>, name: &str) -> bool {
    let mut is_free = true;
    walk(file.as_node(), &mut |node| {
        let is_member = |parent: P<Node>| {
            parent.kind() == Kind::PropertyAccessExpression && parent.name() == Some(node)
                || parent.kind() == Kind::QualifiedName && parent.as_qualified_name().right == node
        };
        is_free &= node.kind() != Kind::Identifier
            || node.text() != name
            || node.parent().is_some_and(is_member);
    });
    is_free
}

fn to_namespace(selection: &Selection, bindings: P<Node>) -> Option<Refactoring> {
    let file = selection.file;
    let clause = bindings.parent()?;
    if clause.as_import_clause().name.is_some() || bindings.elements().is_empty() {
        return None;
    }
    let specifier =
        module_path(clause.parent()?).filter(|path| !path.is_empty()).unwrap_or("module");
    let last = specifier.rsplit('/').find(|part| !part.starts_with('.') && !part.is_empty())?;
    let mut base = String::new();
    let mut is_start = false;
    for c in last.split('.').next()?.chars() {
        if c.is_alphanumeric() || c == '_' {
            if is_start && !base.is_empty() {
                base.extend(c.to_uppercase());
            } else {
                base.push(c);
            }
            is_start = false;
        } else {
            is_start = true;
        }
    }
    if base.is_empty() || base.starts_with(|c: char| c.is_ascii_digit()) {
        base.insert_str(0, "ns");
    }
    let namespace = unique_name(selection, &base);
    let mut edits = Vec::new();
    for &element in bindings.elements() {
        // `import { type A }` and `import { default as a }`
        if element.is_type_only() {
            return None;
        }
        let name = element.name()?;
        let imported = element.property_name().unwrap_or(name);
        if imported.kind() != Kind::Identifier || imported.text() == "default" {
            return None;
        }
        let imported = imported.text();
        for reference in references(selection, name)? {
            if reference == name || Some(reference) == element.property_name() {
                continue;
            }
            // The declaration, and uses in other files.
            if ast::get_source_file_of_node(reference) != Some(file) {
                continue;
            }
            if ast::find_ancestor(reference, |node| node == clause).is_some() {
                continue;
            }
            let parent = reference.parent()?;
            let member = format!("{namespace}.{imported}");
            match parent.kind() {
                Kind::ExportSpecifier => return None,
                Kind::ShorthandPropertyAssignment => {
                    let text = format!("{}: {member}", reference.text());
                    edits.push(Edit::replace(start_of(reference, file), end_of(reference), text));
                }
                _ => {
                    edits.push(Edit::replace(start_of(reference, file), end_of(reference), member));
                }
            }
        }
    }
    let list = format!("* as {namespace}");
    edits.push(Edit::replace(start_of(bindings, file), end_of(bindings), list));
    Some(Refactoring::new(
        "Convert named imports to namespace import",
        CodeActionKind::REFACTOR_REWRITE,
        edits,
    ))
}

/// `export default function a` and `export function a`, with the imports of other files.
pub fn convert_export(selection: &Selection) -> Option<Refactoring> {
    let file = selection.file;
    if file.is_content_mapped() || file.is_declaration_file() {
        return None;
    }
    let token = tsrs_astnav::get_token_at_position(file, selection.start);
    let statement = ast::find_ancestor(token, |node| {
        node.parent().is_some_and(|parent| parent.kind() == Kind::SourceFile)
    })?;
    if !matches!(statement.kind(), Kind::FunctionDeclaration | Kind::ClassDeclaration)
        || !ast::has_syntactic_modifier(statement, ModifierFlags::Export)
    {
        return None;
    }
    let name = statement.name()?;
    // The cursor is on `export default function name`.
    if selection.start > end_of(name) {
        return None;
    }
    let text = file.text();
    let start = start_of(statement, file) as usize;
    let head = &text[start..start_of(name, file) as usize];
    let is_default = ast::has_syntactic_modifier(statement, ModifierFlags::Default);
    let export = start + head.find("export")?;
    let mut own = Vec::new();
    if is_default {
        let default = start + head.find("default")?;
        let rest = text[default + "default".len()..].trim_start();
        own.push(Edit::replace(default as u32, (text.len() - rest.len()) as u32, ""));
    } else {
        let has_default = file.statements().nodes().iter().any(|&other| {
            other.kind() == Kind::ExportAssignment
                || ast::has_syntactic_modifier(other, ModifierFlags::Default)
        });
        // Overloads would each need it, and other exports can have the name.
        let is_overloaded = file.statements().nodes().iter().any(|&other| {
            other != statement && other.name().is_some_and(|own| own.text() == name.text())
        });
        if has_default || is_overloaded {
            return None;
        }
        own.push(Edit::insert((export + "export".len()) as u32, " default"));
    }

    let mut others: OrderedMap<P<SourceFile>, Vec<Edit>> = OrderedMap::default();
    let mut seen = FxHashSet::default();
    for reference in references(selection, name)? {
        let other = ast::get_source_file_of_node(reference)?;
        if other == file {
            continue;
        }
        let declaration = ast::find_ancestor(reference, |node| {
            matches!(
                node.kind(),
                Kind::ImportDeclaration | Kind::ExportDeclaration | Kind::ImportEqualsDeclaration
            )
        });
        let Some(declaration) = declaration else {
            // `import("./a").then(m => m.name)` and `ns.name`; other uses go through an import.
            let is_member = reference.parent().is_some_and(|parent| match parent.kind() {
                Kind::PropertyAccessExpression => parent.expression() != Some(reference),
                Kind::QualifiedName => parent.as_qualified_name().right == reference,
                _ => false,
            });
            if is_member {
                return None;
            }
            continue;
        };
        if declaration.kind() != Kind::ImportDeclaration || other.is_content_mapped() {
            return None;
        }
        if !seen.insert(declaration) {
            continue;
        }
        let clause = declaration.import_clause()?;
        let edit = convert_clause(other, clause, name.text(), is_default)?;
        others.entry(other).or_default().push(edit);
    }
    // `import("./a")` and a re-export of everything do not name it.
    if is_default && imports_everything(selection) {
        return None;
    }
    let title = if is_default {
        "Convert default export to named export"
    } else {
        "Convert named export to default export"
    };
    let mut refactoring = Refactoring::new(title, CodeActionKind::REFACTOR_REWRITE, own);
    refactoring.other_files = others.into_iter().collect();
    Some(refactoring)
}

/// Whether some file uses this one as a whole: `import("./a")`, whose `default` has no reference.
fn imports_everything(selection: &Selection) -> bool {
    let name = selection.file.file_name().rsplit('/').next().unwrap_or_default();
    let stem = name.split('.').next().unwrap_or_default();
    selection.ls.get_program().get_source_files().iter().any(|&file| {
        if file.is_declaration_file() || !file.text().contains("import(") {
            return false;
        }
        let mut found = false;
        walk(file.as_node(), &mut |node| {
            found |= ast::is_import_call(node)
                && node.arguments().first().is_none_or(|path| text_of(*path, file).contains(stem));
        });
        found
    })
}

/// The import clause with `exported` as a name of its list, or as its default.
fn convert_clause(
    file: P<SourceFile>,
    clause: P<Node>,
    exported: &str,
    from_default: bool,
) -> Option<Edit> {
    let own = clause.as_import_clause();
    let bindings = own.named_bindings;
    if bindings.is_some_and(|bindings| bindings.kind() == Kind::NamespaceImport) {
        return None;
    }
    let mut default = own.name.map(|name| name.text().to_string());
    let mut named = Vec::new();
    for &element in bindings.map_or(&[][..], |bindings| bindings.elements()) {
        let local = element.name()?.text();
        let imported = element.property_name().map_or(local, |name| name.text());
        if !from_default && imported == exported {
            if element.is_type_only() || default.is_some() {
                return None;
            }
            default = Some(local.to_string());
        } else if from_default && imported == "default" {
            named.push(if local == exported {
                local.to_string()
            } else {
                format!("{exported} as {local}")
            });
        } else {
            named.push(text_of(element, file).to_string());
        }
    }
    if from_default && let Some(local) = default.take() {
        let item = if local == exported { local } else { format!("{exported} as {local}") };
        named.insert(0, item);
    }
    let mut parts: Vec<String> = default.into_iter().collect();
    if !named.is_empty() {
        parts.push(format!("{{ {} }}", named.join(", ")));
    }
    // `import type` is a part of the clause.
    let start = own.name.or(bindings)?;
    let end = bindings.or(own.name)?;
    Some(Edit::replace(start_of(start, file), end_of(end), parts.join(", ")))
}
