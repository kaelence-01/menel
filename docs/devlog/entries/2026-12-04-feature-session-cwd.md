---
date: 2026-12-04
branch: feature/session-cwd
type: feat
author: Marcos Ramos
agents: "claude:orchestrator, claude:implementer-A, claude:implementer-B, claude:implementer-C"
pr: pending
version: unreleased
---

# Session folder: OSC 7 / OSC 9;9 from the shell to the pane header

## What changes

MENEL now knows the folder each session's shell is in, as the shell reports it at every prompt.

- **Core (`menel-core`):**
  - `signals::Scanner` recognises OSC 7 (`file://host/path`, percent-decoded, host ignored;
    `/C:/x` becomes `C:/x`, a bare `C:` becomes `C:/`) and ConEmu's OSC 9;9 (`9;9;"C:\path"`,
    quotes optional) as `Signal::WorkingDir`. The other ConEmu subcommands stay ignored.
  - `AlacrittyEngine` runs its own scanner over every chunk and emits
    `EngineEvent::WorkingDir` on every report; `alacritty_terminal` ignores both sequences.
- **Protocol (`menel-ipc`), version 2:**
  - `SessionInfo::cwd: Option<String>`, last field, `#[serde(default)]`, so older `state.json`
    files still load. A field in `SessionInfo` changes its postcard encoding, hence the version
    bump; host, guest, UI and CLI ship together.
  - `HostMsg::SessionCwd { session, cwd }`, appended last.
- **Host:** stores the reported folder in `SessionInfo::cwd`, persists it, and broadcasts
  `SessionCwd` only when it changes, not at every prompt. Every report of a chunk is applied in
  order. The spawn's `cwd` is not used as a starting value: in a shell that never reports, it
  would go stale after the first `cd`.
- **UI:**
  - the pane header shows the folder in place of the session kind (`~/kaelence/menel`): the
    home becomes `~` (any `/home/<user>` or `/root` for WSL; the app's own home for native
    sessions, case-insensitive on Windows paths), and deeper paths keep `…/` plus the last three
    folders;
  - the palette gets **New session here**: the focused session's kind of shell (`wsl:<distro>`,
    or the default shell when it is native, otherwise `powershell` on Windows) in its folder;
  - the gallery's first panes show sample folders, the rest keep the kind.
- **`menel-cli`:** `ls` gets a `CWD` column (`-` when unknown), `ls --json` and
  `session_created` carry `cwd`, and `watch` prints `session_cwd` events.
- **Docs:** [alpha guide](../../guide/alpha.md#session-folder) — what the folder is for, and the
  line to add for bash, zsh, PowerShell and Command Prompt (fish reports it on its own).

## Why

The pane header showed only `wsl`/`native`. Knowing the folder is the first step for the daily
utilities on the M4 list: opening a session where you are, and later clickable file paths
(`src/main.rs:42`), which need the folder to resolve relative paths.

## Files and areas

- `crates/menel-core/src/signals.rs`, `alacritty.rs`, `alacritty/tests.rs`, `lib.rs`
- `crates/menel-ipc/src/msg.rs`
- `crates/menel-host/src/registry.rs`, `state.rs`, `agents.rs`, `tests/host.rs`
- `crates/menel-cli/src/commands.rs`, `format.rs`
- `crates/menel/src/state.rs`, `palette.rs`, `app.rs`, `gallery.rs`, `workspace.rs`,
  `view/panes.rs`, `view/vm.rs`, `view/tests.rs`
- `crates/menel-workspace/src/tests.rs`
- `docs/guide/alpha.md`, `docs/product/ui.md`, `docs/roadmap.md`

## How to test

- `make ci`. `cargo test --workspace` rebuilds `menel-guest`; `cargo test -p menel-host` alone
  runs the guest tests against an old guest binary (protocol 1) and fails until it is rebuilt.
- `cargo run -p menel -- --gallery /tmp/menel-gallery`: the first panes show a folder in the
  header, the others the session kind.
- Real window (`make run` or `make dev-install`):
  - add the bash line from the guide to `~/.bashrc` in WSL, open a WSL session, `cd` around:
    the header follows;
  - Ctrl+Shift+P → **New session here** opens a WSL session in the same folder;
  - the same with the PowerShell lines in `$PROFILE` and a PowerShell session;
  - a shell without the line keeps showing `wsl` / `native`;
  - `menel-cli ls` shows the `CWD` column; `menel-cli watch` prints `session_cwd` on a `cd`.

## Notes and follow-ups

- Work split:
  - The TL wrote the contract first: the `WorkingDir` variants, `SessionInfo::cwd`,
    `HostMsg::SessionCwd`, protocol 2, `PaneView::folder`, and the trivial `SessionCwd` arm in
    the UI state.
  - Three Sonnet implementers then worked in parallel: A on the core scanner and engine, B on
    the host and `menel-cli`, C on the app (folder display, header, palette, gallery).
  - During the wave the TL changed one rule: the host no longer seeds `cwd` with the spawn's
    folder (it would go stale in shells that never report). B and C were told mid-task.
  - Every task passed review on the first round. The TL added the `C:` → `C:/` case to A's
    parser.
  - B saw its files turn CRLF after edits and `cargo fmt` from Windows tools and converted
    them back to LF; the TL checked every changed file with `file`.
- Shells do not report their folder by default (except fish), so the feature needs the line
  from the guide. Having MENEL inject it (bash `--rcfile`, a PowerShell prompt wrapper) changes
  how shells start and needs an ADR of its own; a `/proc/<pid>/cwd` fallback in `menel-guest`
  is the other option for WSL.
- A folder reported over `ssh` belongs to the remote machine; MENEL treats it as local.
- `display_folder` folds any `/home/<user>` into `~`: the app does not know the Linux user.
- Not tried in a real window yet: the owner's smoke run covers it.
