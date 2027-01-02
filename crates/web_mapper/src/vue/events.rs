//! The names of the events that components declare, where a script writes them.

use std::ops::Range;

use tsrs_ast::{self as ast, Kind as SyntaxKind, Node as SyntaxNode, SourceFile};
use tsrs_core::{P, ScriptKind};
use tsrs_scanner::get_token_pos_of_node;

use super::template;
use crate::with_syntax_tree;

/// A type or value of another file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outside {
    /// The name that the other file has for it.
    pub name: String,
    pub specifier: String,
}

/// What a call of `defineEmits`, or a declaration that one can refer to, says about events.
#[derive(Debug)]
pub struct Events {
    /// The name of the declaration. None for the call.
    pub owner: Option<String>,
    /// Where the names of events are.
    pub names: Vec<Range<usize>>,
    /// Where the others come from.
    pub outside: Vec<Outside>,
}

/// The events in a script or, for a component, in all of its scripts.
pub fn events(text: &str, is_component: bool) -> Vec<Events> {
    // The scripts of a component see each other's declarations. All other text is left out, at the same offsets.
    let code = is_component.then(|| {
        let mut code = String::with_capacity(text.len());
        for block in template::parse(text).iter().filter(|own| own.tag.text(text) == "script") {
            code.extend(std::iter::repeat_n(' ', (block.content.start as usize) - code.len()));
            code.push_str(block.content.text(text));
        }
        code
    });
    with_syntax_tree("/events", code.as_deref().unwrap_or(text), ".ts", ScriptKind::TS, |file| {
        let mut reader = Reader { file, declared: Vec::new(), imported: Vec::new() };
        for &statement in file.statements().nodes() {
            reader.declare(statement);
        }
        let mut found = Vec::new();
        for &(owner, node) in &reader.declared {
            found.push(reader.read(Some(owner), &[node]));
        }
        reader.calls(file.as_node(), &mut found);
        found
    })
}

struct Reader {
    file: P<SourceFile>,
    declared: Vec<(&'static str, P<SyntaxNode>)>,
    imported: Vec<(&'static str, Outside)>,
}

impl Reader {
    fn declare(&mut self, statement: P<SyntaxNode>) {
        match statement.kind() {
            SyntaxKind::TypeAliasDeclaration | SyntaxKind::InterfaceDeclaration => {
                self.declared.extend(statement.name().map(|name| (name.text(), statement)));
            }
            SyntaxKind::VariableStatement => {
                let list = statement.as_variable_statement().declaration_list;
                for own in list.as_variable_declaration_list().declarations.nodes() {
                    if let (Some(name), Some(value)) = (own.name(), own.initializer())
                        && name.kind() == SyntaxKind::Identifier
                        && value.kind() != SyntaxKind::CallExpression
                    {
                        self.declared.push((name.text(), value));
                    }
                }
            }
            SyntaxKind::ImportDeclaration => {
                let import = statement.as_import_declaration();
                let specifier = import.module_specifier();
                // Unfinished code can have any expression there.
                if !ast::is_string_literal_like(specifier) {
                    return;
                }
                let names =
                    import.import_clause.and_then(|own| own.as_import_clause().named_bindings);
                let names = names.filter(|names| names.kind() == SyntaxKind::NamedImports);
                for own in names.into_iter().flat_map(|names| names.elements()) {
                    let Some(name) = own.name() else {
                        continue;
                    };
                    let original = own.property_name().unwrap_or(name);
                    let outside = Outside {
                        name: original.text().to_string(),
                        specifier: specifier.text().to_string(),
                    };
                    self.imported.push((name.text(), outside));
                }
            }
            _ => {}
        }
    }

    fn calls(&self, node: P<SyntaxNode>, found: &mut Vec<Events>) {
        if node.kind() == SyntaxKind::CallExpression
            && node.expression().is_some_and(|callee| {
                callee.kind() == SyntaxKind::Identifier && callee.text() == "defineEmits"
            })
        {
            let own: Vec<_> =
                node.type_arguments().iter().chain(node.arguments()).copied().collect();
            found.push(self.read(None, &own));
        }
        node.for_each_child(&mut |child| {
            self.calls(child, found);
            false
        });
    }

    fn read(&self, owner: Option<&str>, nodes: &[P<SyntaxNode>]) -> Events {
        let mut events =
            Events { owner: owner.map(str::to_string), names: Vec::new(), outside: Vec::new() };
        let mut seen = Vec::new();
        for &node in nodes {
            self.collect(node, &mut events, &mut seen);
        }
        events
    }

    fn range(&self, node: P<SyntaxNode>) -> Range<usize> {
        let end = node.end().source_offset().unwrap_or_default() as usize;
        get_token_pos_of_node(node, self.file, false) as usize..end
    }

    /// Adds the names of events, but not those in the types of what they pass.
    fn collect(&self, node: P<SyntaxNode>, events: &mut Events, seen: &mut Vec<&'static str>) {
        match node.kind() {
            SyntaxKind::TypeAliasDeclaration => {
                if let Some(own) = node.type_node() {
                    self.collect(own, events, seen);
                }
            }
            SyntaxKind::InterfaceDeclaration => {
                for &base in ast::get_heritage_elements(node, SyntaxKind::ExtendsKeyword) {
                    self.follow(ast::get_heritage_clause_element_name(base), events, seen);
                    self.arguments(base, events, seen);
                }
                self.members(node.members(), events, seen);
            }
            SyntaxKind::TypeLiteral => self.members(node.members(), events, seen),
            SyntaxKind::ObjectLiteralExpression => self.members(node.properties(), events, seen),
            // `(e: 'name', value: number) => void`
            SyntaxKind::FunctionType | SyntaxKind::CallSignature => {
                let first = node.parameters().first().and_then(|own| own.type_node());
                if let Some(own) = first {
                    self.collect(own, events, seen);
                }
            }
            SyntaxKind::TypeReference => {
                self.follow(node.as_type_reference_node().type_name(), events, seen);
                self.arguments(node, events, seen);
            }
            SyntaxKind::Identifier => self.follow(node, events, seen),
            // A form of its own, such as `{ [K in Names]: [] }`: all in it can be a name.
            _ => {
                events.names.push(self.range(node));
                node.for_each_child(&mut |child| {
                    self.collect(child, events, seen);
                    false
                });
            }
        }
    }

    fn members(
        &self,
        members: &[P<SyntaxNode>],
        events: &mut Events,
        seen: &mut Vec<&'static str>,
    ) {
        for &member in members {
            match member.name() {
                Some(name) => events.names.push(self.range(name)),
                None => self.collect(member, events, seen),
            }
        }
    }

    /// Those of `Omit<Events, 'name'>`. What a type of this file takes is for the values that the events pass.
    fn arguments(&self, node: P<SyntaxNode>, events: &mut Events, seen: &mut Vec<&'static str>) {
        let name = match node.kind() {
            SyntaxKind::TypeReference => node.as_type_reference_node().type_name(),
            _ => ast::get_heritage_clause_element_name(node),
        };
        let utilities = ["Omit", "Pick", "Partial", "Required", "Readonly", "Record"];
        if name.kind() == SyntaxKind::Identifier && utilities.contains(&name.text()) {
            // The values of `Record` are what the events pass.
            let count = if name.text() == "Record" { 1 } else { 2 };
            for &own in node.type_arguments().iter().take(count) {
                self.collect(own, events, seen);
            }
        }
    }

    fn follow(&self, name: P<SyntaxNode>, events: &mut Events, seen: &mut Vec<&'static str>) {
        if name.kind() != SyntaxKind::Identifier || seen.contains(&name.text()) {
            return;
        }
        seen.push(name.text());
        for (_, own) in self.declared.iter().filter(|(own, _)| *own == name.text()) {
            self.collect(*own, events, seen);
        }
        let imported = self.imported.iter().filter(|(own, _)| *own == name.text());
        events.outside.extend(imported.map(|(_, outside)| outside.clone()));
    }
}
