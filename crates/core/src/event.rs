//! What goes into the core and what comes out of it.

use std::time::Duration;

use lsp_switch_lsp::Message;

use crate::id::BackendId;
use crate::id::ClientId;
use crate::id::DocumentUri;
use crate::id::TimerId;

/// Something that happened outside the core.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// A client connected.
    ClientConnected(ClientId),
    /// A client sent a message.
    FromClient(ClientId, Message),
    /// A client disconnected.
    ClientDisconnected(ClientId),
    /// A backend sent a message.
    FromBackend(BackendId, Message),
    /// A backend stopped.
    BackendExited(BackendId),
    /// Watched files changed.
    FilesChanged(BackendId, Vec<FileChange>),
    /// The answer to [`Action::ReadDocument`]. The error is a text for logs and error responses.
    DocumentRead(DocumentUri, Result<String, String>),
    /// A timer expired.
    TimerFired(TimerId),
}

/// Something that the core wants an outbound port to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// Send a message to a client.
    SendToClient(ClientId, Message),
    /// Close the connection of a client.
    Disconnect(ClientId),
    /// Send a message to a backend.
    SendToBackend(BackendId, Message),
    /// Kill a backend that does not stop. [`Event::BackendExited`] comes when it is gone.
    KillBackend(BackendId),
    /// Write a warning to the log.
    Warn(String),
    /// Stop the process. All backends are gone. The error says why this is a failure.
    Finish(Result<(), String>),
    /// Watch the files that match the glob patterns, for one backend.
    WatchFiles(BackendId, Vec<String>),
    /// Stop all file watching for one backend.
    UnwatchFiles(BackendId),
    /// Read a document from disk.
    ReadDocument(DocumentUri),
    /// Start a timer. A timer with the same ID is replaced.
    SetTimer(TimerId, Duration),
    /// Cancel a timer.
    CancelTimer(TimerId),
}

/// A change to one file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileChange {
    /// The file.
    pub uri: DocumentUri,
    /// What happened to it.
    pub kind: FileChangeKind,
}

/// The kinds of file change that LSP knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileChangeKind {
    /// The file is new.
    Created,
    /// The content changed.
    Changed,
    /// The file is gone.
    Deleted,
}
