//! What Angular checks in the templates of a project.

use rustc_hash::FxHashMap;
use tsrs_ast::{Kind as SyntaxKind, Node as SyntaxNode, is_string_literal_like};
use tsrs_contentmapper::ConfigFiles;
use tsrs_core::{P, ScriptKind, tspath};

use crate::with_syntax_tree;

/// The options of Angular that change what a template is translated to.
///
/// They are those of `TypeCheckingConfig` in Angular's compiler, as bits that the parse caches keep files under
/// (`SourceFileParseOptions::mapper_options`).
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Options(pub u32);

impl Options {
    /// Values have to fit the inputs, and `ngTemplateContextGuard` says which types variables have.
    pub const INPUTS: Options = Options(1);
    /// `null` and `undefined` have to fit, too.
    pub const NULLS: Options = Options(1 << 1);
    /// So do attributes without brackets.
    pub const ATTRIBUTES: Options = Options(1 << 2);
    /// `$event` of an output has a type.
    pub const OUTPUTS: Options = Options(1 << 3);
    /// `$event` of the DOM has a type.
    pub const EVENTS: Options = Options(1 << 4);
    /// `#name` of an element has a type.
    pub const ELEMENTS: Options = Options(1 << 5);
    /// `a?.b` has a type.
    pub const SAFE_NAVIGATION: Options = Options(1 << 6);
    /// The parameters of a generic component are not `any`.
    pub const GENERICS: Options = Options(1 << 7);
    /// Arrays and objects written in a template have a type.
    pub const LITERALS: Options = Options(1 << 8);
    /// An input that is `private`, `protected` or `readonly` cannot be set.
    pub const ACCESS: Options = Options(1 << 9);
    /// What has no option of its own: pipes have types, and what is in views such as `@if` is checked at all.
    pub const FULL: Options = Options(1 << 10);
    /// A template cannot use what is `private` in its component.
    pub const PRIVATE: Options = Options(1 << 11);
    /// `a?.b` is what it is in TypeScript: in a condition it says that there is an `a`.
    pub const CHAINS: Options = Options(1 << 12);
    /// So is `a?.b.c`, which does not look for `c` without an `a`.
    pub const WHOLE_CHAINS: Options = Options(1 << 13);
    /// Not an option of Angular: the code is for the cursor, which finds more with types than Angular checks.
    pub const EDITOR: Options = Options(1 << 14);

    /// The options for the code that the cursor is in, if Angular gives more the type `any` with these.
    pub fn for_editor(self) -> Option<Options> {
        let typed = Self::INPUTS.0
            | Self::OUTPUTS.0
            | Self::EVENTS.0
            | Self::ELEMENTS.0
            | Self::SAFE_NAVIGATION.0
            | Self::GENERICS.0
            | Self::LITERALS.0
            | Self::FULL.0;
        let whole = Self::CHAINS.0 | Self::WHOLE_CHAINS.0 | Self::EDITOR.0;
        (self.0 & typed != typed).then_some(Options(self.0 | typed | whole))
    }

    pub fn has(self, option: Options) -> bool {
        self.0 & option.0 != 0
    }

    /// The options in the configuration of a project, with the defaults of its version of Angular.
    pub fn of(files: &dyn ConfigFiles, config: &str) -> Options {
        let mut found = FxHashMap::default();
        add_options(files, config, 0, &mut found);
        let version = angular_version(files, config);
        let option = |name: &str| found.get(name).copied();
        let is_strict = option("strictTemplates")
            .unwrap_or_else(|| version.is_some_and(|version| version >= (22, 0, 0)));
        let is_full = is_strict
            || version.is_none_or(|version| version < (22, 0, 0))
                && option("fullTemplateTypeCheck") == Some(true);
        let or_strict = |name| option(name).unwrap_or(is_strict);
        let all = [
            (Self::INPUTS, or_strict("strictInputTypes")),
            (Self::NULLS, or_strict("strictNullInputTypes")),
            (Self::ATTRIBUTES, or_strict("strictAttributeTypes")),
            (Self::OUTPUTS, or_strict("strictOutputEventTypes")),
            (Self::EVENTS, or_strict("strictDomEventTypes")),
            (Self::ELEMENTS, is_full && or_strict("strictDomLocalRefTypes")),
            (Self::SAFE_NAVIGATION, or_strict("strictSafeNavigationTypes")),
            (Self::GENERICS, or_strict("strictContextGenerics")),
            (Self::LITERALS, option("strictLiteralTypes").unwrap_or(is_full)),
            (Self::ACCESS, option("strictInputAccessModifiers") == Some(true)),
            (Self::FULL, is_full),
            (Self::PRIVATE, version.is_none_or(|version| version < (22, 2, 0))),
            (Self::CHAINS, version.is_none_or(|version| version >= (22, 0, 0))),
            (Self::WHOLE_CHAINS, version.is_none_or(|version| version >= (22, 1, 2))),
        ];
        Options(all.iter().filter(|(_, is_on)| *is_on).fold(0, |bits, (option, _)| bits | option.0))
    }
}

/// Adds the `angularCompilerOptions` of a configuration file over those of the files it extends.
fn add_options(
    files: &dyn ConfigFiles,
    file: &str,
    depth: u32,
    result: &mut FxHashMap<String, bool>,
) {
    // One that extends itself is a mistake that the checker reports.
    let Some(text) = files.read(file).filter(|_| depth < 20) else {
        return;
    };
    let (bases, own) = with_syntax_tree(file, &text, ".json", ScriptKind::JSON, |file| {
        let root = file.statements().nodes().first().and_then(|statement| statement.expression());
        let bases = match property(root, "extends") {
            Some(list) if list.kind() == SyntaxKind::ArrayLiteralExpression => list.elements(),
            Some(name) => &[name],
            None => &[],
        };
        let bases = bases.iter().filter(|&&name| is_string_literal_like(name));
        let bases: Vec<String> = bases.map(|name| name.text().to_string()).collect();
        let options = property(root, "angularCompilerOptions");
        let own = properties(options).filter_map(|(name, value)| match value.kind() {
            SyntaxKind::TrueKeyword => Some((name.to_string(), true)),
            SyntaxKind::FalseKeyword => Some((name.to_string(), false)),
            _ => None,
        });
        (bases, own.collect::<Vec<_>>())
    });
    let directory = tspath::get_directory_path(file);
    for name in bases {
        let base = if name.starts_with(['.', '/']) || tspath::is_rooted_disk_path(&name) {
            let path = tspath::resolve_path(&directory, &[&name]);
            let is_whole = path.ends_with(tspath::EXTENSION_JSON) || files.read(&path).is_some();
            Some(if is_whole { path } else { path + ".json" })
        } else {
            files.resolve(&name, file)
        };
        if let Some(base) = base {
            add_options(files, &base, depth + 1, result);
        }
    }
    result.extend(own);
}

/// The names and values in an object. While one is written, there are properties of all kinds.
fn properties(
    object: Option<P<SyntaxNode>>,
) -> impl Iterator<Item = (&'static str, P<SyntaxNode>)> {
    let is_object = |node: &P<SyntaxNode>| node.kind() == SyntaxKind::ObjectLiteralExpression;
    let properties = object.filter(is_object).map_or(&[][..], |object| object.properties());
    let assignments =
        properties.iter().filter(|property| property.kind() == SyntaxKind::PropertyAssignment);
    assignments.filter_map(|property| {
        let name = property.name().filter(|&name| is_string_literal_like(name))?;
        Some((name.text(), property.initializer()?))
    })
}

fn property(object: Option<P<SyntaxNode>>, name: &str) -> Option<P<SyntaxNode>> {
    properties(object).find(|(key, _)| *key == name).map(|(_, value)| value)
}

/// The version of the Angular that the project of a configuration file uses.
fn angular_version(files: &dyn ConfigFiles, config: &str) -> Option<(u32, u32, u32)> {
    let mut directory = config;
    loop {
        directory = directory.rsplit_once('/')?.0;
        if let Some(text) =
            files.read(&format!("{directory}/node_modules/@angular/core/package.json"))
        {
            let version = text.split_once("\"version\"")?.1.split('"').nth(1)?;
            // Angular's own repository has `0.0.0-PLACEHOLDER`, which is the newest.
            if version.starts_with("0.0.0") {
                return Some((u32::MAX, 0, 0));
            }
            let mut parts = version.split(['.', '-']).map_while(|part| part.parse().ok());
            return Some((parts.next()?, parts.next()?, parts.next().unwrap_or(0)));
        }
    }
}
