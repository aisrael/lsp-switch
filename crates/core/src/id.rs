//! Identifiers of the things that the core keeps state for.

use lsp_switch_lsp::Id;

/// One connected client.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ClientId(pub u64);

/// One backend language server. The router returns these (ADR 005).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BackendId(pub u32);

/// A request as its client knows it. Two clients can use the same [`Id`].
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ClientRequest {
    /// The client that sent the request.
    pub client: ClientId,
    /// The ID that the client chose.
    pub id: Id,
}

/// A timer that the core set.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TimerId(pub u64);

/// The URI of a document, as the client or the backend wrote it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DocumentUri(pub String);
