---
date: 2026-12-17
branch: feature/titlebar-integrated
type: feat
author: Marcos Ramos
agents: claude:orchestrator, claude-sonnet:T4-config, claude-sonnet:T5-view, claude-sonnet:T6-app
pr: pending
version: unreleased
---

# Integrated title bar: step 2 (ADR-0020)

## What changes

- **The top row is the title bar** (default on Windows and macOS). There is no system title bar.
  - A `TITLE_BAR_H` row spans the window. It holds the brand band (moved out of the sidebar), the
    project pill, tabs and layout presets, free drag space, and on Windows the
    minimise / maximise-restore / close buttons.
  - Close hovers in `CAPTION_CLOSE` (#C42B1C, the only colour outside the palette).
  - The sidebar, panes and right column start under the row, and the panes gain the old tab bar's
    height.
  - In narrow windows the tabs collapse to `+N` before the buttons or the `TITLE_DRAG_MIN` drag
    space give way.
  - Full screen hides the buttons and the drag space.
  - On macOS the native traffic lights keep a 78 px leading inset.
- **Window behaviour.**
  - Drag areas and the maximise button go to Windows as caption regions (winit patch 3, already
    merged). They are recomputed from the frame's hits and sent only when they change. This gives
    native drag, double-click, the system menu, `Win+Arrow`, edge resize and the Windows 11 snap
    layouts flyout.
  - The buttons act on release over the button that got the press. Close follows the same path as
    the window's close request.
  - On macOS the app starts the drag itself, and a double-click maximises.
  - The window title names the focused session (`MENEL — project › tab`).
- **Setting.**
  - `[window] title_bar = "integrated" | "native"`. When the key is absent, the platform default
    applies: integrated on Windows and macOS, native elsewhere. A wrong value warns and keeps the
    default.
  - Settings › General has a *Title bar* select with the note *Applies the next time MENEL
    starts.*, and the usual restart note when changed.
  - The frame is chosen when the window is created; a config reload does not change it.
- **Tab bar, native mode too.** The project pill takes at most a quarter of the room left of the
  presets (it was a third). At 900 px, `+N` and `+` overlapped the presets.
- **Docs.**
  - `ui.md`: the title bar section is now current.
  - `alpha.md`: the `[window]` key and the Settings field.
  - `releasing.md`: the manual Windows checks.
  - The roadmap item is ticked, and the ADR status updated.

## Why

ADR-0020: the native caption was the last bright strip above the quiet surfaces, and it cost a
row of height. The tabs belong in the title bar, as in other modern terminals. Step 1, the
`menel-window` crate and the winit patch came in `feature/titlebar`. The owner passed the snap
layouts spike on Windows 11 (flyout, native drag and resize, two monitors of different scale,
maximised work area), which opened step 2.

## Files and areas

- `crates/menel/src/app.rs`: window attributes, title bar state, caption regions, buttons, drag
  and window title.
- The setting and its select: `crates/menel/src/{config,config_edit,general,settings}.rs` and
  `view/general.rs`; `crates/menel/Cargo.toml` (`menel-window`) and `Cargo.lock`.
- The view:
  - `crates/menel/src/view/{vm,theme,geometry,mod,sidebar,tabbar,tests}.rs` and
    `view/ui/{mod,tests}.rs`: the layout, `caption_button` and `caption_layout`.
  - `gallery.rs`: the scenes `window-titlebar{,-narrow,-macos,-hover}.png`.
- Docs: `docs/product/ui.md`, `docs/guide/{alpha,releasing}.md`, `docs/roadmap.md` and
  `docs/adr/0020-integrated-title-bar.md`.

## How to test

- Run `make ci`.
- Run `menel --gallery <dir>` and look at `window-titlebar*.png` and
  `window-settings-general.png`.
- On Windows 11, with the release build, go through the title bar checks in
  `docs/guide/releasing.md`:
  - the snap flyout on maximise;
  - drag, double-click and the right-click menu;
  - `Win+Arrow`;
  - edge and top-row resize;
  - the maximised work area;
  - monitors of different scale;
  - the red close;
  - remote desktop.
- Set `[window] title_bar = "native"` (or switch it in Settings › General) and restart. The dark
  system bar is back, the brand band is back in the sidebar, and the tab bar is under it.

## Notes and follow-ups

- Agents: Claude Sonnet, one round each.
  - T4: config and the General select.
  - T5: the view (layout, buttons, `caption_layout`, gallery).
  - T6: the app wiring.
- The orchestrator wrote the shared view-model contract (`Hit::Caption`, `Hit::TitleDrag`,
  `TitleBarView`, the new fields) and the docs (T7).
- T4 added `title_bar` to two `General` constructors outside its files: `app.rs`
  `running_general`, and a `settings.rs` test. This was a gap in its task, not an agent error.
- Not yet checked on a real window: the full MENEL build on Windows 11 and macOS. Only the spike
  ran on Windows.
- macOS double-click always maximises. Reading the system's *double-click a window's title bar*
  setting is pending.
- Caption buttons ignore clicks while the palette, picker or update popover is open; the drag
  areas still work.
- The bar's sizes follow the chrome zoom (`cfg.scale`); the resize band does not.
