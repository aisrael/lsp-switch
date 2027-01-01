# ADR 002: One daemon serves one workspace

## Status

Proposed. It is accepted when the pull request that adds it merges.

## Context

`lspmux` runs one server for many workspaces. `racli` runs one server for each workspace.

## Decision

One `lsp-switch` daemon serves one workspace. The socket path comes from the workspace path and the language.

## Consequences

- The daemon is simple, and a failure affects one workspace only.
- Many workspaces use many processes.
- One daemon for many workspaces can come later.
