//! The `lsp-switch` binary.

use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use clap::Subcommand;
use lsp_switch_config::Flag;

/// A switch between many clients and language servers.
#[derive(Parser)]
#[command(version)]
struct Args {
    /// The configuration file.
    #[arg(long, global = true)]
    config: Option<PathBuf>,
    /// The socket path of the daemon.
    #[arg(long, global = true)]
    socket: Option<String>,
    /// Seconds without clients before the daemon stops.
    #[arg(long, global = true, value_parser = clap::value_parser!(i64).range(0..))]
    idle_timeout_secs: Option<i64>,
    /// Where the HTTP API listens: `unix`, or an address and port.
    #[arg(long, global = true)]
    openapi_listen: Option<String>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Work with the configuration.
    #[command(subcommand)]
    Config(ConfigCommand),
}

#[derive(Subcommand)]
enum ConfigCommand {
    /// Print each effective value and its source.
    Show,
}

impl Args {
    /// The configuration values that the flags set.
    fn flags(&self) -> Vec<Flag> {
        let flag =
            |name, key, value: Option<toml::Value>| value.map(|value| Flag { name, key, value });
        [
            flag(
                "--socket",
                &["daemon", "socket"],
                self.socket.clone().map(Into::into),
            ),
            flag(
                "--idle-timeout-secs",
                &["daemon", "idle_timeout_secs"],
                self.idle_timeout_secs.map(Into::into),
            ),
            flag(
                "--openapi-listen",
                &["openapi", "listen"],
                self.openapi_listen.clone().map(Into::into),
            ),
        ]
        .into_iter()
        .flatten()
        .collect()
    }
}

fn main() -> ExitCode {
    let args = Args::parse();
    let flags = args.flags();
    let loaded = match lsp_switch_config::load(std::env::vars_os(), args.config, &flags) {
        Ok(loaded) => loaded,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::FAILURE;
        }
    };
    match args.command {
        Command::Config(ConfigCommand::Show) => print!("{}", loaded.describe()),
    }
    ExitCode::SUCCESS
}
