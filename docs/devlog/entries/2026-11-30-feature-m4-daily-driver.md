---
date: 2026-11-30
branch: feature/m4-daily-driver
type: feat
author: Marcos Ramos
agents: "claude:orchestrator, claude:implementer-A, claude:implementer-B, claude:implementer-C, claude:implementer-D, claude:implementer-E, claude:implementer-F"
pr: pending
version: unreleased
---

# Daily-driver terminal: config file, zoom, shell choice and command palette

## What changes

- **Command palette (Ctrl+Shift+P).** Every app action is in one list. You filter it by typing
  (every word must appear in the name), move with Up/Down, and run an item with Enter or a click.
  Esc or a click outside closes it. Besides the existing shortcuts it offers:
  - a session with WSL, PowerShell, PowerShell 7 or Command Prompt (Windows), whatever the
    default shell is;
  - one entry per profile in the config file;
  - **New session in folder…**, which asks for a path;
  - **Reload config**.
- **Config file** `config.toml`. It lives in `%APPDATA%\menel\` on Windows, in
  `$XDG_CONFIG_HOME/menel/` or `~/.config/menel/` elsewhere, or wherever `MENEL_CONFIG` points.
  - It sets the terminal font family and size, the default shell for new sessions and named
    profiles (shell and folder).
  - A missing file means defaults. A broken file also means defaults, and the status line says
    why. Unknown keys and out-of-range sizes are reported and ignored or clamped.
  - A font that is not installed falls back to the built-in list (JetBrains Mono, Cascadia
    Mono, Consolas…), with a warning.
- **Zoom.** Ctrl+= (or Ctrl++), Ctrl+- and Ctrl+0, plus Ctrl+mouse wheel. The range is
  8–32 px, and Ctrl+0 goes back to the configured size. Ctrl+Shift+- is left alone because it
  types Ctrl+_ (undo in readline and Emacs).
- **Folders for new sessions.**
  - On Windows, `~` and relative paths resolve against the user's home.
  - In WSL sessions, Windows paths become `/mnt/c/...` and relative paths become `~/...`.
  - The guest now expands `~` and `~/x` against the Linux `HOME`. This also fixes `cwd = "~/x"`
    in `menel.toml` for WSL sessions, which used to make the spawn fail.
- A wanted session name (a profile's) that is taken gets `-2`, `-3`…
- The status line now advertises the palette and zoom. The alpha guide documents the palette,
  the config file and the new keys, and its known limits are brought up to date: copying the
  scrollback, mouse drag reports and panel scrolling shipped in the alpha polish branch.
- `menel-render`: `Renderer::set_mono_family(Option<&str>) -> bool` switches the terminal font
  at runtime. Family selection is a pure function with tests.

## Why

M4 is now about a terminal that works for real daily use. Before this branch the font was fixed
at 14 px in the code and new sessions always used one shell. Every action also needed a
memorised Ctrl+Shift shortcut. The palette makes everything reachable from one key. The config
file and profiles cover the owner's setup: WSL by default, a project folder one step away.

## Files and areas

- `crates/menel/src/config.rs` (new): location, parsing and loading of `config.toml`
- `crates/menel/src/palette.rs` (new): palette entries, filtering, keys, folder prompt
- `crates/menel/src/view/palette.rs` (new), `view/mod.rs`, `view/vm.rs`, `view/tests.rs`: the
  overlay and its hit regions
- `crates/menel/src/app.rs`, `state.rs`, `keys.rs`, `main.rs`, `Cargo.toml` (`serde`, `toml`)
- `crates/menel-render/src/engine.rs`, `renderer.rs`: runtime mono family
- `crates/menel-guest/src/stdio.rs`: `~` in the session cwd
- `docs/guide/alpha.md`

## How to test

- `make ci`.
- `make run`, then:
  - Ctrl+Shift+P, type `wsl`, Enter: a WSL session opens.
  - **New session in folder…** with `C:\Users` from a WSL default, and with `~/` from a
    PowerShell default.
  - Ctrl+= and Ctrl+-, Ctrl+wheel, then Ctrl+0.
  - Click outside the palette (it closes) and between two items (it stays open).
- Create `%APPDATA%\menel\config.toml` with the example from `docs/guide/alpha.md` and run
  **Reload config**. The font, the default shell and the `Profile: …` entries change. Add an
  unknown key and a size of 50: both are reported on the status line.

## Notes and follow-ups

- Work split: the TL wrote the contract first (the `Shortcut` variants, `PaletteView` and the
  `Hit` variants, `config::Profile` and the signatures, with `todo!()` bodies). Five Sonnet
  implementers then worked in parallel on render (A), config (B), palette logic (C), palette view
  (D) and guest (E). A sixth wired everything into the app (F). Every task passed on the first
  round.
- Zoom is not saved. A new window starts at the configured size.
- The default shell from the config applies to sessions opened from the UI. Workspaces keep
  their own (`menel.toml` `shell` or `[defaults]`).
- Not tried yet in a real window: palette clicks and dismiss strips, Ctrl+wheel, reload banners.
  They are covered by the owner's smoke run.
- Next M4 utilities: rename a session and search the scrollback.
