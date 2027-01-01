//! The `lsp-switch-tee` binary, for editors that cannot pass arguments to a language server.

use std::process::ExitCode;

fn main() -> ExitCode {
    lsp_switch::run_tee()
}
