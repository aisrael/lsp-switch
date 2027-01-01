//! The session: connects clients to the backends and keeps the state of each open request.
//!
//! Now it serves one client, the **primary client**. Its `initialize` starts the backends. When
//! it leaves, the session stops them: it sends `shutdown`, then `exit`, and kills a backend that
//! does not stop in time. Requests and notifications from a backend go to the primary client. The last action of a session is [`Action::Finish`].

use std::collections::BTreeMap;
use std::time::Duration;

use lsp_switch_lsp::Id;
use lsp_switch_lsp::Message;
use lsp_switch_lsp::ResponseError;
use lsp_switch_lsp::error_code;
use serde_json::Value;
use serde_json::json;

use crate::event::Action;
use crate::event::Event;
use crate::id::BackendId;
use crate::id::ClientId;
use crate::id::ClientRequest;
use crate::id::TimerId;
use crate::ports::SessionPort;
use crate::router::Route;
use crate::router::Router;

/// How long the backends have to stop. An editor does not wait long for its language server.
pub const STOP_LIMIT: Duration = Duration::from_millis(1500);

mod progress;
mod server_requests;

use progress::Tokens;
use progress::backend_token;
use progress::is_backend_token;
use progress::parse_backend_token;
use progress::replace_tokens;
use server_requests::answer_without_client;

const STOP_TIMER: TimerId = TimerId(0);

type Outcome = Result<Value, ResponseError>;

/// A backend that runs when the session starts.
#[derive(Clone, Debug)]
pub struct BackendConfig {
    /// Its ID and the files that it handles.
    pub route: Route,
    /// The `initializationOptions` to use if the client has none.
    pub initialization_options: Value,
}

/// How far a client is in the LSP lifecycle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Connected,
    Initializing,
    Ready,
    ShutDown,
}

#[derive(Debug)]
struct Backend {
    initialization_options: Value,
    initialized: bool,
}

/// A request that a backend has not answered.
#[derive(Debug)]
struct Pending {
    origin: Origin,
    /// The progress tokens of the client. They are valid until the answer.
    tokens: Tokens,
}

/// Where a request to a backend comes from.
#[derive(Debug)]
enum Origin {
    /// Forwarded from a client.
    Client(ClientRequest),
    /// The `initialize` of the primary client.
    Initialize,
    /// The `shutdown` from the session.
    Shutdown,
}

/// A request from a backend that a client has not answered.
#[derive(Debug)]
struct Asked {
    backend: BackendId,
    /// The ID that the backend chose.
    id: Id,
    /// The answer if the client leaves.
    fallback: Outcome,
}

/// The open `initialize` request and the answers until now.
#[derive(Debug)]
struct Initialize {
    request: ClientRequest,
    results: BTreeMap<BackendId, Value>,
}

/// The state machine behind [`SessionPort`].
#[derive(Debug)]
pub struct Session {
    router: Router,
    /// The backends that run.
    backends: BTreeMap<BackendId, Backend>,
    clients: BTreeMap<ClientId, Phase>,
    primary: Option<ClientId>,
    initialize: Option<Initialize>,
    /// Open requests by the ID that the backend knows.
    pending: BTreeMap<(BackendId, i64), Pending>,
    /// Open requests from backends by the ID that the client knows.
    asked: BTreeMap<(ClientId, i64), Asked>,
    last_id: i64,
    /// Set when the session stops. It is the value for [`Action::Finish`].
    stopping: Option<Result<(), String>>,
    actions: Vec<Action>,
}

impl SessionPort for Session {
    fn handle(&mut self, event: Event) -> Vec<Action> {
        match event {
            Event::ClientConnected(client) => {
                self.clients.insert(client, Phase::Connected);
            }
            Event::FromClient(client, message) => self.client_message(client, message),
            Event::ClientDisconnected(client) => self.remove_client(client),
            Event::FromBackend(backend, message) => self.backend_message(backend, message),
            Event::BackendExited(backend) => self.backend_exited(backend),
            Event::TimerFired(STOP_TIMER) => {
                for backend in self.backends.keys() {
                    self.actions.push(Action::KillBackend(*backend));
                }
            }
            Event::TimerFired(_) | Event::FilesChanged(..) | Event::DocumentRead(..) => {}
        }
        std::mem::take(&mut self.actions)
    }
}

impl Session {
    /// Makes a session. All `backends` run already.
    pub fn new(backends: Vec<BackendConfig>) -> Self {
        let routes = backends.iter().map(|backend| backend.route.clone());
        Self {
            router: Router::new(routes.collect()),
            backends: backends
                .into_iter()
                .map(|config| {
                    let backend = Backend {
                        initialization_options: config.initialization_options,
                        initialized: false,
                    };
                    (config.route.backend, backend)
                })
                .collect(),
            clients: BTreeMap::new(),
            primary: None,
            initialize: None,
            pending: BTreeMap::new(),
            asked: BTreeMap::new(),
            last_id: 0,
            stopping: None,
            actions: Vec::new(),
        }
    }

    fn client_message(&mut self, client: ClientId, message: Message) {
        // A message can arrive after the session closed the connection.
        let Some(phase) = self.clients.get(&client).copied() else {
            return;
        };
        match message {
            Message::Request { id, method, params } => {
                let request = ClientRequest { client, id };
                self.client_request(phase, request, method, params);
            }
            Message::Notification { method, .. } if method == "exit" => {
                self.actions.push(Action::Disconnect(client));
                self.remove_client(client);
            }
            Message::Notification { method, params } if method == "$/cancelRequest" => {
                self.cancel_from_client(client, params);
            }
            Message::Notification {
                method,
                params: Some(params),
            } if method == "window/workDoneProgress/cancel"
                && self.cancel_progress(client, &params) => {}
            Message::Notification { method, params } => {
                if phase == Phase::Ready {
                    for backend in self.router.route(&method, params.as_ref()) {
                        let (method, params) = (method.clone(), params.clone());
                        self.send_to_backend(backend, Message::Notification { method, params });
                    }
                }
            }
            Message::Response { id, outcome } => {
                let asked = match id {
                    Some(Id::Number(id)) => self.asked.remove(&(client, id)),
                    _ => None,
                };
                match asked {
                    Some(asked) => self.answer(asked.backend, asked.id, outcome),
                    None => self.warn("a client answered an unknown request"),
                }
            }
        }
    }

    fn client_request(
        &mut self,
        phase: Phase,
        request: ClientRequest,
        method: String,
        params: Option<Value>,
    ) {
        let refuse = |code, message: &str| Err(response_error(code, message));
        let outcome = match (phase, method.as_str()) {
            (Phase::Connected, "initialize") if self.primary.is_none() => {
                return self.start_initialize(request, params);
            }
            (Phase::Connected, "initialize") => refuse(
                error_code::REQUEST_FAILED,
                "more than one client is not supported yet",
            ),
            (_, "initialize") => refuse(
                error_code::INVALID_REQUEST,
                "`initialize` is allowed only one time",
            ),
            (Phase::Connected | Phase::Initializing, _) => {
                refuse(error_code::SERVER_NOT_INITIALIZED, "not initialized")
            }
            (Phase::ShutDown, _) => refuse(error_code::INVALID_REQUEST, "shut down"),
            // The client shuts down its connection, not the backend.
            (Phase::Ready, "shutdown") => {
                self.clients.insert(request.client, Phase::ShutDown);
                Ok(Value::Null)
            }
            (Phase::Ready, _) => {
                // Without a merge of results, only the first backend gets a request.
                let backends = self.router.route(&method, params.as_ref());
                match backends.first() {
                    Some(backend) => {
                        let origin = Origin::Client(request);
                        return self.request_backend(*backend, origin, &method, params);
                    }
                    None => refuse(
                        error_code::REQUEST_FAILED,
                        "no language server handles this document",
                    ),
                }
            }
        };
        self.respond(request, outcome);
    }

    fn start_initialize(&mut self, request: ClientRequest, params: Option<Value>) {
        self.primary = Some(request.client);
        self.clients.insert(request.client, Phase::Initializing);
        self.initialize = Some(Initialize {
            request,
            results: BTreeMap::new(),
        });
        let backends: Vec<_> = self
            .backends
            .iter()
            .map(|(id, backend)| (*id, backend.initialization_options.clone()))
            .collect();
        for (backend, options) in backends {
            let params = with_default_options(params.clone(), options);
            self.request_backend(backend, Origin::Initialize, "initialize", params);
        }
    }

    /// Takes the answer of one backend. The client gets its answer after the last backend.
    fn initialize_answered(&mut self, backend: BackendId, outcome: Outcome) {
        let Some(mut initialize) = self.initialize.take() else {
            return;
        };
        let outcome = match outcome {
            Ok(result) => {
                if let Some(backend) = self.backends.get_mut(&backend) {
                    backend.initialized = true;
                }
                initialize.results.insert(backend, result);
                if initialize.results.len() < self.backends.len() {
                    self.initialize = Some(initialize);
                    return;
                }
                Ok(merge_initialize_results(initialize.results))
            }
            Err(error) => Err(error),
        };
        let client = initialize.request.client;
        // After an error, the client can try again.
        let phase = if outcome.is_ok() {
            Phase::Ready
        } else {
            self.primary = None;
            Phase::Connected
        };
        if let Some(current) = self.clients.get_mut(&client) {
            *current = phase;
        }
        self.respond(initialize.request, outcome);
    }

    fn backend_message(&mut self, backend: BackendId, message: Message) {
        match message {
            Message::Response { id, outcome } => {
                let pending = match id {
                    Some(Id::Number(id)) => self.pending.remove(&(backend, id)),
                    _ => None,
                };
                match pending.map(|pending| pending.origin) {
                    Some(Origin::Client(request)) => self.respond(request, outcome),
                    Some(Origin::Initialize) => self.initialize_answered(backend, outcome),
                    Some(Origin::Shutdown) => self.send_exit(backend),
                    None => self.warn("a backend answered an unknown request"),
                }
            }
            Message::Request { id, method, params } => {
                let fallback = answer_without_client(&method, params.as_ref());
                let Some(client) = self.reachable_primary() else {
                    return self.answer(backend, id, fallback);
                };
                self.last_id += 1;
                let asked = Asked {
                    backend,
                    id,
                    fallback,
                };
                self.asked.insert((client, self.last_id), asked);
                let id = Id::Number(self.last_id);
                self.send_to_client(client, Message::Request { id, method, params });
            }
            Message::Notification { method, params } if method == "$/cancelRequest" => {
                self.cancel_from_backend(backend, params);
            }
            Message::Notification {
                method,
                params: Some(params),
            } if method == "$/progress" && params.get("token").is_some_and(is_backend_token) => {
                self.progress(backend, params);
            }
            Message::Notification { .. } => {
                if let Some(client) = self.reachable_primary() {
                    self.send_to_client(client, message);
                }
            }
        }
    }

    /// Cancels a request of a client. The answer can be on its way, so an unknown ID is normal.
    fn cancel_from_client(&mut self, client: ClientId, params: Option<Value>) {
        let Some(id) = params.and_then(cancelled_id) else {
            return;
        };
        let request = ClientRequest { client, id };
        let found = self.pending.iter().find(
            |(_, pending)| matches!(&pending.origin, Origin::Client(open) if *open == request),
        );
        if let Some(((backend, id), _)) = found {
            let (backend, id) = (*backend, *id);
            self.send_to_backend(backend, cancel(id));
        }
    }

    /// Cancels a request that a backend sent to a client.
    fn cancel_from_backend(&mut self, backend: BackendId, params: Option<Value>) {
        let Some(id) = params.and_then(cancelled_id) else {
            return;
        };
        let found = self
            .asked
            .iter()
            .find(|(_, asked)| asked.backend == backend && asked.id == id);
        if let Some(((client, id), _)) = found {
            let (client, id) = (*client, *id);
            self.send_to_client(client, cancel(id));
        }
    }

    /// Cancels the work for a token that the client chose. Returns false for another token: the
    /// backend made it, so it goes to the backend without a change.
    fn cancel_progress(&mut self, client: ClientId, params: &Value) -> bool {
        let token = params.get("token");
        let found = self.pending.iter().find_map(|((backend, id), pending)| {
            let index = pending
                .tokens
                .iter()
                .position(|open| open.is_some() && open.as_ref() == token)?;
            (self.owner(&pending.origin) == Some(client)).then_some((*backend, *id, index))
        });
        let Some((backend, id, index)) = found else {
            return false;
        };
        let message = Message::Notification {
            method: "window/workDoneProgress/cancel".to_string(),
            params: Some(json!({"token": backend_token(id, index)})),
        };
        self.send_to_backend(backend, message);
        true
    }

    /// Sends progress to the client that made the request, with the token of the client.
    fn progress(&mut self, backend: BackendId, mut params: Value) {
        let target = parse_backend_token(&params["token"]).and_then(|(id, index)| {
            let pending = self.pending.get(&(backend, id))?;
            let token = pending.tokens.get(index)?.clone()?;
            Some((self.owner(&pending.origin)?, token))
        });
        // A token is not valid after the answer to its request.
        if let Some((client, token)) = target {
            params["token"] = token;
            let message = Message::Notification {
                method: "$/progress".to_string(),
                params: Some(params),
            };
            self.send_to_client(client, message);
        }
    }

    /// The client that a request to a backend is for.
    fn owner(&self, origin: &Origin) -> Option<ClientId> {
        match origin {
            Origin::Client(request) => Some(request.client),
            Origin::Initialize => self.primary,
            Origin::Shutdown => None,
        }
    }

    /// The primary client, if it can take requests and notifications from a backend.
    ///
    /// A server can send some messages before it answers `initialize`.
    fn reachable_primary(&self) -> Option<ClientId> {
        let phase = self.clients.get(&self.primary?)?;
        matches!(phase, Phase::Initializing | Phase::Ready)
            .then_some(self.primary)
            .flatten()
    }

    fn backend_exited(&mut self, backend: BackendId) {
        if self.backends.remove(&backend).is_none() {
            return;
        }
        let (gone, open) = std::mem::take(&mut self.pending)
            .into_iter()
            .partition(|((owner, _), _)| *owner == backend);
        self.pending = open;
        self.asked.retain(|_, asked| asked.backend != backend);
        for pending in BTreeMap::into_values(gone) {
            let error = response_error(error_code::INTERNAL_ERROR, "the language server stopped");
            match pending.origin {
                Origin::Client(request) => self.respond(request, Err(error)),
                Origin::Initialize => self.initialize_answered(backend, Err(error)),
                Origin::Shutdown => {}
            }
        }
        if self.stopping.is_none() {
            // The editor sees that its server is gone, and it can start a new one.
            for client in std::mem::take(&mut self.clients).into_keys() {
                self.actions.push(Action::Disconnect(client));
            }
            self.stop(Err("a language server stopped unexpectedly".to_string()));
        } else {
            self.finish_if_stopped();
        }
    }

    fn remove_client(&mut self, client: ClientId) {
        let Some(phase) = self.clients.remove(&client) else {
            return;
        };
        // A backend that waits for an answer possibly cannot stop.
        let (left, open) = std::mem::take(&mut self.asked)
            .into_iter()
            .partition(|((owner, _), _)| *owner == client);
        self.asked = open;
        for asked in BTreeMap::into_values(left) {
            self.answer(asked.backend, asked.id, asked.fallback);
        }
        if self.clients.is_empty() {
            self.stop(if phase == Phase::ShutDown {
                Ok(())
            } else {
                Err("the client left without `shutdown`".to_string())
            });
        }
    }

    /// Starts to stop the backends.
    fn stop(&mut self, outcome: Result<(), String>) {
        if self.stopping.is_some() {
            return;
        }
        self.stopping = Some(outcome);
        self.actions.push(Action::SetTimer(STOP_TIMER, STOP_LIMIT));
        let backends: Vec<_> = self
            .backends
            .iter()
            .map(|(id, backend)| (*id, backend.initialized))
            .collect();
        for (backend, initialized) in backends {
            if initialized {
                self.request_backend(backend, Origin::Shutdown, "shutdown", None);
            } else {
                // `shutdown` is not allowed before `initialize`, but `exit` is.
                self.send_exit(backend);
            }
        }
        self.finish_if_stopped();
    }

    fn finish_if_stopped(&mut self) {
        if self.backends.is_empty()
            && let Some(outcome) = self.stopping.clone()
        {
            self.actions.push(Action::CancelTimer(STOP_TIMER));
            self.actions.push(Action::Finish(outcome));
        }
    }

    fn send_exit(&mut self, backend: BackendId) {
        let exit = Message::Notification {
            method: "exit".to_string(),
            params: None,
        };
        self.send_to_backend(backend, exit);
    }

    /// Sends a request with a new ID. IDs are unique over all backends.
    fn request_backend(
        &mut self,
        backend: BackendId,
        origin: Origin,
        method: &str,
        mut params: Option<Value>,
    ) {
        self.last_id += 1;
        let tokens = replace_tokens(params.as_mut(), self.last_id);
        self.pending
            .insert((backend, self.last_id), Pending { origin, tokens });
        let request = Message::Request {
            id: Id::Number(self.last_id),
            method: method.to_string(),
            params,
        };
        self.send_to_backend(backend, request);
    }

    fn respond(&mut self, request: ClientRequest, outcome: Outcome) {
        let response = Message::Response {
            id: Some(request.id),
            outcome,
        };
        self.send_to_client(request.client, response);
    }

    /// Answers a request from a backend.
    fn answer(&mut self, backend: BackendId, id: Id, outcome: Outcome) {
        let id = Some(id);
        self.send_to_backend(backend, Message::Response { id, outcome });
    }

    /// Sends a message to a client, if it is still connected.
    fn send_to_client(&mut self, client: ClientId, message: Message) {
        if self.clients.contains_key(&client) {
            self.actions.push(Action::SendToClient(client, message));
        }
    }

    fn send_to_backend(&mut self, backend: BackendId, message: Message) {
        self.actions.push(Action::SendToBackend(backend, message));
    }

    fn warn(&mut self, text: &str) {
        self.actions.push(Action::Warn(text.to_string()));
    }
}

fn response_error(code: i64, message: &str) -> ResponseError {
    ResponseError {
        code,
        message: message.to_string(),
        data: None,
    }
}

/// The ID in the parameters of `$/cancelRequest`.
fn cancelled_id(mut params: Value) -> Option<Id> {
    serde_json::from_value(params.get_mut("id")?.take()).ok()
}

fn cancel(id: i64) -> Message {
    Message::Notification {
        method: "$/cancelRequest".to_string(),
        params: Some(json!({"id": id})),
    }
}

/// Uses the configured `initializationOptions` if the client has none.
fn with_default_options(params: Option<Value>, options: Value) -> Option<Value> {
    let mut params = params?;
    if let Some(members) = params.as_object_mut()
        && members
            .get("initializationOptions")
            .is_none_or(Value::is_null)
        && options
            .as_object()
            .is_some_and(|options| !options.is_empty())
    {
        members.insert("initializationOptions".to_string(), options);
    }
    Some(params)
}

/// Makes one `InitializeResult`. With one backend, it is the input. A real merge of capabilities
/// comes with the support for many backends. Until then, the first backend wins.
fn merge_initialize_results(results: BTreeMap<BackendId, Value>) -> Value {
    results.into_values().next().unwrap_or_default()
}

#[cfg(test)]
mod tests;
