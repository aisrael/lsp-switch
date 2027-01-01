//! The log. It never goes to stdout, because stdout carries LSP.

use std::fs::OpenOptions;
use std::sync::Mutex;

use lsp_switch_config::Log;
use lsp_switch_config::LogLevel;
use tracing::Level;

/// Starts the log. Call this one time.
pub(crate) fn start(config: &Log) -> Result<(), String> {
    let level = match config.level {
        LogLevel::Error => Level::ERROR,
        LogLevel::Warn => Level::WARN,
        LogLevel::Info => Level::INFO,
        LogLevel::Debug => Level::DEBUG,
        LogLevel::Trace => Level::TRACE,
    };
    let log = tracing_subscriber::fmt()
        .with_max_level(level)
        .with_target(false)
        .with_ansi(false);
    match &config.file {
        None => log.with_writer(std::io::stderr).init(),
        Some(path) => {
            let file = OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                .map_err(|error| format!("cannot open the log file {}: {error}", path.display()))?;
            log.with_writer(Mutex::new(file)).init();
        }
    }
    Ok(())
}
