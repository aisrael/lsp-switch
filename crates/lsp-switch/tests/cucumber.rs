//! Feature tests. Each scenario runs the real binary in an empty directory and environment.

use std::collections::BTreeMap;
use std::fs;
use std::process::Command;
use std::process::Output;

use cucumber::World;
use cucumber::gherkin::Step;
use cucumber::given;
use cucumber::then;
use cucumber::when;
use tempfile::TempDir;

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

#[tokio::main]
async fn main() {
    SwitchWorld::cucumber()
        .fail_on_skipped()
        .run_and_exit("features")
        .await;
}
