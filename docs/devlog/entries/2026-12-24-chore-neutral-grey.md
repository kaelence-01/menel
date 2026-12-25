---
date: 2026-12-24
branch: feature/neutral-grey
type: feat
author: Marcos Ramos
agents: claude:orchestrator
pr: pending
version: v0.5.2
---

# Lighter, neutral grey palette

## What changes

- The window and the terminal are neutral grey and clearly lighter: the terminal goes from
  `#17191C` to `#303030`, the window from `#101113` to `#292929`. The blue tint is gone.
- The accent is a muted cyan (`#8FBBC0`). Waiting, done and failed are softer, and so are the 16
  terminal colours, links and search matches. Working keeps its colour.
- The project colours are a little lighter. Lime is slightly yellower, so it does not look like
  the new green of *Done*.
- The app icon does not change.

## Why

Users found MENEL too dark and blue. The owner chose this palette. The themes of ADR-0024 are a
bigger change and none of their planned backgrounds is lighter than the old one, so the default
palette changes first.

## Files and areas

- `crates/menel/src/view/theme.rs`: token values, the minimum hue distance of project colours (35°
  to 30°) and a new test for the contrast of monograms.
- `crates/menel-core/src/grid.rs`: `Theme::menel`.
- `crates/menel/src/links.rs`, `crates/menel/src/search.rs`: colours drawn over the terminal.
- `docs/product/ui.md`, amendments in ADR-0012 and ADR-0019, a note in ADR-0024.

## How to test

1. `cargo test -p menel -p menel-core`, then `make ci`.
2. `make gallery-diff` and look at `target/gallery-diff/index.html`: every scene changes colour and
   none changes layout.
3. `make run` and check an agent session, a text selection, a search and a waiting session.

## Notes and follow-ups

- The palette has one grey for borders and active surfaces. `NEBULA_2`, which must show on top of
  it, is one step lighter (`#4E4E4E`).
- Secondary and muted text (`#C0C0C0` and `#B2B2B2`) are close, so ended sessions stand out less by
  colour. Their shape still tells them apart.
- Programs that paint their own colours do not follow the palette.
- Review the `slate`, `carbon` and `warm` bases of ADR-0024 before building themes.
