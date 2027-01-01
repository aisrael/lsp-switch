//! Feature tests. Each scenario runs the real binary in an empty directory and environment.
//!
//! This test program is also the fake language server: started with [`FAKE_SERVER`] and a script
//! file, it serves that script on stdio.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::Command;
use std::process::ExitCode;
use std::process::Output;
use std::process::Stdio;

use cucumber::World;
use cucumber::gherkin::Step;
use cucumber::given;
use cucumber::then;
use cucumber::when;
use lsp_switch_fake_server::Script;
use lsp_switch_lsp::FrameDecoder;
use lsp_switch_lsp::encode_frame;
use serde_json::Value;
use tempfile::TempDir;

/// The argument that makes this program the fake server.
const FAKE_SERVER: &str = "--fake-lsp-server";

/// The script file of the fake server, in the directory of the scenario.
const SCRIPT: &str = "fake-server.json";

#[derive(Debug, World)]
#[world(init = Self::new)]
struct SwitchWorld {
    directory: TempDir,
    env: BTreeMap<String, String>,
    output: Option<Output>,
}

impl SwitchWorld {
    fn new() -> std::io::Result<Self> {
        let directory = TempDir::new()?;
        let home = directory.path().display().to_string();
        Ok(Self {
            directory,
            env: BTreeMap::from([("HOME".to_string(), home)]),
            output: None,
        })
    }

    fn write(&self, path: &str, step: &Step) {
        let path = self.directory.path().join(path);
        let content = step.docstring.as_deref().expect("a docstring");
        fs::create_dir_all(path.parent().expect("a parent")).expect("create directory");
        fs::write(path, content).expect("write file");
    }

    fn output(&self) -> &Output {
        self.output.as_ref().expect("a command ran")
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
    let mut words = line.split_whitespace();
    assert_eq!(words.next(), Some("lsp-switch"));
    let output = Command::new(env!("CARGO_BIN_EXE_lsp-switch"))
        .args(words)
        .current_dir(world.directory.path())
        .env_clear()
        .envs(&world.env)
        .output()
        .expect("run lsp-switch");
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

/// Runs this program as the fake server.
fn serve_fake(script: &Path) -> std::io::Result<()> {
    let script: Script = serde_json::from_slice(&fs::read(script)?)?;
    lsp_switch_fake_server::serve(script, std::io::stdin().lock(), std::io::stdout().lock())
}

#[tokio::main]
async fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    if args.next().is_some_and(|arg| arg == FAKE_SERVER) {
        let script = args.next().expect("a script file");
        return match serve_fake(Path::new(&script)) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("fake server: {error}");
                ExitCode::FAILURE
            }
        };
    }
    SwitchWorld::cucumber()
        .fail_on_skipped()
        .run_and_exit("features")
        .await;
    ExitCode::SUCCESS
}
