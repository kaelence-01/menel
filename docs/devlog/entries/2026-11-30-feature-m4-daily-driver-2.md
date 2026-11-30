---
date: 2026-11-30
branch: feature/m4-daily-driver-2
type: feat
author: Marcos Ramos
agents: "claude:orchestrator, claude:implementer-A, claude:implementer-B, claude:implementer-C, claude:implementer-D, claude:implementer-E"
pr: pending
version: unreleased
---

# Rename sessions, scrollback search and remembered zoom

## What changes

- **Scrollback search (Ctrl+Shift+F).** A bar at the top right of the focused session searches
  the whole scrollback and the screen as you type.
  - Every match is highlighted. The current one has its own colour and is scrolled into view,
    starting from the newest.
  - Enter or Up goes to the previous (older) match, Shift+Enter or Down to the next. Both wrap
    around. Esc or Ctrl+Shift+F closes the bar.
  - Matching is plain text with smart case: it ignores case unless the query has an uppercase
    letter. It follows soft-wrapped lines, never crosses hard line ends, and keeps exact columns
    with wide characters.
  - New output re-runs the search at most once per frame while the bar is open.
  - `menel-core`: new `TerminalEngine::search` returning `SearchMatch` in the absolute line
    coordinates of `text_range`. It keeps at most the newest 10 000 matches.
- **Rename sessions (Ctrl+Shift+R, or "Rename session…" in the palette).** The palette opens on
  a prompt with the current name already typed.
  - The host keeps the name: it persists it and broadcasts it to every client.
  - Protocol: `ClientMsg::Rename` and `HostMsg::SessionRenamed`, appended at the end of their
    enums so the earlier variants keep their wire encoding. The shared check is
    `check_session_name`: 1–64 characters, no control characters, no `/`.
  - The host refuses duplicate names, and workspace sessions, because `menel-cli up/down/status`
    find those by their `menel.toml` name.
  - New `menel-cli rename <id> <name>`, and `menel-cli watch` prints `session_renamed`.
- **Remembered zoom.** The zoom is saved when the window closes in `ui-state.toml`, next to
  `config.toml`, so the app never rewrites the user's file. The next start uses it. Ctrl+0 or
  **Reload config** returns to the configured size and drops it. The file is written atomically.
- Restored a "why" comment in `menel-client` (an undecodable frame from a newer host is
  skipped) that was deleted by mistake in `docs/m4-terminal-first`.
- The alpha guide documents search, rename and the remembered zoom, and its known limits are
  updated.

## Why

These are the next everyday utilities for M4. Agent sessions are easier to tell apart with
their own name. Finding an error or a path in a long build log needs a search. Re-applying the
zoom on every start was a small but daily annoyance.

## Files and areas

- `crates/menel-core/src/lib.rs`, `alacritty.rs`, `alacritty/tests.rs`, `null.rs`: search
- `crates/menel-ipc/src/msg.rs`: `Rename`, `SessionRenamed`, `check_session_name`
- `crates/menel-host/src/registry.rs`, `tests/host.rs`: rename in the host
- `crates/menel-cli/src/commands.rs`, `tests/cli.rs`: `menel-cli rename`
- `crates/menel/src/search.rs` (new), `view/search.rs` (new), `view/mod.rs`, `view/vm.rs`,
  `view/tests.rs`: search state and bar
- `crates/menel/src/palette.rs`, `keys.rs`, `config.rs`, `state.rs`, `app.rs`, `main.rs`
- `crates/menel-client/src/lib.rs`: restored comment
- `docs/guide/alpha.md`, `docs/roadmap.md`

## How to test

- `make ci`.
- `make run`, then:
  - Run `ls -la /usr/bin` (or any long output) and press Ctrl+Shift+F. Type `zip`: the matches
    are highlighted and the counter shows `N/M`. Enter walks up through the scrollback,
    Shift+Enter walks down, and Esc closes.
  - Type `Zip` (uppercase): case now matters.
  - Ctrl+Shift+R, type a new name, Enter. The sidebar and `menel-cli ls` show it. Try an empty
    name, a name with `/`, and a name another session has: each one shows a banner.
  - Ctrl+= twice, close the window, `make run` again: the font is still larger. Ctrl+0, close,
    reopen: back to the configured size.

## Notes and follow-ups

- Work split: the TL wrote the contract first: the trait method, the protocol variants, the
  `Shortcut`s, `SearchView`, the `search.rs` signatures, the palette and config functions, with
  `todo!()` bodies. Four Sonnet implementers then worked in parallel on core search (A), protocol,
  host and CLI (B), search state and bar (C), and palette, zoom file and key tests (D). A fifth
  wired the app (E). Every task passed on the first round.
- While the search bar is open, a session with flooding output searches its full scrollback
  once per frame (10 000 lines). This is fine in tests. If it shows up as CPU during daily use,
  throttle the re-run (for example every 200 ms).
- With the bar open, plain keys go to the search, not to the shell. Shortcuts still work.
- Rename uses Ctrl+Shift+R instead of F2: F2 belongs to programs such as `htop` and `mc`.
- Not tried yet in a real window: the bar layout, the match colours, and saving the zoom on
  exit. They are covered by the owner's smoke run.
