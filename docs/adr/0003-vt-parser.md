# ADR-0003 — VT parser: reuse `alacritty_terminal`

- **Status:** Accepted
- **Date:** 2026-11-21

## Context

A complete VT parser and screen model takes months of work and is not what makes MENEL
different. Its value is in session management, observability and continuity.

## Decision

Use `alacritty_terminal` (parser, grid and scrollback) wrapped behind MENEL's own
`TerminalEngine` interface in `menel-core`. No other crate depends on Alacritty directly. The
dependency is added in M3.

## Consequences

- The version is pinned in `Cargo.lock` and upgraded deliberately on its own branch.
- Apache-2.0 licensed, compatible with ADR-0000.
- The `TerminalEngine` boundary keeps the engine replaceable.

## Alternatives considered

- **`vte` + own screen state:** more control, much more work.
- **libghostty-vt through its C ABI:** strong parser, but adds a Zig build step and FFI.

## Revisit if

- M3 snapshot tests show compatibility gaps with the agents' TUIs (Claude Code, Codex, Qwen Code,
  OpenCode).
- Benchmarks identify the parser as the bottleneck.
- MENEL needs capabilities the engine does not offer.
