# ADR-0000 — License

- **Status:** Accepted (2026-11-22)
- **Date:** 2026-11-21

## Context

MENEL is open source and may later grow into a commercial product. Its main dependencies
(`alacritty_terminal`, `wgpu`, `winit`) are Apache-2.0 and/or MIT licensed.

## Decision

License MENEL under **Apache-2.0**. The full text is in `LICENSE`; every crate inherits
`license = "Apache-2.0"` from `[workspace.package]`.

## Consequences

- Explicit patent grant and patent-retaliation clause protect contributors and users.
- Compatible with every planned dependency and with a future commercial offering.
- Requires a `LICENSE` file, a `NOTICE` file if needed, and `license = "Apache-2.0"` in
  `[workspace.package]` once accepted.

## Alternatives considered

- **MIT OR Apache-2.0 (dual):** the Rust ecosystem default; maximises reuse of MENEL crates in
  GPLv2 projects. Reasonable if crates are meant to be published to crates.io.
- **MIT:** simplest, but no patent grant.
- **Copyleft (GPL/MPL):** discourages commercial reuse by others but complicates a future
  commercial edition.

## Revisit if

The commercial model is defined and needs a different licensing structure (for example,
open core).
