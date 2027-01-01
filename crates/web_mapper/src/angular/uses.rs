//! What the elements of a template have for components and directives, for features that follow a name to its class.

use tsrs_ast::{Kind as SyntaxKind, Node as SyntaxNode};
use tsrs_core::P;
use tsrs_scanner::get_token_pos_of_node;

use super::{
    Expression, is_text, is_word, local_name, microsyntax, pipes_of, selected, structural, tokens,
};
use crate::angular_html::{self, Element, Node, interpolations};
use crate::angular_types::{classes, name_text};
use crate::code::Span;

/// An element, or the template that `*name` makes of it.
pub struct TemplateHost {
    /// None for a template of `*name`.
    pub tag: Option<Span>,
    /// What selectors see of it.
    pub tokens: Vec<String>,
    pub names: Vec<TemplateName>,
}

/// A name that can be that of an input, an output or a directive.
pub struct TemplateName {
    /// Without brackets.
    pub span: Span,
    pub input: Option<String>,
    pub output: Option<String>,
}

impl TemplateName {
    /// `[name]`, `(name)`, `[(name)]` or `name`. None for what is never one of a directive.
    fn of(source: &str, attribute: Span) -> Option<TemplateName> {
        let text = attribute.text(source);
        let forms = [
            ("[(", ")]", true, true),
            ("bindon-", "", true, true),
            ("[", "]", true, false),
            ("bind-", "", true, false),
            ("(", ")", false, true),
            ("on-", "", false, true),
        ];
        let bound = forms.iter().find_map(|&(open, close, is_input, is_output)| {
            let name = text.strip_prefix(open)?.strip_suffix(close)?;
            Some((open.len(), name, is_input, is_output))
        });
        let (before, name, is_input, is_output) = match bound {
            Some(bound) => bound,
            None if is_text(text) => {
                let name = local_name(text);
                (text.len() - name.len(), name, true, false)
            }
            None => return None,
        };
        let start = attribute.start as usize + before;
        Some(TemplateName {
            span: Span::new(start, start + name.len()),
            input: is_input.then(|| name.to_string()),
            output: is_output
                .then(|| if is_input { format!("{name}Change") } else { name.to_string() }),
        })
    }
}

/// What the names in a template are.
#[derive(Default)]
pub struct UsedNames {
    pub hosts: Vec<TemplateHost>,
    pub pipes: Vec<Span>,
}

/// Reads the template from `start` to the end of `source`.
pub fn used_names(source: &str, start: usize) -> UsedNames {
    let template = angular_html::parse(source, start);
    let mut names = UsedNames::default();
    names.add(&template.text, &template.nodes);
    // An expression that is not what is written was read somewhere else.
    for name in names.hosts.iter_mut().flat_map(|host| &mut host.names) {
        name.span = template.to_source(name.span);
    }
    for pipe in &mut names.pipes {
        *pipe = template.to_source(*pipe);
    }
    names
}

impl UsedNames {
    fn add(&mut self, source: &str, nodes: &[Node]) {
        for node in nodes {
            match node {
                Node::Interpolation(expression) => self.add_pipes(source, *expression),
                Node::Text(_) => {}
                Node::Element(element) => {
                    self.hosts.extend(template_of(source, element));
                    let names = element.attributes.iter();
                    self.hosts.push(TemplateHost {
                        tag: Some(element.tag),
                        tokens: tokens(source, element, &selected(source, element)),
                        names: names.filter_map(|own| TemplateName::of(source, own.0)).collect(),
                    });
                    for &(name, value) in &element.attributes {
                        let Some(value) = value else {
                            continue;
                        };
                        let name = name.text(source);
                        if ["[", "*", "bind-", "bindon-"].iter().any(|own| name.starts_with(own)) {
                            self.add_pipes(source, value);
                        } else {
                            for expression in interpolations(source, value) {
                                self.add_pipes(source, expression);
                            }
                        }
                    }
                    self.add(source, element.bound_children());
                }
                Node::Block { parameters, children, .. } => {
                    if let Some(parameters) = parameters {
                        self.add_pipes(source, *parameters);
                    }
                    self.add(source, children);
                }
            }
        }
    }

    fn add_pipes(&mut self, source: &str, expression: Span) {
        self.add_pipes_of(source, &pipes_of(source, expression));
    }

    fn add_pipes_of(&mut self, source: &str, expression: &Expression) {
        for pipe in &expression.pipes {
            self.add_pipes_of(source, &pipe.value);
            // `name as other`
            let text = pipe.name.text(source);
            let length = text.find(|c| !is_word(c)).unwrap_or(text.len());
            if length > 0 {
                let start = pipe.name.start as usize;
                self.pipes.push(Span::new(start, start + length));
            }
            for argument in &pipe.arguments {
                self.add_pipes_of(source, argument);
            }
        }
    }
}

/// The template of `*name`, whose inputs are `name` and those that the keys in the value stand for.
fn template_of(source: &str, element: &Element) -> Option<TemplateHost> {
    let (name, tokens) = structural(source, element)?;
    let value = element.attributes.iter().find(|own| own.0.end == name.end)?.1;
    let directive = name.text(source);
    let keys = microsyntax(source, directive, value).keys.into_iter();
    let names = std::iter::once((name, directive.to_string())).chain(keys);
    let names = names.map(|(span, name)| TemplateName { span, input: Some(name), output: None });
    Some(TemplateHost { tag: None, tokens, names: names.collect() })
}

/// Where a class at the top of a file has its name, or declares a member: a getter and a setter are two.
pub fn places(file: P<tsrs_ast::SourceFile>, class: &str, member: Option<&str>) -> Vec<Span> {
    let is_named = |node: &P<SyntaxNode>| node.name().is_some_and(|name| name.text() == class);
    let classes = classes(file).filter(is_named);
    let names: Vec<P<SyntaxNode>> = match member {
        None => classes.filter_map(|class| class.name()).collect(),
        Some(member) => {
            // Inputs and outputs are of the instances.
            let is_static = |own: &P<SyntaxNode>| {
                own.modifier_nodes().iter().any(|m| m.kind() == SyntaxKind::StaticKeyword)
            };
            let members = classes.flat_map(|class| class.members());
            let names = members.filter(|own| !is_static(own)).filter_map(|own| own.name());
            names.filter(|&name| name_text(name) == Some(member)).collect()
        }
    };
    let span = |name: P<SyntaxNode>| {
        let end = name.end().source_offset().unwrap_or_default() as usize;
        Span::new(get_token_pos_of_node(name, file, false) as usize, end)
    };
    names.into_iter().map(span).collect()
}
