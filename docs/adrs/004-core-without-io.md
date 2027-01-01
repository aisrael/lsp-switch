# ADR 004: The core has no I/O

## Status

Proposed. It is accepted when the pull request that adds it merges.

## Context

The multiplexing rules are the most difficult part of `lsp-switch`. We must test them without processes, sockets or real time.

## Decision

The `lsp-switch-core` crate does no I/O. It reaches external things only through its ports. It does not depend on an async runtime or on a crate that does I/O. It can depend on `lsp-switch-lsp`, which then also does no I/O: its framing works on bytes in memory.

## Consequences

- Unit tests of the core are fast and give the same result each time.
- Adapters hold all I/O code.
- Cargo does not stop the use of `std::fs`, `std::net` or `std::process`. A CI check must enforce the rule.
