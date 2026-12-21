---
date: 2026-12-21
branch: feature/visual-baseline
type: feat
author: Marcos Ramos
agents: claude:orchestrator,claude-sonnet:T1
pr: pending
version: unreleased
---

# Visual baseline: gallery at two scales and before/after compare

## What changes

- `menel --gallery <dir>` renders every scene at 1× and 1.5× (`<scene>.png` and
  `<scene>@1.5.png`) from one scene table. The old one-off `window-grid@1.5.png` now comes from
  the rule; `window-settings-narrow.png` is now 1× (it was only rendered at 1.5×) and has its
  `@1.5` twin. 26 scenes, 52 PNGs, about 2 s.
- New scenes for states later visual phases change:
  - `window-ended`: the focused session exited with code 1 (pane note and the status-line
    banner) and a lost session in the sidebar. The texts come from `state.rs`
    (`pane_note`, `ended_note`, `session_status`, now `pub(crate)`), so the scene follows any
    change to their wording.
  - `window-settings-disabled`: Settings › Updates with *Check now* disabled.
  - `window-settings-focus`: the workspace editor with the keyboard on a text field.
- `make gallery` writes the gallery to `target/gallery/`.
- `make gallery-diff [base=<ref>]` renders the base ref (default `develop`, in a temporary
  worktree under `target/`) and the working tree, then writes
  `target/gallery-diff/index.html`: changed scenes before, after and as a difference image, then
  added, removed and unchanged ones. `scripts/gallery-compare.sh BEFORE AFTER OUT` compares any
  two gallery folders, for example two saved releases.
- The visual roadmap marks the V1 items done, `docs/product/ui.md` and `CLAUDE.md` point to
  `make gallery-diff`.

## Why

V1 of the visual roadmap: every later phase is judged on the same pictures, and a review should
not depend on opening PNGs one by one. The gallery is deterministic byte for byte, so a plain
byte comparison tells exactly which scenes a change touched.

## Files and areas

- `crates/menel/src/gallery.rs` (scene table, scales, three scenes, tests).
- `crates/menel/src/state.rs` (three text helpers made `pub(crate)`).
- `scripts/gallery-compare.sh`, `scripts/gallery-diff.sh`, `Makefile` (`gallery`,
  `gallery-diff`).
- `docs/product/visual-roadmap.md`, `docs/product/ui.md`, `CLAUDE.md`.

## How to test

- `make gallery`: 52 PNGs in `target/gallery/`; look at `window-ended.png`,
  `window-settings-disabled.png` and `window-settings-focus.png`.
- `make gallery-diff`: against `develop` it lists `window-settings-narrow.png` as changed (now
  1×) and the `@1.5` scenes and the three new ones as added; open
  `target/gallery-diff/index.html`.
- `cargo test -p menel gallery`: scene names are unique bare names; the ended scene ends the
  focused session.
- `make ci`.

## Notes and follow-ups

- Hover on a sidebar row has no scene: the app has no hover state for sidebar rows. V3 adds the
  state and its scene together.
- In `window-settings-disabled` the disabled *Check now* is hard to tell from an enabled one
  (only DIM text): input for criterion 6 of the visual roadmap (V2/V6).
- The first `make gallery-diff` builds the base in its own folder (`target/gallery-base-build`,
  a full release build, about 4 min); later runs are incremental. With a shared target folder
  cargo reused the other tree's binary and reported no change.
- Left for the owner: real screenshots at 100 % and 150 % scaling, and V0's Windows checklist.
- The *MENEL Feature Demo* artifact still has to show the current build as *Actual*.
