//! Merges layers of TOML tables and remembers which layer set each value.

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;

use toml::Table;
use toml::Value;

/// The layer that set a value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// A built-in default.
    Default,
    /// The configuration file.
    File(PathBuf),
    /// An environment variable.
    Env(String),
    /// A command-line flag.
    Flag(&'static str),
}

impl fmt::Display for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Default => f.write_str("default"),
            Self::File(path) => write!(f, "file {}", path.display()),
            Self::Env(name) => write!(f, "env {name}"),
            Self::Flag(name) => write!(f, "flag {name}"),
        }
    }
}

/// The merged values, one entry for each value that is not a non-empty table.
#[derive(Debug, Default)]
pub(crate) struct Layers {
    values: BTreeMap<Vec<String>, (Value, Source)>,
}

impl Layers {
    /// Adds a layer above the layers that are there. Tables merge; other values replace.
    pub(crate) fn add(&mut self, table: Table, source: &Source) {
        for (key, value) in table {
            self.insert(vec![key], value, source);
        }
    }

    /// Sets one value above the layers that are there.
    pub(crate) fn insert(&mut self, path: Vec<String>, value: Value, source: &Source) {
        match value {
            Value::Table(table) if !table.is_empty() => {
                for (key, value) in table {
                    let mut child = path.clone();
                    child.push(key);
                    self.insert(child, value, source);
                }
            }
            value => {
                // An empty table adds nothing to a table that has values.
                let is_empty_table = matches!(value, Value::Table(_));
                if is_empty_table && self.values.keys().any(|key| key.starts_with(&path)) {
                    return;
                }
                self.values
                    .retain(|key, _| !key.starts_with(&path) && !path.starts_with(key));
                self.values.insert(path, (value, source.clone()));
            }
        }
    }

    /// Returns the key at `parent` that `name` means. `-` and `_` are equal here, because a shell
    /// cannot set a variable with `-` in its name.
    pub(crate) fn resolve_key(&self, parent: &[String], name: &str) -> String {
        self.values
            .keys()
            .filter(|key| key.len() > parent.len() && key.starts_with(parent))
            .map(|key| &key[parent.len()])
            .find(|key| key.replace('-', "_") == name.replace('-', "_"))
            .map_or_else(|| name.to_string(), Clone::clone)
    }

    /// The merged table.
    pub(crate) fn to_table(&self) -> Table {
        let mut table = Table::new();
        for (path, (value, _)) in &self.values {
            nest(&mut table, path, value.clone());
        }
        table
    }

    /// One line of TOML for each value, with its source as a comment.
    pub(crate) fn describe(&self) -> String {
        self.values
            .iter()
            .map(|(path, (value, source))| {
                let key: Vec<String> = path.iter().map(|part| quote_key(part)).collect();
                format!("{} = {value} # {source}\n", key.join("."))
            })
            .collect()
    }
}

/// Puts `value` at `path` in `table`.
pub(crate) fn nest(table: &mut Table, path: &[String], value: Value) {
    match path {
        [] => {}
        [key] => {
            table.insert(key.clone(), value);
        }
        [key, rest @ ..] => {
            let child = table
                .entry(key.clone())
                .or_insert_with(|| Value::Table(Table::new()));
            if let Value::Table(child) = child {
                nest(child, rest, value);
            }
        }
    }
}

fn quote_key(key: &str) -> String {
    let bare = !key.is_empty()
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if bare {
        key.to_string()
    } else {
        Value::String(key.to_string()).to_string()
    }
}
