//! Tests of the child process adapter with the fake server.
//!
//! This test program is also the fake server.

use std::future::Future;
use std::process::ExitCode;
use std::time::Duration;

use libtest_mimic::Arguments;
use libtest_mimic::Trial;
use lsp_switch_adapters::child::ChildServers;
use lsp_switch_adapters::child::ServerCommand;
use lsp_switch_core::Event;
use lsp_switch_core::id::BackendId;
use lsp_switch_core::ports::LanguageServer;
use lsp_switch_core::ports::SendError;
use lsp_switch_fake_server::FAKE_SERVER;
use lsp_switch_lsp::Id;
use lsp_switch_lsp::Message;
use serde_json::Value;
use serde_json::json;
use tokio::sync::mpsc;
use tokio::time::timeout;

const BACKEND: BackendId = BackendId(0);

/// A running fake server and its events. The script file lives as long as this.
struct Fixture {
    servers: ChildServers,
    events: mpsc::Receiver<Event>,
    _script: tempfile::NamedTempFile,
}

impl Fixture {
    fn start(script: &Value) -> Self {
        let file = tempfile::NamedTempFile::new().expect("a script file");
        std::fs::write(&file, script.to_string()).expect("write the script");
        let (sender, events) = mpsc::channel(16);
        let mut servers = ChildServers::new(sender);
        let command = ServerCommand {
            name: "fake".into(),
            program: std::env::current_exe()
                .expect("this program")
                .display()
                .to_string(),
            args: vec![FAKE_SERVER.into(), file.path().display().to_string()],
            env_remove: Vec::new(),
        };
        servers.start(BACKEND, &command).expect("start");
        Self {
            servers,
            events,
            _script: file,
        }
    }

    async fn event(&mut self) -> Event {
        timeout(Duration::from_secs(10), self.events.recv())
            .await
            .expect("an event in time")
            .expect("an open channel")
    }
}

fn request(method: &str) -> Message {
    Message::Request {
        id: Id::Number(1),
        method: method.into(),
        params: None,
    }
}

fn notification(method: &str) -> Message {
    Message::Notification {
        method: method.into(),
        params: None,
    }
}

async fn starts_answers_and_stops() {
    let mut fixture = Fixture::start(&json!({}));
    fixture
        .servers
        .send(BACKEND, request("shutdown"))
        .expect("send");
    fixture
        .servers
        .send(BACKEND, notification("exit"))
        .expect("send");
    let response = Message::Response {
        id: Some(Id::Number(1)),
        outcome: Ok(Value::Null),
    };
    assert_eq!(fixture.event().await, Event::FromBackend(BACKEND, response));
    assert_eq!(fixture.event().await, Event::BackendExited(BACKEND));
}

async fn reports_a_crash_after_the_last_message() {
    let mut fixture = Fixture::start(&json!({"rules": [
        {"method": "crash", "send": [{"method": "last"}], "stderr": "panic", "exit": 101},
    ]}));
    fixture
        .servers
        .send(BACKEND, request("crash"))
        .expect("send");
    let last = Event::FromBackend(BACKEND, notification("last"));
    assert_eq!(fixture.event().await, last);
    assert_eq!(fixture.event().await, Event::BackendExited(BACKEND));
    assert_eq!(
        fixture.servers.send(BACKEND, request("a")),
        Err(SendError::Closed)
    );
}

async fn kills_a_server() {
    let mut fixture = Fixture::start(&json!({}));
    fixture.servers.kill(BACKEND);
    assert_eq!(fixture.event().await, Event::BackendExited(BACKEND));
}

async fn closes_stdin_on_drop() {
    let Fixture {
        servers,
        mut events,
        _script,
    } = Fixture::start(&json!({}));
    drop(servers);
    let event = timeout(Duration::from_secs(10), events.recv()).await;
    assert_eq!(event.expect("in time"), Some(Event::BackendExited(BACKEND)));
}

async fn reports_a_missing_program() {
    let (sender, _events) = mpsc::channel(1);
    let command = ServerCommand {
        name: "absent".into(),
        program: "/absent/server".into(),
        args: Vec::new(),
        env_remove: Vec::new(),
    };
    let error = ChildServers::new(sender).start(BACKEND, &command);
    assert_eq!(
        error.expect_err("no such program").kind(),
        std::io::ErrorKind::NotFound
    );
}

fn trial<F: Future<Output = ()> + 'static>(name: &str, test: fn() -> F) -> Trial {
    Trial::test(name, move || {
        tokio::runtime::Runtime::new()?.block_on(test());
        Ok(())
    })
}

fn main() -> ExitCode {
    if let Some(code) = lsp_switch_fake_server::run_if_asked() {
        return code;
    }
    let trials = vec![
        trial("starts_answers_and_stops", starts_answers_and_stops),
        trial(
            "reports_a_crash_after_the_last_message",
            reports_a_crash_after_the_last_message,
        ),
        trial("kills_a_server", kills_a_server),
        trial("closes_stdin_on_drop", closes_stdin_on_drop),
        trial("reports_a_missing_program", reports_a_missing_program),
    ];
    libtest_mimic::run(&Arguments::from_args(), trials).exit_code()
}
