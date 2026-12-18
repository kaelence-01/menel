# ADR-0021 — The command line moves into the sidebar; compact sidebar

- **Status:** Proposed
- **Date:** 2026-12-18
- **Follows:** [ADR-0019](0019-quiet-surfaces.md), [ADR-0020](0020-integrated-title-bar.md)
- **Closes:** criterion 8 of the [visual roadmap](../product/visual-roadmap.md) for the sidebar

## Context

The owner asked (2026-12-18) for more terminal area and calmer chrome:

1. The tabs of the tab bar sit too close to each other (`space::XS` between them).
2. The layout presets (*Focus · Main + stack · Columns · Grid*) are four text segments that take
   about 230 px of the tab bar.
3. The command line is a full-width row (`size::STATUS_H`, 30 px) under the whole window. It
   holds *Run a command*, banners, the update chip, the host status, MENEL's own usage and the
   *Panel* button. The terminal area ends above it.
4. The sidebar is a fixed 240 px and cannot shrink or hide (criterion 8 of the roadmap).

## Decision

### 1. Tabs breathe

The gap between tabs becomes `space::M` (was `space::XS`).

### 2. Icon-only layout presets

The four presets are four small icons drawn from rectangles (no icon font): one block, a large
block with two small ones, three columns, a 2×2 grid. The selected one keeps the NEBULA_2
segment with STAR ink; the others SILVER. The *Custom* mark stays as text. Each segment is
`size::SEGMENT_H` wide plus `space::M`; the control shrinks from about 230 px to about 130 px.

### 3. No bottom row

- The window has no command line row: the body extends to the bottom margin.
- **Run a command** lives at the foot of the sidebar: a full-width button (`›`, label, the
  `Ctrl+Shift+P` key hint), and under it one line with the host status mark and message, and the
  update chip at its right. The session list ends above this foot.
- **Panel** becomes an icon button in the top row (right of the tabs, before the caption
  buttons when the title bar is integrated). Same hit, same shortcut.
- **MENEL's own usage** is dropped from the chrome: *Resources* in the right column already
  lists it.
- **Banners** become a toast: an ELEVATED card with WAITING text at the bottom of the centre
  area, over the terminals (popup layer). It uses the same expiry as today.
- The update popover opens from the chip, as before.

### 4. Compact sidebar

- A sidebar toggle (icon button in the Projects heading, `Ctrl+Shift+E`, and a palette entry
  *Show or hide the full sidebar*) switches between the full sidebar (`size::SIDEBAR_W`) and a
  compact rail (`size::SIDEBAR_COMPACT_W`, 56 px).
- The rail shows, per project, its monogram (the focused project on an OBSIDIAN tile) and under
  it the status marks of its sessions, at most `COLLAPSED_MARKS`. A click on a monogram focuses
  that project's focused or first session. The foot shows a `›` button that opens the palette and
  the host status mark. The brand band shows only the symbol.
- The choice is per window and is not persisted; a new window starts with the full sidebar.
- The rail hides the update chip, the version mark and attention badges; expanding shows them.

## Consequences

- Terminal area: +30 px of height, and +184 px of width in the compact rail.
- `view/geometry.rs`: `Regions` loses `status` and gains `panel_toggle`; `ViewConfig` gains
  `sidebar_compact`, set by the app from `State`.
- `view/ui`: icon segments for the presets; `view/sidebar.rs`: foot and rail; `view/mod.rs`:
  `command_line` goes away, the toast is new.
- `State`: `sidebar_compact`, `toggle_sidebar`; `Shortcut::ToggleSidebar`; `Hit::ToggleSidebar`.
- The tests and gallery scenes that placed things in the command line move with them.
- Icons without labels are learned by use; `Ctrl+Shift+G` (*Next layout preset*) still cycles
  them by name in the palette. A tooltip is the follow-up (see *Revisit if*).

## Alternatives considered

- **Keep a one-line status bar.** Gains less vertical space and keeps two places for status.
- **Hide the sidebar completely.** Loses the status marks and the way back to other projects
  with the mouse; the rail keeps them in 56 px.
- **A dropdown for the presets.** Smallest, but each change of layout costs an extra click.
- **Persist the compact choice.** Needs a config key; not asked for.

## Revisit if

- Hover tooltips exist: the preset and toggle icons should use them.
- The sidebar needs a free width, not only two sizes.
