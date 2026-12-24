---
date: 2026-12-24
branch: feature/new-session-menu
type: feat
author: Marcos Ramos
agents: claude:orchestrator
pr: pending
version: unreleased
---

# New session menu, no duplicated distro and the default shell on +

## What changes

- On Windows the sidebar has a single `+` instead of **+ New** and `▾`. It lists each WSL
  distribution, PowerShell, and PowerShell 7 when it is installed, and opens on the default shell,
  so `+` and Enter opens that one. It is there with one distribution too. On Linux and macOS the
  `+` still opens the default shell at once.
- The command palette no longer shows the default distribution twice: the distributions replace
  **New session: WSL**, and the default one says so. The plain entry stays only while the
  distributions are not known.
- The `+` of the tab bar and of each project opens the default shell when one is set. With none
  set it copies the shell of the project's tab, as before. Ctrl+Shift+T does not change.
- The shell lists of Settings name the distribution: `WSL (default: Ubuntu)`.

## Why

With two distributions the palette offered three WSL entries, two of them for the same one. Users
who always work in one shell had no one-click way to open it from a tab of another shell, and the
distribution list was hidden from anyone with a single distribution.

## Files and areas

- `crates/menel/src/shells.rs` (new): the distributions, the default one and the rows of the menu.
- `crates/menel-proc/src/platform.rs`, `platform/registry.rs`: default distribution from the
  registry, `on_path` to find PowerShell 7.
- `crates/menel/src/app.rs`, `palette.rs`, `state.rs` (`Here::with_shell`), `editor.rs`,
  `general.rs`, `settings.rs`, `view/`, `gallery.rs` (new scene `window-shell-menu.png`).
- `docs/guide/alpha.md`, `docs/product/ui.md`.

No change to the host, the protocol or the CLI.

## How to test

1. `make ci`, then `make gallery-diff` and look at `window-shell-menu.png`.
2. On Windows, click the `+` next to **Projects**, press Enter and check that the default shell
   opens; repeat with another row.
3. Open the palette with two distributions: one entry each, one marked *default distro*.
4. Set WSL in Settings › General, focus a PowerShell tab of a project and click the `+` of the tab
   bar: a WSL tab opens in the same folder under `/mnt/c`.

## Notes and follow-ups

- A tab that goes from WSL to a native shell starts in the user's home, even from `/mnt/c`.
- Command Prompt is in the palette and not in the menu, unless it is the default shell.
- The compact sidebar has no `+`; the palette covers that case.
