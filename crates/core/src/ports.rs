//! The ports of the core.
//!
//! [`SessionPort`] is the inbound port at message level. The other traits are outbound ports that
//! adapters implement. The operation and control ports come with their stages (S3 and S2).

use std::time::Duration;

use lsp_switch_lsp::Message;

use crate::event::Action;
use crate::event::Event;
use crate::id::BackendId;
use crate::id::ClientId;
use crate::id::DocumentUri;
use crate::id::TimerId;

/// The inbound port at message level: one event in, the actions to do out.
pub trait SessionPort {
    /// Handles one event. The caller does the actions in the order of the list.
    fn handle(&mut self, event: Event) -> Vec<Action>;
}

/// Why a port could not take a message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SendError {
    /// The queue is full: the receiver is too slow.
    Full,
    /// The receiver is gone.
    Closed,
}

/// The outbound port to the clients.
pub trait ClientConnections {
    /// Puts a message in the queue of a client.
    fn send(&mut self, client: ClientId, message: Message) -> Result<(), SendError>;

    /// Closes the connection of a client.
    fn disconnect(&mut self, client: ClientId);
}

/// The outbound port to the backends. Their messages come back as [`Event::FromBackend`].
pub trait LanguageServer {
    /// Puts a message in the queue of a backend.
    fn send(&mut self, backend: BackendId, message: Message) -> Result<(), SendError>;
}

/// Watches files. Changes come back as [`Event::FilesChanged`].
pub trait FileWatcher {
    /// Watches the files that match the glob patterns, for one backend.
    fn watch(&mut self, backend: BackendId, globs: Vec<String>);

    /// Stops all file watching for one backend.
    fn unwatch(&mut self, backend: BackendId);
}

/// Reads documents. The content comes back as [`Event::DocumentRead`].
pub trait FileSystem {
    /// Starts to read a document.
    fn read(&mut self, uri: DocumentUri);
}

/// Timers, so that tests can control time. An expiry comes back as [`Event::TimerFired`].
pub trait Clock {
    /// Starts a timer. A timer with the same ID is replaced.
    fn set_timer(&mut self, timer: TimerId, after: Duration);

    /// Cancels a timer.
    fn cancel_timer(&mut self, timer: TimerId);
}
