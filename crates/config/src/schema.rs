//! The types of the configuration file.
//!
//! Each field has a zero value, so that one layer alone can be checked for unknown keys and wrong
//! types. The real defaults are in `default.toml`.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::Deserialize;

/// The effective configuration.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// The language to serve. If it is not set, it comes from the root markers.
    pub language: Option<String>,
    /// Settings of the log.
    pub log: Log,
    /// Settings of the daemon.
    pub daemon: Daemon,
    /// Settings of the HTTP API.
    pub openapi: OpenApi,
    /// The languages, by name.
    pub languages: BTreeMap<String, Language>,
    /// The language servers, by name.
    pub backends: BTreeMap<String, Backend>,
}

/// `[log]`
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Log {
    /// The least important level that goes into the log.
    pub level: LogLevel,
    /// The log file. If it is not set, the log goes to stderr.
    pub file: Option<PathBuf>,
}

/// A log level.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    /// Failures.
    Error,
    /// Also possible problems.
    Warn,
    /// Also the output of the language server, and its start and stop.
    #[default]
    Info,
    /// Also details.
    Debug,
    /// Everything.
    Trace,
}

/// `[daemon]`
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Daemon {
    /// Seconds without clients before the daemon stops.
    pub idle_timeout_secs: u64,
    /// The socket path. If it is not set, it comes from the workspace.
    pub socket: Option<String>,
}

/// `[openapi]`
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct OpenApi {
    /// `unix`, or an address and port.
    pub listen: String,
}

/// `[languages.<name>]`
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Language {
    /// Names of entries in [`Config::backends`].
    pub backends: Vec<String>,
    /// File extensions, without the dot.
    pub file_extensions: Vec<String>,
    /// Files that mark the root of a project in this language.
    pub root_markers: Vec<String>,
    /// Separators in symbol names, such as `::`.
    pub symbol_separators: Vec<String>,
}

/// `[backends.<name>]`
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Backend {
    /// The program and its arguments.
    pub command: Vec<String>,
    /// Names of environment variables that the server does not get.
    pub env_remove: Vec<String>,
    /// `initializationOptions` for the server.
    pub initialization_options: toml::Table,
    /// Whether the server answers only for open documents.
    pub needs_open_documents: bool,
}
