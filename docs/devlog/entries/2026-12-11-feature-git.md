---
date: 2026-12-11
branch: feature/git
type: feat
author: Marcos Ramos
agents: claude (orchestrator), claude-sonnet (implementers G-A, G-C, G-P, G-H, G-U1, G-L, G-U2)
pr: pending
version: unreleased
---

# Git in the pane header, branch switcher and protocol v4

## What changes

- **Git chip.** A pane whose folder is in a repository shows `⎇ branch` after the folder, with
  `●N` changed files (amber), `↑A` and `↓B`, or the short hash when detached. It drops before the
  folder in a narrow pane. The sidebar's project line starts with the branch of the project's
  first tab. The status refreshes when a pane appears or changes folder, and every 5 s while
  MENEL has focus.
- **Switcher.** Clicking the chip, or "Switch branch…" in the palette, opens a searchable list
  of Local, Remote and Worktrees:
  - `Enter` switches to the selected branch.
  - `Ctrl+Enter` or "Open as tab" opens the branch as a worktree tab in the same project. The
    worktree goes in `<repo>.worktrees/<branch>`, next to the repository.
  - MENEL never stashes. A switch over uncommitted changes is refused in place, and the
    switcher offers the worktree tab instead.
  - A branch checked out in another worktree opens that worktree.
  - If an agent is working or waiting in the same repository, MENEL asks before switching.
- **Git runs in the host, never in a terminal.** The host runs it for native sessions;
  `menel-guest` runs it for WSL sessions through a new `Exec` request that accepts only `git`.
  Every call sets `GIT_OPTIONAL_LOCKS=0`, `GIT_TERMINAL_PROMPT=0` and `LC_ALL=C`, with a timeout
  of 5 s for reads and 30 s for changes and a 1 MiB output cap. Each session has at most one git
  call in flight, repeated status requests are merged, and a 1 s cache answers polls.
- **`menel-cli git ID [--json]`** prints a session's Git state, for debugging.
- **Protocol v4.** `Hello` lists the host's features (`"git"`). Host, client and guest now skip
  messages they cannot decode instead of dropping the connection, so later requests need no
  version bump. A UI connected to a host without `"git"` shows nothing Git-related.
- **The update to this version restarts the host once, which ends the running sessions.**

## Why

ADR-0014, phase 3 of the plan for projects, tabs, layouts and Git. Users had to type `git`
into the same terminal an agent was using to see or change a branch. An old host kept running
by an update dropped the connection on any request it did not know.

## Files and areas

- `crates/menel-ipc`: `codec.rs` (`read_message`, `Frame`), `msg.rs`, `msg/git.rs` (new) and
  `msg/guest.rs` (`Exec`, `ExecDone`).
- `crates/menel-proc/src/exec.rs` (new): `run_limited`, `git_command`.
- `crates/menel-guest/src/stdio.rs`: git-only `Exec` on its own thread.
- `crates/menel-host`:
  - `src/git/{mod.rs, parse.rs, run.rs, jobs.rs}` (new): commands, parsers, operations, and
    the per-session queue and cache.
  - `backend.rs`, `local.rs`, `guest.rs`: `SessionHandle::exec`.
  - `registry.rs`: requests, worker threads, `Hello` features.
  - `server.rs`: tolerant reading.
- `crates/menel-client/src/lib.rs`: tolerant reading, `Client::features()`.
- `crates/menel-cli`: `git` command.
- `crates/menel/src`: `state.rs` (Git state, polling), `app.rs`, `switcher.rs` and
  `view/switcher.rs` (new), `palette.rs`, `view/{panes.rs, sidebar.rs, palette.rs, vm.rs,
  ui/}`, `gallery.rs`.
- `docs/product/ui.md`, `docs/guide/alpha.md`.

## How to test

- `make ci`. The host tests use the prebuilt guest, so `cargo build -p menel-guest` must run
  before `cargo test -p menel-host` when running them by hand.
- `menel --gallery <dir>`: chips in `window-grid.png`, the switcher in `window-switcher.png`,
  the uncommitted-changes refusal in `window-switcher-error.png`.
- Manual, in a real window on Windows (no automated test drives the UI against a live host):
  1. Open a native tab and a WSL tab in repositories and check their chips.
  2. Edit a file and see `●1` within 5 s.
  3. Switch branch from the chip.
  4. Try a switch with changes and check that MENEL refuses and offers the worktree tab.
  5. Open a worktree tab.
  6. Run `menel-cli git ID`.

## Notes and follow-ups

- Built in four waves:
  - G-A: protocol;
  - G-C and G-P in parallel: bounded runs and guest `Exec`, then the git parsers;
  - G-H: host wiring;
  - G-U1 and G-L in parallel, then G-U2: UI and CLI.

  Each task needed one round.
- Differences from ADR-0014:
  - A session that never reported its folder uses the folder it was started in. Without that,
    shells that do not send OSC 7 would never get a chip.
  - A status call that times out keeps the last chip; `GitInfo` has no "stale" mark.
  - Worktrees are created next to the main repository, even when requested from a linked
    worktree.
- In the agent confirmation, `Esc` goes back to the list. The branch list is fetched once each
  time the switcher opens.
- On timeout, git's direct child is killed but not its process tree. A hook still holding the
  pipes is abandoned after 500 ms.
- In the sidebar, the chip takes room from the status summary on narrow widths.
- `⎇` is drawn with Inter, because JetBrains Mono lacks it. Check it on Windows and macOS.
- `menel-cli git --json` prints `null` and exits 0 outside a repository.
