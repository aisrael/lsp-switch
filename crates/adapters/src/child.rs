//! Language servers that run as child processes and talk on stdio.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::ffi::OsString;
use std::io;
use std::pin::pin;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use lsp_switch_core::Event;
use lsp_switch_core::id::BackendId;
use lsp_switch_core::ports::LanguageServer;
use lsp_switch_core::ports::SendError;
use lsp_switch_lsp::Message;
use tokio::io::AsyncBufReadExt;
use tokio::io::AsyncRead;
use tokio::io::AsyncReadExt;
use tokio::io::BufReader;
use tokio::process::Child;
use tokio::process::ChildStdin;
use tokio::process::ChildStdout;
use tokio::process::Command;
use tokio::sync::Notify;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time::timeout;
use tracing::error;
use tracing::info;
use tracing::warn;

use crate::transport::MessageReader;
use crate::transport::write_messages;

/// The number of messages that can wait for one server.
const QUEUE_LEN: usize = 1024;

/// The free space that [`ChildServers::wait_for_room`] waits for.
const ROOM: usize = QUEUE_LEN / 2;

/// How long a server can leave a message unread before it counts as hung.
const WRITE_LIMIT: Duration = Duration::from_secs(60);

/// How long to wait for the exit of a server that closed stdout, and for the last output of a
/// server that exited. A process that the server started can keep stdout open.
const EXIT_LIMIT: Duration = Duration::from_secs(2);

/// How long to wait for the last stderr lines of a server that exited.
const LOG_LIMIT: Duration = Duration::from_millis(200);

/// The longest part of a stderr line that goes into one log record.
const MAX_LOG_LINE: u64 = 16 * 1024;

/// Our own variables. They are not for the server.
const OWN_PREFIX: &str = "LSP_SWITCH_";

/// How to start a server.
#[derive(Clone, Debug)]
pub struct ServerCommand {
    /// The name for logs.
    pub name: String,
    /// The program.
    pub program: String,
    /// Its arguments.
    pub args: Vec<String>,
    /// Names of environment variables that the server does not get. It never gets the
    /// `LSP_SWITCH_` variables.
    pub env_remove: Vec<String>,
}

struct Server {
    queue: mpsc::Sender<Message>,
    kill: Arc<Notify>,
}

/// The child processes, by backend ID.
///
/// Each server sends [`Event::FromBackend`] for its messages and then one
/// [`Event::BackendExited`]. Dropping this closes the stdin of each server.
pub struct ChildServers {
    servers: HashMap<BackendId, Server>,
    events: mpsc::Sender<Event>,
}

impl ChildServers {
    /// Makes an empty set. The events of all servers go to `events`.
    pub fn new(events: mpsc::Sender<Event>) -> Self {
        Self {
            servers: HashMap::new(),
            events,
        }
    }

    /// Starts a server in the current directory. Call this in a Tokio runtime.
    pub fn start(&mut self, backend: BackendId, command: &ServerCommand) -> io::Result<()> {
        let mut process = Command::new(&command.program);
        process
            .args(&command.args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let names = std::env::vars_os().map(|(name, _)| name);
        for name in names.filter(|name| is_removed(name, &command.env_remove)) {
            process.env_remove(name);
        }
        let mut child = process.spawn()?;
        let missing = || io::Error::other("no pipe to the server");
        let stdin = child.stdin.take().ok_or_else(missing)?;
        let stdout = child.stdout.take().ok_or_else(missing)?;
        let stderr = child.stderr.take().ok_or_else(missing)?;
        info!(server = command.name, pid = child.id(), "server started");

        let (queue, messages) = mpsc::channel(QUEUE_LEN);
        let kill = Arc::new(Notify::new());
        let log = tokio::spawn(log_lines(command.name.clone(), stderr));
        let writer = tokio::spawn(write(
            command.name.clone(),
            stdin,
            messages,
            Arc::clone(&kill),
        ));
        let process = Process {
            backend,
            name: command.name.clone(),
            child,
            writer,
            log,
            kill: Arc::clone(&kill),
            events: self.events.clone(),
        };
        tokio::spawn(process.supervise(stdout));
        self.servers.insert(backend, Server { queue, kill });
        Ok(())
    }

    /// Waits until the queue of each server has room. A server that does not read for too long is
    /// killed, so this ends.
    pub async fn wait_for_room(&self) {
        for server in self.servers.values() {
            // An error means that the server is gone.
            let _ = server.queue.reserve_many(ROOM).await;
        }
    }

    /// Kills a server. [`Event::BackendExited`] comes when it is gone.
    pub fn kill(&mut self, backend: BackendId) {
        if let Some(server) = self.servers.remove(&backend) {
            server.kill.notify_one();
        }
    }
}

impl LanguageServer for ChildServers {
    fn send(&mut self, backend: BackendId, message: Message) -> Result<(), SendError> {
        let server = self.servers.get(&backend).ok_or(SendError::Closed)?;
        server.queue.try_send(message).map_err(|error| match error {
            mpsc::error::TrySendError::Full(_) => SendError::Full,
            mpsc::error::TrySendError::Closed(_) => SendError::Closed,
        })
    }
}

fn is_removed(name: &OsStr, env_remove: &[String]) -> bool {
    name.as_encoded_bytes().starts_with(OWN_PREFIX.as_bytes())
        || env_remove
            .iter()
            .any(|removed| *name == *OsString::from(removed))
}

/// Writes messages to the server. Kills a server that does not read.
async fn write(
    name: String,
    stdin: ChildStdin,
    messages: mpsc::Receiver<Message>,
    kill: Arc<Notify>,
) {
    match write_messages(stdin, messages, WRITE_LIMIT).await {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::TimedOut => {
            error!(server = name, "the server does not read its input");
            kill.notify_one();
        }
        // The server is gone or closed its stdin. `supervise` sees the exit.
        Err(error) => warn!(server = name, "cannot write to the server: {error}"),
    }
}

/// A running server and its tasks.
struct Process {
    backend: BackendId,
    name: String,
    child: Child,
    writer: JoinHandle<()>,
    log: JoinHandle<()>,
    kill: Arc<Notify>,
    events: mpsc::Sender<Event>,
}

impl Process {
    /// Reads messages until the server stops, then reports the exit.
    async fn supervise(mut self, stdout: ChildStdout) {
        let name = self.name.as_str();
        {
            let mut reading = pin!(read(self.backend, name, stdout, &self.events));
            tokio::select! {
                () = &mut reading => {
                    let _ = timeout(EXIT_LIMIT, self.child.wait()).await;
                }
                _ = self.child.wait() => {
                    let _ = timeout(EXIT_LIMIT, &mut reading).await;
                }
                () = self.kill.notified() => {}
            }
        }
        // This does nothing to a process that is gone.
        if let Err(error) = self.child.start_kill() {
            warn!(server = name, "cannot kill the server: {error}");
        }
        let status = self.child.wait().await;
        // The last lines often give the reason for a crash, so log them before the exit event.
        let _ = timeout(LOG_LIMIT, self.log).await;
        match status {
            Ok(status) => info!(server = name, "server stopped: {status}"),
            Err(error) => warn!(server = name, "cannot get the exit status: {error}"),
        }
        // After the exit event, `send` must fail. So the queue must be gone first.
        self.writer.abort();
        let _ = self.writer.await;
        let _ = self.events.send(Event::BackendExited(self.backend)).await;
    }
}

/// Sends each message as an event, until the output ends.
async fn read(backend: BackendId, name: &str, stdout: ChildStdout, events: &mpsc::Sender<Event>) {
    let mut reader = MessageReader::new(stdout);
    loop {
        match reader.next().await {
            Ok(Some(message)) => {
                if events
                    .send(Event::FromBackend(backend, message))
                    .await
                    .is_err()
                {
                    return;
                }
            }
            Ok(None) => return,
            Err(error) => {
                error!(server = name, "cannot read from the server: {error}");
                return;
            }
        }
    }
}

/// Logs each line that the server writes to stderr.
async fn log_lines(name: String, stderr: impl AsyncRead + Unpin) {
    let mut stderr = BufReader::new(stderr);
    let mut line = Vec::new();
    loop {
        line.clear();
        match (&mut stderr)
            .take(MAX_LOG_LINE)
            .read_until(b'\n', &mut line)
            .await
        {
            Ok(0) | Err(_) => return,
            Ok(_) => info!(
                server = name,
                "{}",
                String::from_utf8_lossy(&line).trim_end()
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use super::is_removed;

    #[test]
    fn removes_own_and_configured_variables() {
        let configured = ["TOKEN".to_string()];
        for (name, removed) in [
            ("LSP_SWITCH_DAEMON__SOCKET", true),
            ("TOKEN", true),
            ("TOKEN_2", false),
            ("PATH", false),
        ] {
            assert_eq!(is_removed(OsStr::new(name), &configured), removed, "{name}");
        }
    }
}
