//! The supertypes and subtypes of classes and interfaces.

use rustc_hash::FxHashSet;
use tsrs_ast::{self as ast, Kind, Node, SourceFile, Symbol};
use tsrs_checker::Checker;
use tsrs_core::context::Context;
use tsrs_core::{P, TextRange};
use tsrs_ls::LanguageService;
use tsrs_ls::lsconv::file_name_to_document_uri;
use tsrs_lsproto::{self as lsproto, TypeHierarchyItem};
use tsrs_scanner::get_token_pos_of_node;
use tsrs_spanmap::Feature;

fn is_type(node: P<Node>) -> bool {
    ast::is_class_like(node)
        || matches!(node.kind(), Kind::InterfaceDeclaration | Kind::TypeAliasDeclaration)
}

fn symbol_at(checker: &mut Checker, node: P<Node>) -> Option<P<Symbol>> {
    let symbol = checker.get_symbol_at_location_exported(node)?;
    Some(checker.skip_alias(symbol))
}

/// The class or interface that the name at the position means.
fn target_at(
    checker: &mut Checker,
    file: P<SourceFile>,
    position: u32,
) -> Option<(P<Symbol>, P<Node>)> {
    let name = tsrs_astnav::get_touching_property_name(file, position);
    let symbol = match name.parent() {
        // `class` without a name, and the keyword of one with it.
        Some(parent) if is_type(parent) && parent.name() != Some(name) => {
            symbol_at(checker, parent.name()?)?
        }
        _ if name.kind() == Kind::Identifier => symbol_at(checker, name)?,
        _ => return None,
    };
    let declaration = symbol.declarations().iter().copied().find(|&node| is_type(node))?;
    Some((symbol, declaration))
}

fn item(ls: &LanguageService, declaration: P<Node>) -> Option<TypeHierarchyItem> {
    let file = ast::get_source_file_of_node(declaration)?;
    let name = declaration.name();
    let range_of = |node: P<Node>| {
        let start = get_token_pos_of_node(node, file, false);
        let range = TextRange::new(start, node.end().source_offset()?);
        Some(ls.converters().to_lsp_range(&file, range).0)
    };
    let mut item = TypeHierarchyItem::default();
    item.name =
        name.map_or_else(|| "(anonymous class)".to_string(), |name| name.text().to_string());
    item.kind = match declaration.kind() {
        Kind::InterfaceDeclaration | Kind::TypeAliasDeclaration => lsproto::SymbolKind::INTERFACE,
        _ => lsproto::SymbolKind::CLASS,
    };
    item.detail = file.original_file_name().rsplit('/').next().map(String::from);
    item.uri = file_name_to_document_uri(file.original_file_name());
    item.range = range_of(declaration)?;
    item.selection_range = name.map_or(Some(item.range), range_of)?;
    Some(item)
}

/// What the class or interface extends and implements.
fn heritage(declaration: P<Node>) -> impl Iterator<Item = P<Node>> {
    [Kind::ExtendsKeyword, Kind::ImplementsKeyword]
        .into_iter()
        .flat_map(move |kind| ast::get_heritage_elements(declaration, kind))
        .map(|&element| ast::get_heritage_clause_element_name(element))
}

fn found(
    ctx: &Context,
    ls: &LanguageService,
    uri: &lsproto::DocumentUri,
    position: lsproto::Position,
) -> Option<(P<Symbol>, P<Node>)> {
    let (program, file) = ls.get_program_and_file(uri);
    let range = lsproto::Range { start: position, end: position };
    let span = ls
        .converters()
        .from_lsp_range_for_source_file(file, range, Feature::Definition)
        .into_iter()
        .next()?;
    let mut checker = program.get_type_checker_for_file(ctx, span.script);
    target_at(&mut checker, span.script, span.span.pos().source_offset()?)
}

pub fn prepare(
    ctx: &Context,
    ls: &LanguageService,
    params: &lsproto::TypeHierarchyPrepareParams,
) -> Option<Vec<TypeHierarchyItem>> {
    let (_, declaration) = found(ctx, ls, &params.text_document.uri, params.position)?;
    Some(vec![item(ls, declaration)?])
}

pub fn supertypes(
    ctx: &Context,
    ls: &LanguageService,
    of: &TypeHierarchyItem,
) -> Option<Vec<TypeHierarchyItem>> {
    let (symbol, _) = found(ctx, ls, &of.uri, of.selection_range.start)?;
    let mut checker = ls.get_program().get_type_checker(ctx);
    let mut seen = FxHashSet::default();
    let mut items = Vec::new();
    // An interface can have several declarations.
    for name in
        symbol.declarations().iter().filter(|node| is_type(**node)).flat_map(|&d| heritage(d))
    {
        if let Some(symbol) = symbol_at(&mut checker, name)
            && seen.insert(symbol)
            && let Some(declaration) = symbol.declarations().iter().copied().find(|&n| is_type(n))
        {
            items.extend(item(ls, declaration));
        }
    }
    Some(items)
}

pub fn subtypes(
    ctx: &Context,
    ls: &LanguageService,
    of: &TypeHierarchyItem,
) -> Option<Vec<TypeHierarchyItem>> {
    let (target, _) = found(ctx, ls, &of.uri, of.selection_range.start)?;
    let program = ls.get_program();
    let mut checker = program.get_type_checker(ctx);
    let mut items = Vec::new();
    for &file in program.get_source_files() {
        // The name can be another one after an import, but the import has this one, or is of a default.
        let text = file.text();
        if ctx.err().is_some() {
            return None;
        }
        if !(text.contains("extends") || text.contains("implements"))
            || !(text.contains(target.name()) || text.contains("import"))
        {
            continue;
        }
        let mut declarations = Vec::new();
        collect(file.as_node(), &mut declarations);
        for declaration in declarations {
            let extends =
                heritage(declaration).any(|name| symbol_at(&mut checker, name) == Some(target));
            if extends {
                items.extend(item(ls, declaration));
            }
        }
    }
    Some(items)
}

fn collect(node: P<Node>, found: &mut Vec<P<Node>>) {
    if (ast::is_class_like(node) || node.kind() == Kind::InterfaceDeclaration)
        && heritage(node).next().is_some()
    {
        found.push(node);
    }
    node.for_each_child(&mut |child| {
        collect(child, found);
        false
    });
}
