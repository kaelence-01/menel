---
date: 2026-12-07
branch: fix/app-icon
type: fix
author: Marcos Ramos
agents: claude:tl
pr: pending
version: unreleased
---

# Application icon in menel.exe and the setup

## What changes

- **`menel.exe` carries the MENEL logo** (cyan symbol on the obsidian rounded square). Explorer,
  the Start menu and desktop shortcuts, and *Settings → Apps* now show it instead of the generic
  Windows program icon.
- **`MENEL-Setup.exe` and its uninstaller use the same icon** (`MUI_ICON`/`MUI_UNICON`).
- **`crates/menel/assets/menel.ico`** holds 9 sizes (16 to 256 px, PNG entries). It is drawn by
  the same code as the window icon, so there is one logo. `make icon` regenerates it.
- ADR-0011 gains point 9 and drops the icon from *Revisit if*.

## Why

In v0.1.1 the logo was set only at runtime (`with_window_icon`), which on Windows is just the
small title-bar icon. The executable had no icon resource and the NSIS script set no icon. Every
place that reads the icon from the file showed the generic one: Explorer, shortcuts, the setup
and *Settings → Apps*, whose `DisplayIcon` points at `menel.exe`.

## Files and areas

- `crates/menel-render/src/icons.rs`: `APP_ICON_SIZES` and `app_icon_ico()`, which writes the
  `.ico`. Tests cover the format, and a second test checks that the committed file still
  matches `app_icon()` within ±4 per channel, because anti-aliasing may differ slightly between
  CPUs.
- `crates/menel-render/examples/app_icon_ico.rs` and `make icon`: write the `.ico`.
- `crates/menel/build.rs`, `crates/menel/menel.rc`, `crates/menel/assets/menel.ico`: embed the
  icon with `embed-resource` 3 (new build dependency). It uses MinGW's `windres` from Linux and
  `rc` on Windows, and does nothing for other targets, so `menel` has no `cfg`. If no resource
  compiler is found, the build warns and the program ships without the icon. If compiling the
  resource fails, the build fails.
- `packaging/windows/menel.nsi`: setup and uninstaller icon, from a new required `ICON` define.
  `scripts/build-setup.sh` passes its absolute path. A path relative to `${__FILEDIR__}` broke
  because makensis already runs from the script's folder.
- `docs/adr/0011-windows-setup.md`: point 9.

## How to test

- `cargo test -p menel-render --lib icons` (the stale-icon test included).
- `cargo check -p menel --target x86_64-pc-windows-gnu`: the build script output in
  `target/x86_64-pc-windows-gnu/debug/build/menel-*/output` shows `rustc-link-arg-bins=…menel.lib`.
- On Windows: `make setup`, then check the icon of `MENEL-Setup.exe` and install it. After that,
  check `menel.exe` in Explorer, the Start menu entry, the desktop shortcut, *Settings → Apps*,
  and the taskbar while MENEL runs.

## Notes and follow-ups

- Windows caches icons: an old shortcut may keep the generic one until it is recreated or the
  icon cache is cleared.
- The window still sets only the small icon at runtime. If the taskbar or Alt+Tab keep a generic
  or blurry icon, the follow-up is to set the large window icon too (winit's
  `with_taskbar_icon`). That is Windows-only code, so under ADR-0006 it goes behind a function
  in `menel-proc`.
