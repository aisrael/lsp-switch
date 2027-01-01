# ADR 006: Tokio tasks, not an actor library

## Status

Proposed. It is accepted when the pull request that adds it merges.

## Context

`racli` uses `ractor` actors to start and stop its parts and to put LSP traffic in order. ADR 004 keeps the core free of an async runtime, so the core cannot be an actor.

## Decision

Do not use `ractor`. The core is a synchronous state machine: it takes an event and returns actions. One Tokio task owns it. Each adapter runs in its own Tokio tasks. Bounded channels connect the tasks. One function starts the parts in order and stops them in reverse order.

## Consequences

- One owner of the state gives a clear message order without locks.
- Tests call the core directly, without a runtime.
- A slow client fills its channel, and the daemon can then disconnect it.
- We write the backend restart logic.
