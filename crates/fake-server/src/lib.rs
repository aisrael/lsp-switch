//! A fake language server that does what a script tells it.
//!
//! [`FakeServer`] works on messages in memory. [`serve`] runs it on a byte stream, so that a test
//! can start it as a child process.
//!
//! A script is JSON:
//!
//! ```json
//! {
//!   "rules": [
//!     {
//!       "method": "textDocument/hover",
//!       "send": [{ "method": "window/logMessage", "params": { "type": 3, "message": "hi" } }],
//!       "result": { "contents": "text" }
//!     }
//!   ]
//! }
//! ```
//!
//! When a message with the method of a rule arrives, the server sends the messages in `send`. An
//! entry with an `id` is a request to the client. Then, if the message was a request, the server
//! answers with `result` or `error`. Without a rule, `initialize` and `shutdown` get a minimal
//! answer, and each other request gets "method not found".
//!
//! A rule can also have `stderr`, a text to write to stderr, and `exit`, an exit code. With `exit`
//! the server stops after `send` and does not answer, as if it crashed. With
//! `hold`, a request gets no answer until the client cancels it.

use std::fs;
use std::io;
use std::io::Read;
use std::io::Write;
use std::process::ExitCode;

use lsp_switch_lsp::FrameDecoder;
use lsp_switch_lsp::Id;
use lsp_switch_lsp::Message;
use lsp_switch_lsp::ResponseError;
use lsp_switch_lsp::encode_frame;
use lsp_switch_lsp::error_code::METHOD_NOT_FOUND;
use lsp_switch_lsp::error_code::REQUEST_CANCELLED;
use serde::Deserialize;
use serde_json::Value;
use serde_json::json;

/// The argument that makes a test program the fake server. The script file comes after it.
pub const FAKE_SERVER: &str = "--fake-lsp-server";

/// What the server does for each method.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Script {
    /// The rules. The first rule that has the method applies.
    #[serde(default)]
    pub rules: Vec<Rule>,
}

/// What the server does when one method arrives.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    /// The method of the incoming message.
    pub method: String,
    /// Messages to send first.
    #[serde(default)]
    pub send: Vec<Outgoing>,
    /// The result of the response. The default is `null`.
    #[serde(default)]
    pub result: Value,
    /// If set, the response is this error.
    #[serde(default)]
    pub error: Option<ResponseError>,
    /// A line for stderr.
    #[serde(default)]
    pub stderr: Option<String>,
    /// Whether a request waits until the client cancels it.
    #[serde(default)]
    pub hold: bool,
    /// If set, the server stops with this exit code and does not answer.
    #[serde(default)]
    pub exit: Option<u8>,
}

/// A notification, or with an `id` a request, from the server.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Outgoing {
    /// The method.
    pub method: String,
    /// The ID of a request.
    #[serde(default)]
    pub id: Option<Id>,
    /// The parameters.
    #[serde(default)]
    pub params: Option<Value>,
}

/// The fake server.
#[derive(Debug, Default)]
pub struct FakeServer {
    script: Script,
    held: Vec<Id>,
    exit_code: Option<u8>,
}

impl FakeServer {
    /// Makes a server that follows `script`.
    pub fn new(script: Script) -> Self {
        Self {
            script,
            held: Vec::new(),
            exit_code: None,
        }
    }

    /// The exit code, after `exit` or after a rule that stops the server.
    pub fn exit_code(&self) -> Option<u8> {
        self.exit_code
    }

    /// Takes one message and returns the messages to send, in order.
    pub fn handle(&mut self, message: Message) -> Vec<Message> {
        let (id, method) = match message {
            Message::Request { id, method, .. } => (Some(id), method),
            Message::Notification { method, params } if method == "$/cancelRequest" => {
                return self.cancel(params.as_ref()).into_iter().collect();
            }
            Message::Notification { method, .. } => (None, method),
            // The answer of the client to a request of this server.
            Message::Response { .. } => return Vec::new(),
        };
        if id.is_none() && method == "exit" {
            self.exit_code = Some(0);
        }

        let rule = self.script.rules.iter().find(|rule| rule.method == method);
        let mut messages: Vec<Message> = rule
            .into_iter()
            .flat_map(|rule| &rule.send)
            .map(|outgoing| outgoing.to_message())
            .collect();
        if let Some(text) = rule.and_then(|rule| rule.stderr.as_ref()) {
            eprintln!("{text}");
        }
        if let Some(code) = rule.and_then(|rule| rule.exit) {
            self.exit_code = Some(code);
            return messages;
        }
        if let Some(id) = id {
            if rule.is_some_and(|rule| rule.hold) {
                self.held.push(id);
                return messages;
            }
            let outcome = match rule {
                Some(rule) => rule.error.clone().map_or(Ok(rule.result.clone()), Err),
                None => default_outcome(&method),
            };
            messages.push(Message::Response {
                id: Some(id),
                outcome,
            });
        }
        messages
    }

    /// Answers a request that waits.
    fn cancel(&mut self, params: Option<&Value>) -> Option<Message> {
        let id = Id::deserialize(params?.get("id")?).ok()?;
        let index = self.held.iter().position(|held| *held == id)?;
        Some(Message::Response {
            id: Some(self.held.remove(index)),
            outcome: Err(ResponseError {
                code: REQUEST_CANCELLED,
                message: "cancelled".to_string(),
                data: None,
            }),
        })
    }
}

impl Outgoing {
    fn to_message(&self) -> Message {
        let method = self.method.clone();
        let params = self.params.clone();
        match &self.id {
            Some(id) => Message::Request {
                id: id.clone(),
                method,
                params,
            },
            None => Message::Notification { method, params },
        }
    }
}

fn default_outcome(method: &str) -> Result<Value, ResponseError> {
    match method {
        "initialize" => Ok(json!({"capabilities": {}, "serverInfo": {"name": "fake"}})),
        "shutdown" => Ok(Value::Null),
        _ => Err(ResponseError {
            code: METHOD_NOT_FOUND,
            message: format!("method not found: {method}"),
            data: None,
        }),
    }
}

/// Serves `script` until the server stops or `input` ends. Returns the exit code.
///
/// Fails if the input is not valid LSP.
pub fn serve(script: Script, mut input: impl Read, mut output: impl Write) -> io::Result<u8> {
    let mut server = FakeServer::new(script);
    let mut decoder = FrameDecoder::new();
    let mut buffer = [0; 4096];
    let invalid = |error| io::Error::new(io::ErrorKind::InvalidData, error);

    loop {
        while let Some(body) = decoder
            .next_frame()
            .map_err(|error| invalid(Box::new(error) as Box<dyn std::error::Error + Send + Sync>))?
        {
            let message = Message::from_slice(&body).map_err(|error| invalid(Box::new(error)))?;
            for reply in server.handle(message) {
                output.write_all(&encode_frame(&reply.to_vec()))?;
            }
            output.flush()?;
            if let Some(code) = server.exit_code() {
                return Ok(code);
            }
        }
        match input.read(&mut buffer)? {
            0 if decoder.has_partial_frame() => return Err(io::ErrorKind::UnexpectedEof.into()),
            0 => return Ok(0),
            read => decoder.push(&buffer[..read]),
        }
    }
}

/// Serves a script on stdio if the arguments of this program are [`FAKE_SERVER`] and a file.
///
/// A test program calls this first, so that it can start itself as the fake server.
pub fn run_if_asked() -> Option<ExitCode> {
    let mut args = std::env::args_os().skip(1);
    if args.next()? != FAKE_SERVER {
        return None;
    }
    let result = args
        .next()
        .ok_or_else(|| io::Error::other("no script file"))
        .and_then(fs::read)
        .and_then(|script| Ok(serde_json::from_slice::<Script>(&script)?))
        .and_then(|script| serve(script, io::stdin().lock(), io::stdout().lock()));
    Some(match result {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            eprintln!("fake server: {error}");
            ExitCode::FAILURE
        }
    })
}

#[cfg(test)]
mod tests {
    use lsp_switch_lsp::Id;
    use lsp_switch_lsp::Message;
    use lsp_switch_lsp::encode_frame;
    use serde_json::json;

    use super::FakeServer;
    use super::Script;
    use super::serve;

    fn request(method: &str) -> Message {
        Message::Request {
            id: Id::Number(1),
            method: method.into(),
            params: None,
        }
    }

    #[test]
    fn answers_by_rule() {
        let script = json!({"rules": [{
            "method": "a",
            "send": [{"method": "ask", "id": "s1"}, {"method": "tell"}],
            "error": {"code": 5, "message": "no"},
        }]});
        let mut server = FakeServer::new(serde_json::from_value(script).unwrap());
        let replies = server.handle(request("a"));
        assert!(matches!(&replies[0], Message::Request { method, .. } if method == "ask"));
        assert!(matches!(&replies[1], Message::Notification { method, .. } if method == "tell"));
        assert!(matches!(&replies[2], Message::Response { outcome: Err(e), .. } if e.code == 5));
    }

    #[test]
    fn refuses_a_request_without_rule() {
        let replies = FakeServer::default().handle(request("b"));
        assert!(
            matches!(&replies[..], [Message::Response { outcome: Err(e), .. }] if e.code == super::METHOD_NOT_FOUND)
        );
    }

    #[test]
    fn stops_at_exit() {
        let exit = Message::Notification {
            method: "exit".into(),
            params: None,
        };
        let mut input = encode_frame(&exit.to_vec());
        input.extend_from_slice(b"not read");
        let mut output = Vec::new();
        let code = serve(Script::default(), input.as_slice(), &mut output).unwrap();
        assert_eq!(code, 0);
        assert!(output.is_empty());
    }

    #[test]
    fn stops_without_an_answer_when_a_rule_says_so() {
        let script = json!({"rules": [{"method": "crash", "exit": 3}]});
        let input = encode_frame(&request("crash").to_vec());
        let mut output = Vec::new();
        let script = serde_json::from_value(script).unwrap();
        assert_eq!(serve(script, input.as_slice(), &mut output).unwrap(), 3);
        assert!(output.is_empty());
    }

    #[test]
    fn fails_on_a_cut_off_stream() {
        let input = b"Content-Length: 10\r\n\r\n{";
        let error = serve(Script::default(), input.as_slice(), Vec::new()).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::UnexpectedEof);
    }
}
