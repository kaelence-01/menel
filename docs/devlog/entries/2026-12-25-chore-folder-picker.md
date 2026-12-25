---
date: 2026-12-25
branch: feature/folder-picker
type: feat
author: Marcos Ramos Jacome
agents: claude:orchestrator, claude:implementer (sonnet ×5)
pr: pending
version: unreleased
---

# Folder picker and session cards

## What changes

- **New session in folder…**, **New workspace in folder…** and the folder fields of Settings ›
  Workspaces open a folder picker instead of asking for a typed path. It shows Windows folders or
  the folders of one WSL distro, with a switch between them.
- Known projects, the home and the drives are one click away. A path can still be typed or
  pasted, and a Windows path is converted when it is used in WSL.
- In Settings › Workspaces the sessions are cards inside the form instead of rows of the left
  column. Each card shows its shell, its folder and where it will open, and says so when the shell
  cannot start there.
- A WSL root is saved as `/home/…` while every shell is in that distro, and as
  `\\wsl.localhost\<Distro>\…` when another shell needs it.

## Why

Typing whole paths by hand was tedious, and nothing said which paths a shell could open. A
workspace can mix Windows and WSL sessions, so the folders on offer have to follow each session's
shell.

## Files and areas

- `docs/adr/0025-folder-picker.md`: the decision; amends ADR-0015 and ADR-0017.
- `crates/menel/src/folders.rs`: Windows and WSL paths, without I/O.
- `crates/menel/src/folder_io.rs`, `crates/menel-proc` (`wsl_home`): listing, on worker threads.
- `crates/menel/src/folder_picker.rs`, `palette.rs`, `app.rs`: the picker and where it opens.
- `crates/menel/src/view/folder.rs`, `view/editor.rs`, `view/settings.rs`: drawing.
- `crates/menel/src/editor.rs`: Browse, how folders are written, and "Opens in".
- `docs/product/ui.md`, `docs/guide/alpha.md`, `docs/roadmap.md`.

## How to test

1. `make ci`, and `make gallery-diff` for the before and after.
2. On Windows, `Ctrl+Shift+P` › **New session in folder…**: go into a folder, go up with
   `Backspace`, change to WSL with `Tab`, and choose with `Ctrl+Enter`.
3. Paste `C:\Users` with WSL selected (it is converted) and `/home` with Windows selected (it
   offers to switch).
4. Settings › Workspaces: open a workspace with a WSL and a PowerShell session, use **Browse…** in
   each, and check the folder under each card and the TOML on the right.

## Notes and follow-ups

- The folders are listed by the window, not by the host: the protocol does not change.
- In the picker, folders whose name starts with `.` or `$` are hidden until the filter does.
- *Opens in …* never blocks saving. It also says when the folder does not exist yet; a folder of
  a distro with no running session is not looked for, because reading it would start the distro.
- The `tree_row` component is gone: its handle and its drop marks are used by the cards.
- Two tests of the windowed environment list were removed: all its rows are drawn now.
- Built by five agents run as MENEL sub-sessions, two worktrees, without `menel-cli run`
  (ADR-0023 R6). Notes for that work: a worktree starts without the changes that are not
  committed, and an agent asks to trust folders outside its own, so its task file has to be
  inside the worktree.
- Tested by hand on Windows: listing Debian, `/mnt/c`, the drives and the user folder. The
  picker and the cards in the real window are left for the owner to try.
