---
date: 2026-12-03
branch: feature/ui-restyle
type: feat
author: Marcos Ramos
agents: "claude:orchestrator, claude:implementer-E1, claude:implementer-E2, claude:implementer-E3, claude:implementer-E4"
pr: pending
version: unreleased
---

# UI restyle: every screen on the design system

## What changes

Every screen now follows the approved canvas (*MENEL UI — propuesta de sistema de diseño*) and is
built from the ADR-0009 tokens and components. The token lint's legacy allowlist is empty.

- **Layout:**
  - a full-width header and command line;
  - the sidebar, panes and right panel as cards separated by `size::GAP`;
  - the terminal on VOID: `Theme::menel()`'s background is now VOID, so the padding and the
    cells match.
- **Header:**
  - the brand lockup (symbol and wordmark);
  - the workspace name (nothing without a workspace);
  - the host status with its dot;
  - MENEL's own footprint (`MENEL 0.6% CPU · 71 MB`, this window plus `menel-host`, sampled
    every 2 s);
  - the Focus/Grid and Panel buttons.
- **Command line (bottom):** a `› Run a command… Ctrl+Shift+P` button that opens the palette
  on click (`Hit::OpenPalette`), then the shortcut hints or the banner.
- **Sidebar:**
  - workspace groups, with "Sessions" for the rest;
  - rows with a selected edge, the name, memory, an attention badge and a bell mark;
  - a status chip (colour + shape + label) and the agent kind, or the shell kind;
  - a CPU sparkline and the CPU %.
- **Panes:**
  - the header has the title, kind, status chip, agent kind and `CPU · memory`, dropped from
    the right on narrow panes;
  - a CYAN focus ring, or a WAITING ring while the bell flashes.
- **Right panel:**
  - an attention card: items with a coloured bar, a chip, the age, the text, and Open/Dismiss;
  - a resources card: rows with a meter of the machine's CPU share, then MENEL's row and the
    total.
- **Palette and search bar** draw in a new popup layer (`Frame::popup`, `Canvas::set_popup`),
  above the terminal grids. Before, the palette's box and dimming were drawn under the
  terminals, so terminal text showed through the palette. The gallery made it visible.
- **View-model data** behind it:
  - status labels that always agree with the dot;
  - the agent kind;
  - a per-session CPU history (`CPU_HISTORY` samples);
  - `cpu_share` from the logical core count;
  - pane kind, CPU and memory;
  - `ViewModel::overhead`.
- **Cleanup:**
  - removed the legacy `Style::ui`/`mono`/`bold`, `Canvas::button`/`outline` and
    `theme::dot_color`, and the `dead_code` allows of wave 1;
  - new tokens `size::COMMAND_W`, `SEARCH_W` and `SEARCH_MIN_W`;
  - `ui::status_chip_width` lets a row lay out a chip before drawing it.

## Why

The owner wanted the UI settled before more features, so new work inherits it. Wave 1
(`feature/ui-system`) built the system; this branch applies it to every screen, which makes the
token lint cover the whole view.

## Files and areas

- `crates/menel-render/src/types.rs` (`Layer`, `Frame::popup`), `engine.rs` (popup pass),
  `lib.rs`, `tests/offscreen.rs`
- `crates/menel-core/src/grid.rs` (VOID terminal background)
- `crates/menel/src/view/geometry.rs`, `mod.rs`, `sidebar.rs`, `right.rs`, `panes.rs`,
  `palette.rs`, `search.rs`, `canvas.rs`, `theme.rs`, `ui/mod.rs`, `lint.rs`, `vm.rs`,
  `tests.rs`
- `crates/menel/src/state.rs`, `app.rs`, `gallery.rs`
- `docs/product/ui.md`, `docs/roadmap.md`

## How to test

- `make ci`.
- `cargo run -p menel -- --gallery /tmp/menel-gallery`:
  - `window-grid.png` should match the canvas's grid board;
  - `window-focus-palette.png` shows the palette above the terminal, with the window dimmed.
- `make run`:
  - check the header (logo, workspace, host, MENEL's footprint);
  - click the command line to open the palette;
  - Ctrl+Shift+F to see the search bar over the pane;
  - ring a bell in a background session;
  - look at the sparklines filling in over a few seconds.

## Notes and follow-ups

- Work split:
  - The TL wrote the contract first: new view-model fields with placeholders, `Hit::OpenPalette`,
    and the VOID terminal background.
  - Four Sonnet implementers then worked in parallel: E1 on state, app and gallery data; E2 on
    geometry, header, command line, palette, search and the view tests; E3 on the sidebar and
    right panel; E4 on the panes.
  - The TL relayed cross-file test fixes between implementers, replaced E4's draw-and-discard
    chip measure with `ui::status_chip_width`, and moved E2's local sizes into tokens.
  - After the cleanup, the TL added the popup layer: the gallery showed the palette under the
    terminal grid.
- MENEL's footprint appears about 2 s after connecting: CPU % needs two samples.
- The pane header shows the session kind, not its folder; the folder needs OSC 7 (the clickable
  paths branch).
- Not tried in a real window: hover states, and the look at 125 % / 150 % on a real screen. The
  gallery has a 1.5 scene; the owner's smoke run covers the rest.
