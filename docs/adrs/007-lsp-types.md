# ADR 007: Use lsp-types in the query service only

## Status

Proposed. It is accepted when the pull request that adds it merges.

## Context

`racli` uses `lsp-types` 0.97.0. It is still the newest release of that crate. `gen-lsp-types` is a newer crate that is generated from the LSP metamodel, but we have no experience with it.

## Decision

- `lsp-switch-query` uses `lsp-types` 0.97.0. We can then port code from `racli` with few changes.
- `lsp-switch-core` and `lsp-switch-lsp` do not use it. They use JSON values and small types of their own (ADR 003).

## Consequences

- A change of LSP type crate affects the query service only.
- The query service cannot use protocol additions that `lsp-types` does not have, unless it defines them.
