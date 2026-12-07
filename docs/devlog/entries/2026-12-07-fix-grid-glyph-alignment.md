---
date: 2026-12-07
branch: fix/grid-glyph-alignment
type: fix
author: Marcos Ramos
agents: claude:tl
pr: pending
version: unreleased
---

# Terminal text lines up with the cursor and fills its pane; zoom scales the whole window

## What changes

- **Every character is drawn on its own cell.** The cursor, selection and cell backgrounds now
  sit exactly under the text you type, however long the line.
- **Full-width lines reach the right edge of the pane.** Before, the shell's text ended 3–7 %
  short of the grid, so its columns did not seem to match the pane.
- **Wide and fallback-font characters keep their neighbours in place.** CJK, emoji and Nerd Font
  icons (oh-my-posh, powerlevel10k) are drawn centred in their own cells instead of pushing the
  rest of the line.
- **The grid is centred in the pane body.** The leftover of less than one cell is split between
  both sides instead of all going to the right and bottom.
- **Zoom (Ctrl+= / Ctrl+- / Ctrl+wheel) scales the whole window**, not only the terminal font:
  header, sidebar, pane headers, right panel and status line grow and shrink with it. The scale
  is the zoomed font size over the configured one, so Ctrl+0 and **Reload config** bring
  everything back to 100 %, and a `font.size` set in `config.toml` still only changes the
  terminal. The chrome stops at 200 %; past that only the terminal font grows, so the side
  panels do not crowd out the terminals. The banner shows `Zoom 129 % · font 18 px`.

## Why

Each row was shaped as one text run with cosmic-text's `set_monospace_width(cell width)`. In
cosmic-text 0.19 that does not pin glyphs to the cell. Without the `monospace_fallback` feature it
never resizes glyphs, and its final rounding divides pixels by em. With the cell width rounded up
from the font's natural advance (8.4 → 9 px at 14 px), the text drifted from the grid by up to
0.64 px per column: one whole cell every 14 characters at 100 % scale, every 35 at 125 %.

The fix keeps whole-pixel cells and stretches the advance with letter spacing,
`(cell width − natural advance) / font size` em, centring each glyph in its cell. Characters whose
shaped advance is not one cell (checked once per character and size, and cached) get their own
buffer at their column.

Zoom only changed the terminal font, so at a large zoom the grid outgrew the chrome around it,
and at a small one the chrome looked oversized. Every chrome size already goes through
`ViewConfig::scale`, so multiplying the window's scale factor by the zoom ratio is enough.

## Files and areas

- `crates/menel-render/src/layout.rs`: `row_segments` splits a row into fitted runs and isolated
  characters.
- `crates/menel-render/src/engine.rs`: `CellMetrics` (cell, natural advance, tracking),
  `glyph_fits`, `shape_row`. A row is now cached as several buffers with their x offset.
  `set_monospace_width` is gone.
- `crates/menel/src/view/geometry.rs`: the content rect is centred in the pane body.
- `crates/menel/src/app.rs`: `relayout` sets `ViewConfig::scale` to window scale × `zoom()`,
  capped by `MAX_CHROME_ZOOM`; new zoom banner.
- `docs/guide/alpha.md`: the zoom shortcut row.

## How to test

- `cargo test -p menel-render --lib`: `glyphs_start_on_their_cell_at_common_scales` checks every
  glyph of a line with ligature pairs at 14, 17.5 and 21 px (100/125/150 %).
  `a_wide_character_does_not_shift_the_columns_after_it` covers wide characters, and
  `row_segments_*` covers the split.
- `cargo test -p menel --lib view::`: `pane_contents_are_centred_in_the_pane_body`.
- In MENEL on Windows at 100 %, 125 % and 150 % scale: type a long line in PowerShell, bash and
  zsh and check the cursor stays right after the last character. Run `ls -la` or a TUI (htop, vim)
  and check that full-width lines reach the right edge. A prompt with Nerd Font icons should keep
  the text after each icon aligned.
- Zoom with Ctrl+= / Ctrl+- and Ctrl+wheel: the whole window scales, clicks on the sidebar and
  pane headers still hit what is drawn, and Ctrl+0 returns to 100 %. From 28 px up (with the
  default 14 px) the banner stays at 200 % while the font keeps growing. Close and reopen MENEL: the
  zoom is restored with the chrome at the same size.

## Notes and follow-ups

- A character from a fallback font gets one text buffer of its own. Rows full of such characters
  cost more to shape, but rows are cached by content, so this only matters while they change.
- Glyphs keep their natural size. A glyph wider than its cell (some icons) overflows to the right,
  as in other terminals.
