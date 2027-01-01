//! Configuration from defaults, `config.toml`, environment variables and flags.
//!
//! A later layer overrides an earlier one. An unknown key in a layer is an error.

mod language;
mod layers;
mod schema;

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io;
use std::path::PathBuf;

use toml::Table;
use toml::Value;

use crate::layers::Layers;
use crate::layers::nest;

pub use crate::language::select_language;
pub use crate::layers::Source;
pub use crate::schema::Backend;
pub use crate::schema::Config;
pub use crate::schema::Daemon;
pub use crate::schema::Language;
pub use crate::schema::Log;
pub use crate::schema::LogLevel;
pub use crate::schema::OpenApi;

const DEFAULTS: &str = include_str!("default.toml");
const ENV_PREFIX: &str = "LSP_SWITCH_";
const ENV_CONFIG: &str = "LSP_SWITCH_CONFIG";

/// A value from a command-line flag.
#[derive(Clone, Debug)]
pub struct Flag {
    /// The flag, for messages, such as `--socket`.
    pub name: &'static str,
    /// The key that it sets, such as `["daemon", "socket"]`.
    pub key: &'static [&'static str],
    /// The value.
    pub value: Value,
}

/// Why the configuration cannot be loaded.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    /// The configuration file cannot be read.
    #[error("cannot read {}: {error}", path.display())]
    Read {
        /// The file.
        path: PathBuf,
        /// The cause.
        error: io::Error,
    },
    /// One layer has an unknown key, a wrong type or bad syntax.
    #[error("invalid configuration in {source_of_error}: {message}")]
    Layer {
        /// The layer.
        source_of_error: Source,
        /// The cause.
        message: String,
    },
    /// The merged values do not agree with each other.
    #[error("invalid configuration: {0}")]
    Invalid(String),
}

/// A loaded configuration.
#[derive(Debug)]
pub struct Loaded {
    /// The effective values.
    pub config: Config,
    layers: Layers,
}

impl Loaded {
    /// One line of TOML for each effective value, with the layer that set it as a comment.
    pub fn describe(&self) -> String {
        self.layers.describe()
    }
}

/// Loads the configuration.
///
/// `env` is the environment of the process. `file` is the value of `--config`. Without it,
/// `LSP_SWITCH_CONFIG` selects the file, and then the default path. Only the default file can be
/// absent.
pub fn load(
    env: impl IntoIterator<Item = (OsString, OsString)>,
    file: Option<PathBuf>,
    flags: &[Flag],
) -> Result<Loaded, ConfigError> {
    // An empty variable is the same as a variable that is not set.
    let env: BTreeMap<OsString, OsString> = env
        .into_iter()
        .filter(|(_, value)| !value.is_empty())
        .collect();

    let mut layers = Layers::default();
    let defaults = parse_layer(DEFAULTS, &Source::Default)?;
    layers.add(defaults, &Source::Default);
    add_file(&mut layers, &env, file)?;
    add_env(&mut layers, &env)?;
    for flag in flags {
        let path: Vec<String> = flag.key.iter().map(ToString::to_string).collect();
        let source = Source::Flag(flag.name);
        check(&path, &flag.value, &source)?;
        layers.insert(path, flag.value.clone(), &source);
    }

    let config: Config = Value::Table(layers.to_table())
        .try_into()
        .map_err(|error: toml::de::Error| ConfigError::Invalid(error.to_string()))?;
    validate(&config)?;
    Ok(Loaded { config, layers })
}

/// Parses one TOML document and checks its keys and types. The error shows the line.
fn parse_layer(text: &str, source: &Source) -> Result<Table, ConfigError> {
    let error = |error: toml::de::Error| ConfigError::Layer {
        source_of_error: source.clone(),
        message: error.to_string(),
    };
    toml::from_str::<Config>(text).map_err(error)?;
    text.parse().map_err(error)
}

/// Checks the key and the type of one value.
fn check(path: &[String], value: &Value, source: &Source) -> Result<(), ConfigError> {
    let mut table = Table::new();
    nest(&mut table, path, value.clone());
    Value::Table(table)
        .try_into::<Config>()
        .map(drop)
        .map_err(|error| ConfigError::Layer {
            source_of_error: source.clone(),
            message: error.to_string(),
        })
}

fn add_file(
    layers: &mut Layers,
    env: &BTreeMap<OsString, OsString>,
    flag: Option<PathBuf>,
) -> Result<(), ConfigError> {
    let explicit = flag.or_else(|| {
        env.get(ENV_CONFIG.as_ref() as &std::ffi::OsStr)
            .map(PathBuf::from)
    });
    let is_explicit = explicit.is_some();
    let Some(path) = explicit.or_else(|| default_path(env)) else {
        return Ok(());
    };
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if !is_explicit && error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(ConfigError::Read { path, error }),
    };
    let source = Source::File(path);
    let table = parse_layer(&text, &source)?;
    layers.add(table, &source);
    Ok(())
}

/// `$XDG_CONFIG_HOME/lsp-switch/config.toml`, or below `~/.config`.
fn default_path(env: &BTreeMap<OsString, OsString>) -> Option<PathBuf> {
    let directory = |name: &str| {
        env.get(&OsString::from(name))
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    let config_home =
        directory("XDG_CONFIG_HOME").or_else(|| Some(directory("HOME")?.join(".config")))?;
    Some(config_home.join("lsp-switch").join("config.toml"))
}

/// Adds the `LSP_SWITCH_` variables. Two underscores separate the parts of a key.
fn add_env(layers: &mut Layers, env: &BTreeMap<OsString, OsString>) -> Result<(), ConfigError> {
    for (name, value) in env {
        let Some(name) = name.to_str() else { continue };
        let Some(key) = name.strip_prefix(ENV_PREFIX) else {
            continue;
        };
        if name == ENV_CONFIG {
            continue;
        }
        let source = Source::Env(name.to_string());
        let Some(text) = value.to_str() else {
            return Err(ConfigError::Layer {
                source_of_error: source,
                message: "the value is not valid UTF-8".to_string(),
            });
        };

        let mut path = Vec::new();
        for part in key.split("__") {
            let part = layers.resolve_key(&path, &part.to_ascii_lowercase());
            path.push(part);
        }

        // The value is a TOML value if that fits the key. Else, it is a string.
        let string = Value::String(text.to_string());
        let value = match text.parse::<Value>() {
            Ok(parsed) if check(&path, &parsed, &source).is_ok() => parsed,
            _ => {
                check(&path, &string, &source)?;
                string
            }
        };
        layers.insert(path, value, &source);
    }
    Ok(())
}

/// Checks the rules that involve more than one value.
fn validate(config: &Config) -> Result<(), ConfigError> {
    if let Some(name) = &config.language
        && !config.languages.contains_key(name)
    {
        return Err(ConfigError::Invalid(format!(
            "language `{name}` is not defined"
        )));
    }
    for (name, language) in &config.languages {
        if let Some(backend) = language
            .backends
            .iter()
            .find(|backend| !config.backends.contains_key(*backend))
        {
            return Err(ConfigError::Invalid(format!(
                "language `{name}` uses backend `{backend}`, which is not defined"
            )));
        }
    }
    if let Some((name, _)) = config
        .backends
        .iter()
        .find(|(_, backend)| backend.command.is_empty())
    {
        return Err(ConfigError::Invalid(format!(
            "backend `{name}` has no command"
        )));
    }
    Ok(())
}
