---
date: 2026-12-06
branch: feature/self-update
type: feat
author: Marcos Ramos Jacome
agents: claude:orchestrator, claude-sonnet:T1, claude-sonnet:T2, claude-sonnet:T3, claude-sonnet:T4
pr: pending
version: unreleased
---

# In-app updates: version mark, update dialog and menel-cli update (ADR-0010)

## What changes

- **The window shows the installed version** right after the MENEL wordmark (`v0.1.0`, dim).
  When a newer release exists it reads `v0.1.0 → v0.2.0` with a cyan dot; nothing opens by
  itself. A click opens a small dialog (versions, what happens to the sessions, *Release notes*,
  **Update / Later**; Enter and Escape work). While installing, the mark shows the progress; a
  failure reads *Update failed* and the dialog offers **Retry**. When done, MENEL relaunches
  itself with the same arguments.
- **MENEL checks on its own**, on a background thread 5 s after start and every 6 hours. The
  palette has *Check for updates* and *Update MENEL*. `[updates] check = false` in
  `config.toml` turns the automatic check off; the mark stays.
- **Sessions survive an update** when the new release speaks the same IPC protocol: the running
  host keeps serving from its renamed file and moves to the new binary on its next start. When
  the protocol changes, the dialog says beforehand that sessions will end, and the host is
  stopped before the swap.
- **New crate `menel-update`**, portable and with no OS-specific code: reads
  `releases/latest/download/menel-update.json` (no token, no API rate limit; 404 = no release),
  downloads with progress, verifies size and SHA-256 against the manifest, extracts, swaps the
  binaries by rename-then-copy with rollback (Windows lets a running `.exe` be renamed, not
  overwritten), deletes `.old` leftovers on the next start, installs the guest into every WSL
  distro that has it, and refuses to touch a folder that is not a full install (a development
  build is never updated). HTTPS through `ureq` + `native-tls` with the OS certificate store.
- **`menel-cli update [--check] [--yes] [--json]`**: the same flow from a terminal, asking
  first and warning when sessions will end.
- **The release workflow publishes `menel-update.json`** (version, tag, protocol, archive size
  and SHA-256) next to the zip; CI installs `libssl-dev`/`pkg-config` on Linux.
- **ADR-0010 (proposed)**; ADR-0008 is marked accepted with its update points superseded.
  `install.md` (Updating), `releasing.md` (manifest, protocol warning), `alpha.md` (OpenSSL
  requirement), `ui.md` (version mark), roadmap.

## Why

The owner wants installed copies of MENEL to see new versions and install them from the window,
and to see the running version without a settings screen, before v0.1.0 ships: a v0.1.0 without
the updater would leave its users updating by hand once. The repository is now public, so the
token ADR-0008 planned is gone, and renaming running binaries lets most updates keep the
sessions that ADR-0008 accepted to lose.

The HTTP stack was chosen by trying it on this machine: `rustls` with `ring` or `aws-lc-rs`
works on Windows, but their C build scripts break `cargo check` for macOS from Linux, which
`make ci` runs. `native-tls` passes every target, uses the OS certificate store (corporate TLS
inspection keeps working), and makes the Windows binary smaller; its cost is OpenSSL headers on
Linux development machines.

## Files and areas

- `crates/menel-update/` (new): `version`, `manifest`, `http`, `install`, `guest`, `host`
- `crates/menel/src/view/`: `vm.rs` (`UpdateView`, `UpdateState`, `Hit::Update*`), `mod.rs`
  (version mark), `update.rs` (new, dialog), `theme.rs` (`size::DIALOG_W`), tests; `gallery.rs`
  (`window-update.png`)
- `crates/menel/src/`: `update.rs` (new, `Updater` model), `app.rs` (threads, events, keys,
  relaunch), `config.rs` (`[updates] check`), `palette.rs`, `state.rs`, `main.rs`, `Cargo.toml`
- `crates/menel-cli/`: `src/update.rs` (new), `commands.rs`, `lib.rs`, `Cargo.toml`
- `.github/workflows/release.yml`, `.github/workflows/ci.yml`, `Cargo.lock`
- `docs/adr/0010-in-app-updates.md` (new), `docs/adr/0008-…`, `docs/adr/README.md`,
  `docs/guide/{install,releasing,alpha}.md`, `docs/product/ui.md`, `docs/roadmap.md`

## How to test

```bash
sudo apt-get install -y libssl-dev pkg-config   # once, for native-tls on Linux
make ci
cargo test -p menel-update -- --ignored         # real check() against GitHub
menel --gallery <dir>                           # window-update.png shows the mark and dialog
```

Run in this branch: the `menel-update` (26 + the network test), `menel` (286) and `menel-cli`
(19 + 11 integration) test suites, compiled for `x86_64-pc-windows-gnu` and executed on Windows
through WSL interop, all pass; clippy `-D warnings` passes for Windows and macOS; the
portability check passes; the gallery was rendered on the Windows GPU. The update manifest step
of the workflow was run locally against a sample archive. An end-to-end update needs two
published releases, so the first real one is v0.1.0 → the next version.

## Notes and follow-ups

- Delegated with the team workflow: four Claude Sonnet (medium) implementers in two waves. T1
  (`menel-update`) needed one round (validate the manifest's asset name before joining it to a
  path); T2 (view) was blocked by two test fixtures outside its file list, a gap in the task,
  fixed by the TL; T3 (app wiring) and T4 (CLI) passed first time; the TL realigned one help line.
- A host that kept running through an update serves the previous version until it restarts; the
  dialog says so.
- Changing `PROTOCOL_VERSION` in a release ends the users' sessions on update (`releasing.md`).
- Downloads are still unsigned: integrity is HTTPS plus the manifest checksum (M6: signing).
