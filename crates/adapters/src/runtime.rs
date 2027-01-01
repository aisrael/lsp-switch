//! The loop that owns the session (ADR 006).
//!
//! Clients and servers have separate event channels. This gives back pressure without a loss of
//! messages: while a server queue is almost full, the loop takes no events from clients, and
//! while a client queue is almost full, it takes no events from servers. If both are full, the
//! write limits end the wait: the side that does not read is disconnected or killed.

use std::collections::VecDeque;

use lsp_switch_core::Action;
use lsp_switch_core::Event;
use lsp_switch_core::SessionPort;
use lsp_switch_core::ports::ClientConnections;
use lsp_switch_core::ports::Clock;
use lsp_switch_core::ports::LanguageServer;
use lsp_switch_core::ports::SendError;
use tokio::sync::mpsc;
use tracing::error;
use tracing::warn;

use crate::child::ChildServers;
use crate::clients::ClientStreams;
use crate::timers::Timers;

/// The number of events that can wait in each of the two channels.
pub const EVENT_QUEUE_LEN: usize = 256;

/// Runs a session until it finishes. Returns the value of [`Action::Finish`].
///
/// `client_events` and `server_events` are the receivers for `clients` and `servers`.
pub async fn run(
    mut session: impl SessionPort,
    mut clients: ClientStreams,
    mut servers: ChildServers,
    mut client_events: mpsc::Receiver<Event>,
    mut server_events: mpsc::Receiver<Event>,
) -> Result<(), String> {
    let mut timers = Timers::default();
    loop {
        let event = tokio::select! {
            Some(event) = async {
                servers.wait_for_room().await;
                client_events.recv().await
            } => event,
            Some(event) = async {
                clients.wait_for_room().await;
                server_events.recv().await
            } => event,
            timer = timers.next() => Event::TimerFired(timer),
        };

        let mut events = VecDeque::from([event]);
        while let Some(event) = events.pop_front() {
            for action in session.handle(event) {
                match action {
                    Action::SendToClient(client, message) => {
                        if clients.send(client, message) == Err(SendError::Full) {
                            error!(client = client.0, "the queue of the client is full");
                            clients.disconnect(client);
                            events.push_back(Event::ClientDisconnected(client));
                        }
                    }
                    Action::Disconnect(client) => clients.disconnect(client),
                    Action::SendToBackend(backend, message) => {
                        if servers.send(backend, message) == Err(SendError::Full) {
                            error!(server = backend.0, "the queue of the server is full");
                            servers.kill(backend);
                        }
                    }
                    Action::KillBackend(backend) => {
                        warn!(
                            server = backend.0,
                            "the server does not stop, so it is killed"
                        );
                        servers.kill(backend);
                    }
                    Action::SetTimer(timer, after) => timers.set_timer(timer, after),
                    Action::CancelTimer(timer) => timers.cancel_timer(timer),
                    Action::Warn(text) => warn!("{text}"),
                    Action::Finish(outcome) => {
                        clients.close().await;
                        return outcome;
                    }
                    Action::WatchFiles(..) | Action::UnwatchFiles(_) | Action::ReadDocument(_) => {
                        warn!("not supported yet: {action:?}");
                    }
                }
            }
        }
    }
}
