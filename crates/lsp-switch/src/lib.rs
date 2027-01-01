//! The command line of `lsp-switch` and `lsp-switch-tee`.

mod args;
mod log;
mod tee;

use std::process::ExitCode;

use clap::Parser;
use lsp_switch_config::Loaded;

use crate::args::Args;
use crate::args::Command;
use crate::args::ConfigCommand;
use crate::args::GlobalArgs;
use crate::args::TeeBinaryArgs;

/// Runs `lsp-switch`.
pub fn run() -> ExitCode {
    let args = Args::parse();
    exit_code(load(args.global).and_then(|loaded| match args.command {
        Command::Config(ConfigCommand::Show) => {
            print!("{}", loaded.describe());
            Ok(())
        }
        Command::Tee(_) => tee::run(&loaded.config),
    }))
}

/// Runs `lsp-switch-tee`. This is the same as `lsp-switch tee`.
pub fn run_tee() -> ExitCode {
    let args = TeeBinaryArgs::parse();
    exit_code(load(args.global).and_then(|loaded| tee::run(&loaded.config)))
}

fn load(args: GlobalArgs) -> Result<Loaded, String> {
    let flags = args.flags();
    lsp_switch_config::load(std::env::vars_os(), args.config, &flags)
        .map_err(|error| error.to_string())
}

fn exit_code(result: Result<(), String>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}
