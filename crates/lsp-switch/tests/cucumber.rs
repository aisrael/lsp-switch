//! Feature tests. Each scenario runs the real binary in an empty directory and environment.
//!
//! This test program is also the fake language server: started with [`FAKE_SERVER`] and a script
//! file, it serves that script on stdio.

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::io::Write;
use std::path::PathBuf;
use std::process::Child;
use std::process::Command;
use std::process::ExitCode;
use std::process::Output;
use std::process::Stdio;
use std::sync::mpsc;
use std::sync::mpsc::Receiver;
use std::sync::mpsc::RecvTimeoutError;
use std::time::Duration;
use std::time::Instant;

use cucumber::World;
use cucumber::gherkin::Step;
use cucumber::given;
use cucumber::then;
use cucumber::when;
use lsp_switch_fake_server::FAKE_SERVER;
use lsp_switch_lsp::FrameDecoder;
use lsp_switch_lsp::encode_frame;
use serde_json::Value;
use serde_json::json;
use tempfile::TempDir;

/// How long to wait for a command.
const LIMIT: Duration = Duration::from_secs(10);

/// The script file of the fake server, in the directory of the scenario.
const SCRIPT: &str = "fake-server.json";

#[derive(Debug, World)]
#[world(init = Self::new)]
struct SwitchWorld {
    directory: TempDir,
    /// Where commands run, below `directory`.
    current: PathBuf,
    env: BTreeMap<String, String>,
    session: Option<Session>,
    output: Option<Output>,
}

/// A command that talks LSP with the scenario.
#[derive(Debug)]
struct Session {
    child: Child,
    /// The messages from the command. The channel closes at the end of its stdout.
    messages: Receiver<Value>,
}

impl Drop for Session {
    fn drop(&mut self) {
        // This does nothing to a command that is gone.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl SwitchWorld {
    fn new() -> std::io::Result<Self> {
        let directory = TempDir::new()?;
        let home = directory.path().display().to_string();
        Ok(Self {
            directory,
            current: PathBuf::new(),
            env: BTreeMap::from([("HOME".to_string(), home)]),
            session: None,
            output: None,
        })
    }

    fn write(&self, path: &str, step: &Step) {
        let path = self.directory.path().join(path);
        let content = step.docstring.as_deref().expect("a docstring");
        fs::create_dir_all(path.parent().expect("a parent")).expect("create directory");
        fs::write(path, content).expect("write file");
    }

    /// A command line of one of the binaries, in the environment of the scenario.
    fn command(&self, line: &str) -> Command {
        let mut words = line.split_whitespace();
        let mut command = Command::new(match words.next() {
            Some("lsp-switch") => env!("CARGO_BIN_EXE_lsp-switch"),
            Some("lsp-switch-tee") => env!("CARGO_BIN_EXE_lsp-switch-tee"),
            other => panic!("unknown command {other:?}"),
        });
        command
            .args(words)
            .current_dir(self.directory.path().join(&self.current))
            .env_clear()
            .envs(&self.env);
        command
    }

    /// The output of the last command. Waits for the end of a session.
    fn output(&mut self) -> &Output {
        if let Some(mut session) = self.session.take() {
            let start = Instant::now();
            let status = loop {
                if let Some(status) = session.child.try_wait().expect("a status") {
                    break status;
                }
                assert!(start.elapsed() < LIMIT, "the command does not stop");
                std::thread::sleep(Duration::from_millis(5));
            };
            let mut stderr = Vec::new();
            let mut pipe = session.child.stderr.take().expect("a pipe");
            pipe.read_to_end(&mut stderr).expect("read stderr");
            self.output = Some(Output {
                status,
                stdout: Vec::new(),
                stderr,
            });
        }
        self.output.as_ref().expect("a command ran")
    }

    fn session(&mut self) -> &mut Session {
        self.session.as_mut().expect("a session")
    }
}

#[given("the default config file:")]
fn default_file(world: &mut SwitchWorld, step: &Step) {
    world.write(".config/lsp-switch/config.toml", step);
}

#[given(expr = "the config file {string}:")]
fn config_file(world: &mut SwitchWorld, path: String, step: &Step) {
    world.write(&path, step);
}

#[given(expr = "the environment variable {string} is {string}")]
fn variable(world: &mut SwitchWorld, name: String, value: String) {
    world.env.insert(name, value);
}

#[when(expr = "I run {string}")]
fn run(world: &mut SwitchWorld, line: String) {
    let output = world.command(&line).output().expect("run the command");
    world.output = Some(output);
}

#[then("the command succeeds")]
fn succeeds(world: &mut SwitchWorld) {
    let output = world.output();
    assert!(output.status.success(), "{output:?}");
}

#[then("the command fails")]
fn fails(world: &mut SwitchWorld) {
    let output = world.output();
    assert!(!output.status.success(), "{output:?}");
}

#[then(expr = "stdout contains {string}")]
fn stdout_contains(world: &mut SwitchWorld, text: String) {
    let stdout = String::from_utf8_lossy(&world.output().stdout);
    assert!(stdout.contains(&text), "stdout: {stdout}");
}

#[then(expr = "stderr contains {string}")]
fn stderr_contains(world: &mut SwitchWorld, text: String) {
    let stderr = String::from_utf8_lossy(&world.output().stderr);
    assert!(stderr.contains(&text), "stderr: {stderr}");
}

#[then(expr = "stderr does not contain {string}")]
fn stderr_does_not_contain(world: &mut SwitchWorld, text: String) {
    let stderr = String::from_utf8_lossy(&world.output().stderr);
    assert!(!stderr.contains(&text), "stderr: {stderr}");
}

#[then(expr = "the file {string} contains {string}")]
fn file_contains(world: &mut SwitchWorld, path: String, text: String) {
    let content = fs::read_to_string(world.directory.path().join(path)).expect("read file");
    assert!(content.contains(&text), "content: {content}");
}

#[given(expr = "the empty file {string}")]
fn empty_file(world: &mut SwitchWorld, path: String) {
    let path = world.directory.path().join(path);
    fs::create_dir_all(path.parent().expect("a parent")).expect("create directory");
    fs::write(path, "").expect("write file");
}

#[given(expr = "the current directory is {string}")]
fn current_directory(world: &mut SwitchWorld, path: String) {
    world.current = path.into();
}

#[given("a project whose language server has the script:")]
fn project(world: &mut SwitchWorld, step: &Step) {
    world.write(SCRIPT, step);
    let directory = world.directory.path();
    let command = json!([
        std::env::current_exe().expect("this program"),
        FAKE_SERVER,
        directory.join(SCRIPT)
    ]);
    let config = format!(
        "[languages.fake]\nbackends = [\"fake\"]\nroot_markers = [\"{SCRIPT}\"]\n\
         [backends.fake]\ncommand = {command}\n"
    );
    let path = directory.join(".config/lsp-switch");
    fs::create_dir_all(&path).expect("create directory");
    fs::write(path.join("config.toml"), config).expect("write file");
}

#[when(expr = "I start {string}")]
fn start(world: &mut SwitchWorld, line: String) {
    let mut child = world
        .command(&line)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start the command");
    let mut stdout = child.stdout.take().expect("a pipe");
    let (sender, messages) = mpsc::channel();
    std::thread::spawn(move || {
        let mut decoder = FrameDecoder::new();
        let mut buffer = [0; 4096];
        while let Ok(read @ 1..) = stdout.read(&mut buffer) {
            decoder.push(&buffer[..read]);
            while let Some(body) = decoder.next_frame().expect("valid frames") {
                let message = serde_json::from_slice(&body).expect("valid JSON");
                if sender.send(message).is_err() {
                    return;
                }
            }
        }
    });
    world.session = Some(Session { child, messages });
}

#[when("I send:")]
fn send_to_session(world: &mut SwitchWorld, step: &Step) {
    let stdin = world.session().child.stdin.as_mut().expect("a pipe");
    for message in json_values(step) {
        let frame = encode_frame(message.to_string().as_bytes());
        stdin.write_all(&frame).expect("write to the command");
    }
}

#[then("I receive:")]
fn receive(world: &mut SwitchWorld, step: &Step) {
    for expected in json_values(step) {
        let message = world.session().messages.recv_timeout(LIMIT);
        assert_eq!(message.expect("a message"), expected);
    }
}

#[when("I initialize the session")]
fn initialize(world: &mut SwitchWorld) {
    let request = json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {}});
    let session = world.session();
    let stdin = session.child.stdin.as_mut().expect("a pipe");
    stdin
        .write_all(&encode_frame(request.to_string().as_bytes()))
        .expect("write to the command");
    let answer = session.messages.recv_timeout(LIMIT).expect("an answer");
    assert!(answer["result"].is_object(), "{answer}");
}

#[then("the connection closes")]
fn connection_closes(world: &mut SwitchWorld) {
    let message = world.session().messages.recv_timeout(LIMIT);
    assert_eq!(message, Err(RecvTimeoutError::Disconnected));
}

#[given("a fake server with the script:")]
fn fake_server(world: &mut SwitchWorld, step: &Step) {
    world.write(SCRIPT, step);
}

/// The JSON values in a docstring, one after the other.
fn json_values(step: &Step) -> Vec<Value> {
    let text = step.docstring.as_deref().expect("a docstring");
    serde_json::Deserializer::from_str(text)
        .into_iter()
        .map(|value| value.expect("valid JSON"))
        .collect()
}

#[when("I send these messages to the fake server:")]
fn send(world: &mut SwitchWorld, step: &Step) {
    let mut child = Command::new(std::env::current_exe().expect("this program"))
        .args([FAKE_SERVER, SCRIPT])
        .current_dir(world.directory.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start the fake server");
    let frames: Vec<u8> = json_values(step)
        .iter()
        .flat_map(|message| encode_frame(message.to_string().as_bytes()))
        .collect();
    // Stdin closes at the end of this statement, so the server cannot wait for more.
    child
        .stdin
        .take()
        .expect("a pipe")
        .write_all(&frames)
        .expect("write to the fake server");
    world.output = Some(child.wait_with_output().expect("the fake server stops"));
}

#[then("the fake server exits with success")]
fn fake_server_succeeds(world: &mut SwitchWorld) {
    succeeds(world);
}

#[then("the fake server sent, in order:")]
fn sent(world: &mut SwitchWorld, step: &Step) {
    let mut decoder = FrameDecoder::new();
    decoder.push(&world.output().stdout);
    let mut sent = Vec::new();
    while let Some(body) = decoder.next_frame().expect("valid frames") {
        sent.push(serde_json::from_slice::<Value>(&body).expect("valid JSON"));
    }
    assert_eq!(sent, json_values(step));
}

#[tokio::main]
async fn main() -> ExitCode {
    if let Some(code) = lsp_switch_fake_server::run_if_asked() {
        return code;
    }
    SwitchWorld::cucumber()
        .fail_on_skipped()
        .run_and_exit("features")
        .await;
    ExitCode::SUCCESS
}
