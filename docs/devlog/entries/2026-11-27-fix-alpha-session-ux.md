---
date: 2026-11-27
branch: fix/alpha-session-ux
type: fix
author: Marcos Ramos
agents: claude:orchestrator, claude:sonnet (session-ux)
pr: pending
version: unreleased
---

# Session UX: the pane says what happened, and a finished session can be removed

## What changes

- **A pane no longer gets stuck on "Attaching…".** When a session has ended, the pane says so and
  how to get rid of it: `Session ended (exit code 1) · Ctrl+Shift+W removes it`, or, for one the
  host lost on restart, `Lost when the host restarted; its screen is gone`. "Attaching…" is now
  only shown while a session that really is running is being attached. What happened and what to
  do about it are drawn on two lines, so a narrow grid pane cannot cut the hint off.
- **Ctrl+Shift+W removes a finished session.** On a running session it still kills it and asks
  for the second press. On one that already ended it sends `Forget` straight away (nothing can
  be lost) and the session leaves the sidebar.
- **Session names are not repeated.** A new session takes the lowest free `shell-N` instead of a
  counter that restarted with the app, so two sessions named `shell-1` cannot coexist.
- **A new session starts in the user's home**, instead of inheriting whatever directory the app
  was started from. Started by `make run`, that directory was the repository *inside WSL*, which
  Windows only sees as the UNC path `\\wsl.localhost\…`. PowerShell cannot use a UNC path as a
  working directory, so it showed its prompt as
  `PS Microsoft.PowerShell.Core\FileSystem::\\wsl.localhost\Ubuntu-24.04\home\…>` and every
  command ran over the WSL bridge; `cmd.exe` refuses it outright ("No se permiten rutas UNC").
  `make run` now starts the app from the install directory too, so the host does not sit on a
  UNC path either. A WSL session is unchanged: the guest starts in its own home.
- **`make dev-install` says what it is copying.** It names each binary, its size and how long it
  took, and warns once that copying through `/mnt/c` takes minutes:

  ```
  copying to Windows through /mnt/c, where an antivirus scans every .exe: minutes, not seconds
    menel.exe (17 MB) ...
    menel.exe done in 412s
  ```

## Why

Found while using the alpha. With two running sessions and two dead ones (one `Exited`, one
`Lost`), the owner reported a pane stuck on "Attaching…", no way to close a session, and the app
"taking a long time to open a session".

The three had one root between them: the UI could not say anything about a session whose screen
the host no longer keeps.

- The host answers `Attach` for such a session with an error, and the UI only showed it as a
  banner that fades, leaving the pane on "Attaching…" forever. The UI already knows the session's
  state, so it does not need the error.
- `kill_focused` only ever sent `Kill`, which does nothing once the process is gone, and the UI
  never sent `Forget` anywhere, so a dead session could only be removed with `menel-cli forget`.
- "Taking a long time to open" was most likely that same stuck pane: measured on the reference
  machine, the host starts in 228 ms, `spawn` returns in ~200 ms and PowerShell paints its prompt
  in about a second. Nothing in the spawn path is slow.

The install progress belongs to the same session of trying the alpha: `make run` printed nothing
for the ten minutes it spends copying `menel.exe`, so the owner took a half-written binary for a
broken app. The slowest step of the loop now reports itself.

## Files and areas

- `crates/menel/src/state.rs` (pane note, `close_focused` / `focused_is_active`, session naming)
- `crates/menel/src/app.rs` (the Ctrl+Shift+W arm), `crates/menel/src/view/vm.rs`
  (`PaneView::note`), `crates/menel/src/view/panes.rs`, `crates/menel/src/view/tests.rs`
- `Makefile` (progress lines in the `dev-install` copy loop; `make run` starts the app from the
  install directory)

## How to test

```bash
make ci
make run
```

In the app: open two sessions, kill one with Ctrl+Shift+W (twice), check the pane explains it
ended, press Ctrl+Shift+W again and check it leaves the sidebar. Restart the app and check the
new session is not called `shell-1` again. A new PowerShell session must show a plain
`PS C:\Users\<you>>` prompt, with no `Microsoft.PowerShell.Core\FileSystem::` in it.

## Notes and follow-ups

- The first version of the note was one line. `Canvas::text_centred` ellipsizes to the pane
  width, and in a three-pane grid the line was cut exactly at the `Ctrl+Shift+W` hint, which is
  the half that matters. Splitting the note at its `·` and drawing the hint on its own line
  fixed it without touching `view/canvas.rs`.

- **A `cmd.exe` session paints nothing until it is typed into.** Measured: 0 bytes after 20 s,
  while `powershell.exe` paints in about a second. Sending one line makes the whole screen appear
  at once, banner included, so the process is alive and ConPTY is holding the first paint back.
  It does not affect the default Windows shell (`powershell.exe`), but `shell = "cmd"` in a
  `menel.toml` gives a dead-looking pane. Likely fixed by nudging ConPTY with a resize right
  after the spawn; left for its own branch, where the nudge can be verified.
- The UI still ignores which session a `HostMsg::Error` belongs to, because the message does not
  carry one. Adding that field would change the wire format and need a `PROTOCOL_VERSION` bump;
  it is not needed for this fix, since the session state already says everything.
- A session that is running but genuinely slow to attach still shows "Attaching…" with no
  timeout.
