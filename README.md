# lsp-switch

`lsp-switch` is a switch between many clients and one or more language servers (LSP servers).

The project is at an early stage. `lsp-switch tee` connects one editor to one language server. Many clients for one server are the next stage.

## Use in an editor

`lsp-switch tee` replaces the language server in an editor. `lsp-switch-tee` does the same, for editors that cannot pass arguments. For example, in the VS Code settings for `rust-analyzer`:

```json
{ "rust-analyzer.server.path": "/path/to/lsp-switch-tee" }
```

The language comes from the root markers, such as `Cargo.toml`, in the current directory or its nearest parent directory. `--language rust` or `LSP_SWITCH_LANGUAGE=rust` selects it directly.

The log goes to stderr, or to the file in `--log-file`. It includes the stderr of the language server. `--log-level` selects the level.

If the language server stops unexpectedly, the command ends with an error, so that the editor can start it again.

## Configuration

Later layers override earlier layers:

1. Built-in defaults ([`default.toml`](crates/config/src/default.toml))
2. `config.toml`: `--config`, else `LSP_SWITCH_CONFIG`, else `$XDG_CONFIG_HOME/lsp-switch/config.toml` or `~/.config/lsp-switch/config.toml`
3. Environment variables with the prefix `LSP_SWITCH_`. Two underscores separate the parts of a key: `LSP_SWITCH_DAEMON__IDLE_TIMEOUT_SECS=60`. One underscore can stand for a hyphen in a name. An empty variable has no effect.
4. The flags `--language`, `--log-level`, `--log-file`, `--socket`, `--idle-timeout-secs` and `--openapi-listen`

An unknown key is an error. `lsp-switch config show` prints each effective value and its source.

`env_remove` in `[backends.<name>]` lists environment variables that the server does not get. A server never gets the `LSP_SWITCH_` variables.

Names in environment variables are read as lower case, so a variable cannot set a key that has capital letters.

## Crates

| Directory           | Content                                                    |
| ------------------- | ---------------------------------------------------------- |
| `crates/core`       | Domain, ports, session, router and document state. No I/O. |
| `crates/lsp`        | LSP framing and JSON-RPC messages.                         |
| `crates/query`      | Query operations and their output.                         |
| `crates/config`     | Configuration layers.                                      |
| `crates/adapters`   | Inbound and outbound adapters.                             |
| `crates/lsp-switch` | The `lsp-switch` and `lsp-switch-tee` binaries.            |
| `crates/lspq`       | The `lspq` binary.                                         |
| `crates/fake-server` | A fake language server for tests.                         |

Design decisions are in [`docs/adrs`](docs/adrs).

## Development

```sh
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```
