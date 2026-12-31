//! Paths of files in stylesheets and markup.

use tsrs_core::tspath;
use tsrs_lsproto::{self as lsproto, CompletionItemKind, DocumentUri};
use web_syntax::Span;

use crate::Workspace;
use crate::document::Document;
use crate::items::Items;

/// What a path can lead to.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Use {
    Stylesheet,
    /// Written without the extension and the leading underscore.
    SassModule,
    Image,
    Script,
    Page,
    Media,
    Any,
}

impl Use {
    fn accepts(self, name: &str) -> bool {
        let extension = name.rsplit_once('.').map_or("", |(_, extension)| extension);
        let list = match self {
            Use::Stylesheet => "css scss less pcss",
            Use::SassModule => "scss sass css",
            Use::Image => "png jpg jpeg gif svg webp avif ico bmp",
            Use::Script => "js mjs cjs ts mts tsx jsx",
            Use::Page => "html htm",
            Use::Media => "mp4 webm ogg mp3 wav m4a vtt png jpg jpeg webp avif",
            Use::Any => return true,
        };
        list.split(' ').any(|accepted| extension.eq_ignore_ascii_case(accepted))
    }
}

/// The path of an attribute's value.
pub fn use_of_attribute(tag: &str, attribute: &str) -> Option<Use> {
    Some(match (tag, attribute) {
        ("script", "src") => Use::Script,
        ("img" | "image" | "input", "src") | (_, "poster") => Use::Image,
        ("source" | "video" | "audio" | "track", "src") => Use::Media,
        ("a" | "area", "href") | ("template", "src") => Use::Page,
        ("link", "href") | ("iframe" | "embed", "src") | ("object", "data") => Use::Any,
        // `<script src>`, `<template src>` and `<style src>` of a component.
        ("style", "src") => Use::Stylesheet,
        _ => return None,
    })
}

impl Workspace {
    /// The directories that a path can start in.
    fn bases(&self, document: &Document, path: &str) -> Vec<(String, usize)> {
        let directory = tspath::get_directory_path(&document.path);
        let project = || {
            let mut directory = directory.clone();
            loop {
                let entries = self.index.entries(&directory);
                if entries.files.iter().any(|name| name == "package.json") {
                    return directory;
                }
                let parent = tspath::get_directory_path(&directory);
                if parent == directory {
                    return tspath::get_directory_path(&document.path);
                }
                directory = parent;
            }
        };
        if path.starts_with("@/") || path.starts_with("~/") {
            let project = project();
            let source = tspath::combine_paths(&project, &["src"]);
            return vec![(source, 2), (project, 2)];
        }
        // The rest of `//example.com/a.png` is not on this computer.
        if path.starts_with("//") {
            return Vec::new();
        }
        if path.starts_with('/') {
            let project = project();
            return ["public", "static", ""]
                .iter()
                .map(|name| (tspath::combine_paths(&project, &[name]), 1))
                .collect();
        }
        vec![(directory, 0)]
    }

    /// Adds the files and directories that can follow `path`, up to its last slash.
    pub(crate) fn add_paths(&self, items: &mut Items, document: &Document, path: &str, kind: Use) {
        let written = &path[..path.rfind('/').map_or(0, |slash| slash + 1)];
        for (base, skipped) in self.bases(document, path) {
            let rest = written.get(skipped..).unwrap_or_default();
            let directory = tspath::resolve_path(&base, &[rest]);
            let entries = self.index.entries(&directory);
            for name in &entries.directories {
                if !name.starts_with('.') && name != "node_modules" {
                    items
                        .push(name.as_str(), format!("{name}/"), CompletionItemKind::FOLDER)
                        .rank(1);
                }
            }
            for name in &entries.files {
                let own = tspath::combine_paths(&directory, &[name]);
                if name.starts_with('.') || *own == *document.path || !kind.accepts(name) {
                    continue;
                }
                let text = if kind == Use::SassModule {
                    let stem = name.rsplit_once('.').map_or(name.as_str(), |(stem, _)| stem);
                    stem.strip_prefix('_').unwrap_or(stem)
                } else {
                    name
                };
                items.push(name.as_str(), text, CompletionItemKind::FILE).filter(text).rank(0);
            }
        }
    }

    /// Whether there is a file at the absolute path.
    pub(crate) fn has_file(&self, path: &str) -> bool {
        // Not what is before the last slash: that is nothing for a file in the root.
        let directory = tspath::get_directory_path(path);
        let name = tspath::get_base_file_name(path);
        self.index.entries(&directory).files.contains(&name)
    }

    /// The file a path leads to.
    pub(crate) fn file_at(&self, document: &Document, path: &str) -> Option<String> {
        let path = path.split(['?', '#']).next()?;
        if path.is_empty() || path.contains("://") {
            return None;
        }
        self.bases(document, path).into_iter().find_map(|(base, skipped)| {
            let file = tspath::resolve_path(&base, &[path.get(skipped..)?]);
            self.has_file(&file).then_some(file)
        })
    }
}

/// The path that `offset` is in: in a string of the statement or in `url(...)`.
pub fn style_path_at(source: &str, statement_start: usize, offset: usize) -> Option<Span> {
    let before = &source[statement_start..offset];
    let opening = before.rfind(['"', '\'', '('])?;
    let is_string = !before[opening..].starts_with('(');
    let start = statement_start + opening + 1;
    let is_path = if is_string {
        let quote = &before[opening..=opening];
        let head = before[..opening].trim_end();
        let is_open = before.matches(quote).count() % 2 == 1;
        let is_rule = ["@import", "@use", "@forward"].iter().any(|rule| head.starts_with(rule));
        is_open && (is_rule || head.ends_with("url("))
    } else {
        before[..opening].ends_with("url")
    };
    let end =
        source[offset..].find(['"', '\'', ')', '\n', ';']).map_or(source.len(), |n| offset + n);
    is_path.then(|| Span::new(start, end))
}

/// Where a path is after the renames; None if it stays.
fn moved(renames: &[(String, String)], path: &str) -> Option<String> {
    renames.iter().find_map(|(old, new)| {
        let rest = path.strip_prefix(old.as_str())?;
        (rest.is_empty() || rest.starts_with('/')).then(|| format!("{new}{rest}"))
    })
}

impl Workspace {
    /// Adds the edits that keep the paths in stylesheets and markup leading to the same files after the renames.
    pub(crate) fn update_paths(
        &self,
        renames: &[(DocumentUri, DocumentUri)],
        changes: &mut Vec<lsproto::TextDocumentEditOrCreateFileOrRenameFileOrDeleteFile>,
    ) {
        let renames: Vec<(String, String)> = renames
            .iter()
            .filter(|(old, new)| old.check().is_ok() && new.check().is_ok())
            .map(|(old, new)| (old.file_name(), new.file_name()))
            .collect();
        for path in self.index.documents() {
            let new_path = moved(&renames, &path);
            let Some(text) = self.index.text(&path) else {
                continue;
            };
            // The names a path to a renamed file has a part of.
            let mentions = renames.iter().any(|(old, _)| {
                let name = old.rsplit('/').next().unwrap_or_default();
                let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
                text.contains(stem.strip_prefix('_').unwrap_or(stem))
            });
            if new_path.is_none() && !mentions {
                continue;
            }
            let Some(document) = self.document_with_text(&path, text) else {
                continue;
            };
            let edits: Vec<_> = self
                .paths(&document)
                .into_iter()
                .filter_map(|(span, file)| {
                    let new_file = moved(&renames, &file);
                    if new_file.is_none() && new_path.is_none() {
                        return None;
                    }
                    let written = span.text(&document.text);
                    let new_file = new_file.as_deref().unwrap_or(&file);
                    let from = new_path.as_deref().unwrap_or(&path);
                    let new_text = self.rewritten(&document, written, &file, new_file, from)?;
                    (new_text != written).then(|| {
                        let edit = lsproto::TextEdit { range: document.range(span), new_text };
                        lsproto::TextEditOrAnnotatedTextEditOrSnippetTextEdit {
                            text_edit: Some(edit),
                            ..Default::default()
                        }
                    })
                })
                .collect();
            if edits.is_empty() {
                continue;
            }
            // The client can apply only one change of a document.
            let own = changes
                .iter_mut()
                .filter_map(|change| change.text_document_edit.as_mut())
                .find(|change| change.text_document.uri == document.uri());
            match own {
                Some(own) => own.edits.extend(edits),
                None => {
                    changes.push(lsproto::TextDocumentEditOrCreateFileOrRenameFileOrDeleteFile {
                        text_document_edit: Some(lsproto::TextDocumentEdit {
                            text_document: lsproto::OptionalVersionedTextDocumentIdentifier {
                                uri: document.uri(),
                                ..Default::default()
                            },
                            edits,
                        }),
                        ..Default::default()
                    });
                }
            }
        }
    }

    /// The path to `new_file` in the way the one to `file` is written.
    fn rewritten(
        &self,
        document: &Document,
        written: &str,
        file: &str,
        new_file: &str,
        from: &str,
    ) -> Option<String> {
        let suffix = written.find(['?', '#']).map_or("", |at| &written[at..]);
        let path = &written[..written.len() - suffix.len()];
        let is_rooted = path.starts_with(['/', '@', '~']);
        let mut result = if is_rooted {
            // The directory it starts in stays, unless the file has left it.
            let (base, skipped) = self.bases(document, path).into_iter().find(|(base, _)| {
                file.strip_prefix(base.as_str()).is_some_and(|rest| rest.starts_with('/'))
            })?;
            let rest = new_file.strip_prefix(base.as_str())?.strip_prefix('/')?;
            format!("{}{rest}", &path[..skipped])
        } else {
            let directory = tspath::get_directory_path(from);
            let relative = crate::imports::relative_path(&directory, new_file);
            match relative.strip_prefix("./") {
                Some(rest) if !path.starts_with('.') => rest.to_string(),
                _ => relative,
            }
        };
        // Sass lets out the extension, a leading underscore and `index`.
        let extension = file.rsplit_once('.').map_or("", |(_, extension)| extension);
        if !path.ends_with(&format!(".{extension}")) {
            let new_extension = new_file.rsplit_once('.')?.1;
            result.truncate(result.len() - new_extension.len() - 1);
            let is_index = |path: &str| {
                let name = path.rsplit('/').next().unwrap_or_default();
                matches!(name, "index" | "_index")
            };
            let stem = file.rsplit_once('.')?.0;
            if is_index(stem) && !is_index(path) && is_index(&result) {
                result.truncate(result.rfind('/')?);
            }
        }
        let name = result.rfind('/').map_or(0, |slash| slash + 1);
        let old_name = path.rsplit('/').next().unwrap_or_default();
        if file.rsplit('/').next()?.starts_with('_')
            && !old_name.starts_with('_')
            && result[name..].starts_with('_')
        {
            result.remove(name);
        }
        Some(result + suffix)
    }
}
