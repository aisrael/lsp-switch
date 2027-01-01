# ADR 003: The core passes LSP payloads as JSON

## Status

Proposed. It is accepted when the pull request that adds it merges.

## Context

Language servers and editor extensions add private methods and fields. Fixed types can drop or reject them.

## Decision

The core passes LSP payloads as JSON values. It parses only the fields that it must read or change, for example IDs, tokens and document URIs.

## Consequences

- Server extensions pass through without code changes.
- The compiler does not check the shape of most payloads. Tests must check the fields that the core changes.
