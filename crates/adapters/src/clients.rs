//! Clients that talk LSP on a byte stream.

use std::collections::HashMap;
use std::time::Duration;

use lsp_switch_core::Event;
use lsp_switch_core::id::ClientId;
use lsp_switch_core::ports::ClientConnections;
use lsp_switch_core::ports::SendError;
use lsp_switch_lsp::Message;
use tokio::io::AsyncRead;
use tokio::io::AsyncWrite;
use tokio::sync::mpsc;
use tokio::task::AbortHandle;
use tokio::task::JoinSet;
use tokio::time::timeout;
use tracing::warn;

use crate::transport::MessageReader;
use crate::transport::write_messages;

/// The number of messages that can wait for one client.
const QUEUE_LEN: usize = 1024;

/// The free space that [`ClientStreams::wait_for_room`] waits for.
const ROOM: usize = QUEUE_LEN / 2;

/// How long a client can leave a message unread before it is disconnected.
const WRITE_LIMIT: Duration = Duration::from_secs(60);

/// How long [`ClientStreams::close`] waits for the last messages to go out.
const CLOSE_LIMIT: Duration = Duration::from_secs(1);

struct Client {
    queue: mpsc::Sender<Message>,
    reader: AbortHandle,
}

/// The connected clients.
///
/// Each client sends [`Event::ClientConnected`], its messages, then
/// [`Event::ClientDisconnected`]. The last event can come two times.
pub struct ClientStreams {
    clients: HashMap<ClientId, Client>,
    writers: JoinSet<()>,
    events: mpsc::Sender<Event>,
}

impl ClientStreams {
    /// Makes an empty set. The events of all clients go to `events`.
    pub fn new(events: mpsc::Sender<Event>) -> Self {
        Self {
            clients: HashMap::new(),
            writers: JoinSet::new(),
            events,
        }
    }

    /// Adds a client. Call this in a Tokio runtime.
    pub fn connect(
        &mut self,
        client: ClientId,
        input: impl AsyncRead + Send + Unpin + 'static,
        output: impl AsyncWrite + Send + Unpin + 'static,
    ) {
        let (queue, messages) = mpsc::channel(QUEUE_LEN);
        let reader = tokio::spawn(read(client, input, self.events.clone())).abort_handle();
        let events = self.events.clone();
        self.writers.spawn(async move {
            if let Err(error) = write_messages(output, messages, WRITE_LIMIT).await {
                warn!(client = client.0, "cannot write to the client: {error}");
                let _ = events.send(Event::ClientDisconnected(client)).await;
            }
        });
        self.clients.insert(client, Client { queue, reader });
    }

    /// Waits until the queue of each client has room. A client that does not read for too long is
    /// disconnected, so this ends.
    pub async fn wait_for_room(&self) {
        for client in self.clients.values() {
            // An error means that the client is gone.
            let _ = client.queue.reserve_many(ROOM).await;
        }
    }

    /// Disconnects all clients. Waits a short time for the last messages to go out.
    pub async fn close(mut self) {
        for client in std::mem::take(&mut self.clients).into_values() {
            client.reader.abort();
        }
        let _ = timeout(CLOSE_LIMIT, async {
            while self.writers.join_next().await.is_some() {}
        })
        .await;
    }
}

impl ClientConnections for ClientStreams {
    fn send(&mut self, client: ClientId, message: Message) -> Result<(), SendError> {
        let client = self.clients.get(&client).ok_or(SendError::Closed)?;
        client.queue.try_send(message).map_err(|error| match error {
            mpsc::error::TrySendError::Full(_) => SendError::Full,
            mpsc::error::TrySendError::Closed(_) => SendError::Closed,
        })
    }

    /// The messages in the queue still go out.
    fn disconnect(&mut self, client: ClientId) {
        if let Some(client) = self.clients.remove(&client) {
            client.reader.abort();
        }
    }
}

/// Sends the events of one client.
async fn read(client: ClientId, input: impl AsyncRead + Unpin, events: mpsc::Sender<Event>) {
    let mut reader = MessageReader::new(input);
    let mut event = Event::ClientConnected(client);
    while events.send(event).await.is_ok() {
        event = match reader.next().await {
            Ok(Some(message)) => Event::FromClient(client, message),
            Ok(None) => break,
            Err(error) => {
                warn!(client = client.0, "cannot read from the client: {error}");
                break;
            }
        };
    }
    let _ = events.send(Event::ClientDisconnected(client)).await;
}
