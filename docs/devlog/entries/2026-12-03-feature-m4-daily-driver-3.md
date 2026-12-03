---
date: 2026-12-03
branch: feature/m4-daily-driver-3
type: feat
author: Marcos Ramos
agents: "claude:orchestrator, claude:implementer-A, claude:implementer-B, claude:implementer-C, claude:implementer-D, claude:implementer-E"
pr: pending
version: unreleased
---

# Clickable links, clipboard from programs, visual bell and paste confirmation

## What changes

- **Links (Ctrl+hover, Ctrl+click).** Holding Ctrl over a link underlines it and shows a hand
  pointer. Ctrl+click opens it in the default browser, also inside programs that use the mouse.
  - `menel-core`: new `TerminalEngine::link_at` returning `Link { uri, start, end }` in the
    coordinates of `text_range`. An OSC 8 hyperlink on the cell wins. Otherwise `http://` and
    `https://` URLs are found in the cell's line, soft-wrapped rows joined. Trailing punctuation
    and unbalanced closing brackets are left out (`links::find_urls`).
  - `menel-proc`: new `open_url`. It uses `ShellExecuteW` on Windows and `xdg-open`/`open`
    elsewhere. It never goes through a shell, so `&` or `;` in a URL cannot run commands.
  - The UI opens only `http` and `https` (`links::openable`). On Windows the shell would also run
    a `file://` program, so any other scheme shows a banner instead.
- **Clipboard from programs (OSC 52).** vim, tmux, Neovim over ssh and some agents can copy to the
  system clipboard; the status line says how many lines.
  - `menel-core`: `EngineEvent::ClipboardStore`, capped at `MAX_CLIPBOARD_BYTES` (1 MiB).
    `osc52` is set to `OnlyCopy`, and read requests are never answered.
  - Copies found while redrawing a `Snapshot` are ignored: they were made before.
- **Visual bell.** The pane border flashes yellow for 150 ms. A session that rings while it is not
  focused gets a yellow mark in the sidebar until it is focused.
  - Protocol: `HostMsg::Bell { session }`, appended at the end of the enum so earlier variants
    keep their wire encoding. The host broadcasts it to every client, attached or not, at most
    once per session every `BELL_MIN_INTERVAL_MS` (1 s).
  - `menel-cli watch` prints `bell`.
- **Multi-line paste confirmation.** Pasting text with line breaks into a program without
  bracketed paste asks first ("Paste N lines" / "Cancel" in the palette). Without bracketed paste
  the shell would run each line.
  - Config: `[paste] warn_multiline = false` turns the question off.
- The alpha guide documents links, OSC 52, the bell, the paste question and their limits.

## Why

These are everyday things a terminal is expected to do. Agents and build logs print URLs. Remote
editors and tmux copy through OSC 52. A bell in a background session is often an agent or a
build asking for attention. A multi-line paste into a plain prompt running every line is an easy
accident.

## Files and areas

- `crates/menel-core/src/lib.rs`, `links.rs` (new), `alacritty.rs`, `alacritty/tests.rs`,
  `null.rs`: `link_at`, URL detection, OSC 52
- `crates/menel-ipc/src/msg.rs`: `HostMsg::Bell`, `BELL_MIN_INTERVAL_MS`
- `crates/menel-host/src/registry.rs`, `tests/host.rs`: bell broadcast and rate limit
- `crates/menel-proc/src/platform.rs`, `platform/windows.rs`, `Cargo.toml`: `open_url`
- `crates/menel-cli/src/commands.rs`: `watch` prints `bell`
- `crates/menel/src/links.rs` (new), `state.rs`, `app.rs`, `input.rs`, `palette.rs`,
  `config.rs`, `main.rs`, `view/vm.rs`, `view/panes.rs`, `view/sidebar.rs`, `view/tests.rs`
- `docs/guide/alpha.md`, `docs/roadmap.md`

## How to test

- `make ci`.
- `make run`, then:
  - `echo https://example.com/docs_(v2).` and hold Ctrl over it: it is underlined without the
    final `.`, and the pointer is a hand. Ctrl+click opens the browser.
  - `printf '\e]8;;https://example.com\e\\click me\e]8;;\e\\\n'`: Ctrl+click on `click me`
    opens example.com.
  - `printf '\e]8;;file:///C:/Windows/notepad.exe\e\\local\e]8;;\e\\\n'`: Ctrl+click only shows
    "MENEL only opens http and https links".
  - `printf '\e]52;c;%s\a' "$(printf 'hola\nmundo' | base64)"`: the status line says 2 lines
    were copied, and Ctrl+V elsewhere pastes them.
  - Open a second session, focus the first, and run `sleep 2; printf '\a'` in the second one
    before switching: its sidebar row gets a yellow mark, and focusing it clears the mark. In
    the focused session, `printf '\a'` flashes the border.
  - In `bash --norc` (no bracketed paste), copy two lines and paste: the palette asks first.
    Esc cancels; Enter pastes. In a shell with bracketed paste it pastes straight away.

## Notes and follow-ups

- Work split:
  - The TL wrote the contract first, with `todo!()` bodies: `Link` and `link_at`,
    `ClipboardStore`, `HostMsg::Bell`, `open_url`, the state, palette, input and config
    signatures, and the view-model fields.
  - Four Sonnet implementers then worked in parallel: A on core links and OSC 52; B on the host
    bell, `open_url` and the CLI; C on state, view and the app-side links; D on the paste
    confirmation, palette and config.
  - A fifth (E) wired `app.rs`.
  - Every task passed review on the first round, with three small TL fixes:
    - B's files came back with CRLF line endings and literal NUL bytes in two string literals.
      The TL converted them back to LF and `'\0'`.
    - C's `link_at_honours_the_display_offset` expected the URL on the wrong row: 30 line feeds
      on 24 rows put it on line -7, which is row 0 at offset 7.
    - B's Windows `open_url` sat after the test module of `platform/windows.rs`.
      `clippy::items_after_test_module` only fires when building for Windows, so
      `make check-targets` caught it.
    - E's hover cache skipped the lookup in the same cell even after output had cleared the
      link. It now looks again whenever the state lost the link
      (`State::has_hover_link`).
- File paths with a line (`src/main.rs:42`) are not clickable yet. Opening them well needs the
  shell's folder (OSC 7) and an editor setting; that is a branch of its own.
- OSC 52 from a session that is not on screen is lost, because the UI only follows the output
  of the sessions it shows. If it matters, the host could forward copies the way it forwards
  bells.
- A hovered link disappears when its session prints or scrolls, and comes back on the next
  pointer move. Over a streaming agent the underline may flicker.
- Not tried yet in a real window: the hand pointer, the border flash, the sidebar mark, and
  `ShellExecuteW`. They are covered by the owner's smoke run.
