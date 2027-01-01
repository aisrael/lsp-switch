# ADR 001: The socket protocol is LSP

## Status

Proposed. It is accepted when the pull request that adds it merges.

## Context

Editors, `lspq` and other clients connect to a daemon on a Unix socket. `racli` uses gRPC on its socket. Its `tee` mode must then translate between LSP and gRPC.

## Decision

The socket carries LSP: JSON-RPC messages with `Content-Length` frames. Control operations are private methods with the prefix `$/lspSwitch/`.

## Consequences

- Editors and `lspq` need no second protocol.
- `lspq` can talk to `lsp-switch` and to a plain LSP server with the same code.
- We have no generated schema for the socket. The private methods need their own types and documents.
