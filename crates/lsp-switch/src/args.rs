//! The command-line arguments.

use std::path::PathBuf;

use clap::Args as ClapArgs;
use clap::Parser;
use clap::Subcommand;
use lsp_switch_config::Flag;

/// A switch between many clients and language servers.
#[derive(Parser)]
#[command(name = "lsp-switch", version)]
pub(crate) struct Args {
    #[command(flatten)]
    pub(crate) global: GlobalArgs,
    #[command(subcommand)]
    pub(crate) command: Command,
}

/// A drop-in replacement for a language server. The same as `lsp-switch tee`.
#[derive(Parser)]
#[command(name = "lsp-switch-tee", version)]
pub(crate) struct TeeBinaryArgs {
    #[command(flatten)]
    pub(crate) global: GlobalArgs,
    #[command(flatten)]
    _tee: TeeArgs,
}

#[derive(Subcommand)]
pub(crate) enum Command {
    /// Work with the configuration.
    #[command(subcommand)]
    Config(ConfigCommand),
    /// Run as a drop-in replacement for a language server, on stdio.
    Tee(TeeArgs),
}

#[derive(Subcommand)]
pub(crate) enum ConfigCommand {
    /// Print each effective value and its source.
    Show,
}

#[derive(ClapArgs)]
pub(crate) struct TeeArgs {
    /// Has no effect. Some editors pass this flag to each language server.
    #[arg(long, hide = true)]
    stdio: bool,
}

/// The flags of all commands.
#[derive(ClapArgs)]
pub(crate) struct GlobalArgs {
    /// The configuration file.
    #[arg(long, global = true)]
    pub(crate) config: Option<PathBuf>,
    /// The language to serve, such as `rust`. The default comes from the files of the project.
    #[arg(long, global = true)]
    language: Option<String>,
    /// The least important log level: `error`, `warn`, `info`, `debug` or `trace`.
    #[arg(long, global = true)]
    log_level: Option<String>,
    /// Write the log to this file, not to stderr.
    #[arg(long, global = true)]
    log_file: Option<String>,
    /// The socket path of the daemon.
    #[arg(long, global = true)]
    socket: Option<String>,
    /// Seconds without clients before the daemon stops.
    #[arg(long, global = true, value_parser = clap::value_parser!(i64).range(0..))]
    idle_timeout_secs: Option<i64>,
    /// Where the HTTP API listens: `unix`, or an address and port.
    #[arg(long, global = true)]
    openapi_listen: Option<String>,
}

impl GlobalArgs {
    /// The configuration values that the flags set.
    pub(crate) fn flags(&self) -> Vec<Flag> {
        let flag =
            |name, key, value: Option<toml::Value>| value.map(|value| Flag { name, key, value });
        let text = |value: &Option<String>| value.clone().map(Into::into);
        [
            flag("--language", &["language"], text(&self.language)),
            flag("--log-level", &["log", "level"], text(&self.log_level)),
            flag("--log-file", &["log", "file"], text(&self.log_file)),
            flag("--socket", &["daemon", "socket"], text(&self.socket)),
            flag(
                "--idle-timeout-secs",
                &["daemon", "idle_timeout_secs"],
                self.idle_timeout_secs.map(Into::into),
            ),
            flag(
                "--openapi-listen",
                &["openapi", "listen"],
                text(&self.openapi_listen),
            ),
        ]
        .into_iter()
        .flatten()
        .collect()
    }
}
