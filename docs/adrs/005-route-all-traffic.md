# ADR 005: All traffic goes through a router

## Status

Proposed. It is accepted when the pull request that adds it merges.

## Context

Version 1 has one backend for each instance. A later version must send requests to more than one backend, for example a Rust server and a Python server.

## Decision

The session sends all traffic through a router, also with one backend. The router takes a method and its parameters, and returns backend IDs. Request state and document state hold a backend ID.

## Consequences

- Many backends will not need a new session design.
- Version 1 has a small amount of code that it does not fully use. A test with two fake backends keeps it correct.
