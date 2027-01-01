# lsp-switch

`lsp-switch` is a switch between many clients and one or more language servers (LSP servers).

The project is at an early stage. The binaries do not do anything yet.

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

Design decisions are in [`docs/adrs`](docs/adrs).

## Development

```sh
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```
