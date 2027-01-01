//! Tests of the runtime with a client in memory and the fake server as a child process.
//!
//! This test program is also the fake server.

use std::future::Future;
use std::process::ExitCode;
use std::time::Duration;

use libtest_mimic::Arguments;
use libtest_mimic::Trial;
use lsp_switch_adapters::child::ChildServers;
use lsp_switch_adapters::child::ServerCommand;
use lsp_switch_adapters::clients::ClientStreams;
use lsp_switch_adapters::runtime;
use lsp_switch_core::Session;
use lsp_switch_core::id::BackendId;
use lsp_switch_core::id::ClientId;
use lsp_switch_core::router::Route;
use lsp_switch_core::session::BackendConfig;
use lsp_switch_fake_server::FAKE_SERVER;
use lsp_switch_lsp::FrameDecoder;
use lsp_switch_lsp::encode_frame;
use serde_json::Value;
use serde_json::json;
use tokio::io::AsyncReadExt;
use tokio::io::AsyncWriteExt;
use tokio::io::DuplexStream;
use tokio::io::ReadHalf;
use tokio::io::WriteHalf;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

const BACKEND: BackendId = BackendId(0);

/// More messages than all queues together hold.
const MANY: usize = 10_000;

/// The client side of a running session.
struct Editor {
    input: ReadHalf<DuplexStream>,
    decoder: FrameDecoder,
    output: WriteHalf<DuplexStream>,
    session: JoinHandle<Result<(), String>>,
    _script: tempfile::NamedTempFile,
}

impl Editor {
    /// Starts a session and initializes it.
    async fn start(script: &Value) -> Self {
        let file = tempfile::NamedTempFile::new().expect("a script file");
        std::fs::write(&file, script.to_string()).expect("write the script");
        let (server_sender, server_events) = mpsc::channel(runtime::EVENT_QUEUE_LEN);
        let mut servers = ChildServers::new(server_sender);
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

        let (editor, switch) = tokio::io::duplex(1024);
        let (client_sender, client_events) = mpsc::channel(runtime::EVENT_QUEUE_LEN);
        let mut clients = ClientStreams::new(client_sender);
        let (input, output) = tokio::io::split(switch);
        clients.connect(ClientId(0), input, output);

        let session = Session::new(vec![BackendConfig {
            route: Route {
                backend: BACKEND,
                file_extensions: Vec::new(),
            },
            initialization_options: Value::Null,
        }]);
        let session = tokio::spawn(runtime::run(
            session,
            clients,
            servers,
            client_events,
            server_events,
        ));
        let (input, output) = tokio::io::split(editor);
        let mut editor = Self {
            input,
            decoder: FrameDecoder::new(),
            output,
            session,
            _script: file,
        };
        editor.request(0, "initialize").await;
        assert_eq!(editor.receive().await.expect("an answer")["id"], 0);
        editor
    }

    async fn request(&mut self, id: usize, method: &str) {
        send(&mut self.output, json!({"id": id, "method": method})).await;
    }

    async fn receive(&mut self) -> Option<Value> {
        receive(&mut self.input, &mut self.decoder).await
    }
}

async fn send(output: &mut WriteHalf<DuplexStream>, mut message: Value) {
    message["jsonrpc"] = "2.0".into();
    let frame = encode_frame(message.to_string().as_bytes());
    output.write_all(&frame).await.expect("write");
}

async fn receive(input: &mut ReadHalf<DuplexStream>, decoder: &mut FrameDecoder) -> Option<Value> {
    loop {
        if let Some(body) = decoder.next_frame().expect("valid frames") {
            return Some(serde_json::from_slice(&body).expect("valid JSON"));
        }
        let mut buffer = [0; 1024];
        match input.read(&mut buffer).await.expect("read") {
            0 => return None,
            read => decoder.push(&buffer[..read]),
        }
    }
}

async fn a_slow_request_does_not_block_others() {
    let mut editor = Editor::start(&json!({"rules": [
        {"method": "slow", "hold": true},
        {"method": "fast", "result": "done"},
    ]}))
    .await;
    editor.request(1, "slow").await;
    editor.request(2, "fast").await;
    let fast = editor.receive().await.expect("an answer");
    assert_eq!((&fast["id"], &fast["result"]), (&json!(2), &json!("done")));

    let cancel = json!({"method": "$/cancelRequest", "params": {"id": 1}});
    send(&mut editor.output, cancel).await;
    let slow = editor.receive().await.expect("an answer");
    assert_eq!(
        (&slow["id"], &slow["error"]["code"]),
        (&json!(1), &json!(-32800))
    );
}

async fn shutdown_and_exit_end_the_session() {
    let mut editor = Editor::start(&json!({})).await;
    editor.request(1, "shutdown").await;
    send(&mut editor.output, json!({"method": "exit"})).await;
    assert_eq!(editor.receive().await.expect("an answer")["id"], 1);
    assert_eq!(editor.receive().await, None);
    assert_eq!(editor.session.await.expect("no panic"), Ok(()));
}

async fn a_crash_answers_open_requests_and_ends_the_session() {
    let mut editor = Editor::start(&json!({"rules": [
        {"method": "slow", "hold": true},
        {"method": "crash", "exit": 1},
    ]}))
    .await;
    editor.request(1, "slow").await;
    editor.request(2, "crash").await;
    for id in [1, 2] {
        let answer = editor.receive().await.expect("an answer");
        assert_eq!(answer["id"], id);
        assert_eq!(answer["error"]["code"], -32603);
    }
    assert_eq!(editor.receive().await, None);
    assert!(editor.session.await.expect("no panic").is_err());
}

async fn a_hung_server_is_killed_when_the_client_leaves() {
    let editor = Editor::start(&json!({"rules": [
        {"method": "shutdown", "hold": true},
    ]}))
    .await;
    drop((editor.input, editor.output));
    assert!(editor.session.await.expect("no panic").is_err());
}

async fn a_slow_client_gets_all_messages() {
    let burst: Vec<_> = (0..MANY)
        .map(|number| json!({"method": "tell", "params": [number]}))
        .collect();
    let mut editor = Editor::start(&json!({"rules": [{"method": "burst", "send": burst}]})).await;
    editor.request(1, "burst").await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    for number in 0..MANY {
        let message = editor.receive().await.expect("a message");
        assert_eq!(message["params"][0], number);
    }
    assert_eq!(editor.receive().await.expect("an answer")["id"], 1);
}

async fn many_open_requests_all_get_an_answer() {
    let mut editor = Editor::start(&json!({"rules": [{"method": "a"}]})).await;
    let mut output = editor.output;
    let sender = tokio::spawn(async move {
        for id in 1..=MANY {
            send(&mut output, json!({"id": id, "method": "a"})).await;
        }
        output
    });
    for id in 1..=MANY {
        let answer = receive(&mut editor.input, &mut editor.decoder).await;
        assert_eq!(answer.expect("an answer")["id"], id);
    }
    sender.await.expect("all requests sent");
}

fn trial<F: Future<Output = ()> + 'static>(name: &str, test: fn() -> F) -> Trial {
    Trial::test(name, move || {
        tokio::runtime::Runtime::new()?
            .block_on(async { tokio::time::timeout(Duration::from_secs(30), test()).await })?;
        Ok(())
    })
}

fn main() -> ExitCode {
    if let Some(code) = lsp_switch_fake_server::run_if_asked() {
        return code;
    }
    let trials = vec![
        trial(
            "a_slow_request_does_not_block_others",
            a_slow_request_does_not_block_others,
        ),
        trial(
            "shutdown_and_exit_end_the_session",
            shutdown_and_exit_end_the_session,
        ),
        trial(
            "a_crash_answers_open_requests_and_ends_the_session",
            a_crash_answers_open_requests_and_ends_the_session,
        ),
        trial(
            "a_hung_server_is_killed_when_the_client_leaves",
            a_hung_server_is_killed_when_the_client_leaves,
        ),
        trial(
            "a_slow_client_gets_all_messages",
            a_slow_client_gets_all_messages,
        ),
        trial(
            "many_open_requests_all_get_an_answer",
            many_open_requests_all_get_an_answer,
        ),
    ];
    libtest_mimic::run(&Arguments::from_args(), trials).exit_code()
}
