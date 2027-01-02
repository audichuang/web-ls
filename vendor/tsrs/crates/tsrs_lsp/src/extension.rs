//! The seam other languages plug into (tsrs-only, no Go counterpart).
//!
//! An extension owns documents the TypeScript project system does not handle (`dispatch`), and can add to the answers
//! for the ones it does (`code_actions`, `definition`, `hover`, `completion`, `formatting`). Without one, the server only checks an
//! `Option` per message.

use std::sync::Arc;

use tsrs_core::context::Context;
use tsrs_ls::LanguageService;
use tsrs_lsproto::{self as lsproto, Error, RequestMessage, Value};
use tsrs_vfs::FS;

/// Work that answers a request on a worker thread.
pub type ExtensionWork = Box<dyn FnOnce() -> Result<Value, Error> + Send>;

/// Changes the result of a redirected request before the client gets it.
pub type Restore = Box<dyn FnOnce(Value) -> Value + Send>;

/// Makes one result of those of two requests, in their order.
pub type Join = Box<dyn FnOnce(Value, Value) -> Value + Send>;

/// What an extension did with a message.
pub enum Dispatch {
    /// The server handles the message as usual. The extension may still have looked at it.
    Pass,
    /// The server handles this notification, and then the original.
    Also(Box<RequestMessage>),
    /// The extension consumed the notification.
    Handled,
    /// The extension answers the request with the result of this work.
    Respond(ExtensionWork),
    /// What to do is found out on a worker thread. Only for requests: the ones after it do not wait.
    Later(Box<dyn FnOnce() -> Result<Dispatch, Error> + Send>),
    /// The server handles this message instead. The extension does not see it again.
    Redirect(Box<RequestMessage>, Option<Restore>),
    /// The server handles these two instead, both with the id of the request, one after the other, and the client gets one
    /// result, or the first error. Their handlers leave the answer to the work that they return.
    Both(Box<[RequestMessage; 2]>, Join),
    /// The request is a command that makes this edit, which the client applies.
    Edit(Box<lsproto::WorkspaceEdit>),
}

/// What to format.
#[derive(Clone, Copy)]
pub enum Formatting<'a> {
    Document,
    Range(lsproto::Range),
    /// After typing this at the position.
    Typed(lsproto::Position, &'a str),
}

pub trait Extension: Send + Sync {
    /// Adjusts the capabilities the server is about to announce.
    fn initialize(&self, capabilities: &mut lsproto::ServerCapabilities);

    /// Runs once the client is ready; must not block.
    fn initialized(&self, workspace_roots: &[String], fs: Arc<dyn FS>);

    /// Mappers for component files, which run inside the server.
    fn content_mappers(&self) -> Option<tsrs_project::BuiltinContentMappers>;

    /// Globs to watch besides the project system's own.
    fn watch_globs(&self) -> Vec<String>;

    fn watched_files_changed(&self, changes: &[lsproto::FileEvent]);

    /// Whether it has the text of this open document from the client. Otherwise it reads the file.
    fn has_text(&self, uri: &lsproto::DocumentUri) -> bool;

    /// Sees every message after initialization, in order, on the dispatch thread.
    fn dispatch(&self, ctx: &Context, req: &RequestMessage) -> Result<Dispatch, Error>;

    /// Whether the answer to a request needs more than the declarations of files that are not open
    /// (`BuiltinContentMappers::closed`).
    fn asks_for_closed_files(
        &self,
        req: &RequestMessage,
        is_open: &dyn Fn(&str) -> bool,
    ) -> bool;

    /// Appends actions to the ones the language service found.
    fn code_actions(
        &self,
        ctx: &Context,
        ls: &LanguageService,
        params: &lsproto::CodeActionParams,
        actions: &mut Vec<lsproto::CommandOrCodeAction>,
    ) -> Result<(), Error>;

    /// Adjusts the edits of a rename to the syntax of the files they are in, and adds what the language service does not
    /// know about. An error if the rename would leave something broken: it is not done then.
    fn renamed(
        &self,
        ctx: &Context,
        params: &lsproto::RenameParams,
        edit: &mut lsproto::WorkspaceEdit,
    ) -> Result<(), Error>;

    /// Appends diagnostics to the language service's.
    fn diagnostics(
        &self,
        ctx: &Context,
        ls: &LanguageService,
        uri: &lsproto::DocumentUri,
        diagnostics: &mut Vec<lsproto::Diagnostic>,
    ) -> Result<(), Error>;

    /// Answers instead of the language service when it returns `Some`.
    fn definition(
        &self,
        ctx: &Context,
        ls: &LanguageService,
        params: &lsproto::DefinitionParams,
    ) -> Result<Option<lsproto::DefinitionResponse>, Error>;

    /// Answers instead of the language service when it returns `Some`.
    fn hover(
        &self,
        ctx: &Context,
        ls: &LanguageService,
        params: &lsproto::HoverParams,
    ) -> Result<Option<lsproto::HoverResponse>, Error>;

    /// Answers instead of the language service when it returns `Some`.
    fn completion(
        &self,
        ctx: &Context,
        ls: &LanguageService,
        params: &lsproto::CompletionParams,
    ) -> Result<Option<lsproto::CompletionResponse>, Error>;

    /// Answers instead of the language service when it returns `Some`.
    fn formatting(
        &self,
        ctx: &Context,
        ls: &LanguageService,
        uri: &lsproto::DocumentUri,
        options: lsproto::FormattingOptions,
        what: Formatting,
    ) -> Option<Vec<lsproto::TextEdit>>;

    /// Adds edits to the ones that update imports for renamed files and directories: pairs of the old and new URI.
    fn files_renamed(
        &self,
        renames: &[(lsproto::DocumentUri, lsproto::DocumentUri)],
        changes: &mut Vec<lsproto::TextDocumentEditOrCreateFileOrRenameFileOrDeleteFile>,
    );

    /// Adds symbols to the language service's.
    fn workspace_symbols(&self, query: &str, symbols: &mut Vec<lsproto::SymbolInformation>);

    fn prepare_type_hierarchy(
        &self,
        ctx: &Context,
        ls: &LanguageService,
        params: &lsproto::TypeHierarchyPrepareParams,
    ) -> Result<lsproto::TypeHierarchyPrepareResponse, Error>;

    fn supertypes(
        &self,
        ctx: &Context,
        ls: &LanguageService,
        item: &lsproto::TypeHierarchyItem,
    ) -> Result<lsproto::TypeHierarchySupertypesResponse, Error>;

    fn subtypes(
        &self,
        ctx: &Context,
        ls: &LanguageService,
        item: &lsproto::TypeHierarchyItem,
    ) -> Result<lsproto::TypeHierarchySubtypesResponse, Error>;

    /// Adds folding ranges to the language service's.
    fn folding_ranges(&self, uri: &lsproto::DocumentUri, ranges: &mut Vec<lsproto::FoldingRange>);

    fn shutdown(&self);
}
