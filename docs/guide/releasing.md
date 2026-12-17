# Releasing MENEL

A release is a GitHub Release built from a `vX.Y.Z` tag on `main` ([ADR-0008](../adr/0008-distribution-and-updates.md)).
The tag is the only thing pushed by hand: GitHub Actions builds the binaries and publishes
three assets:

- `MENEL-Setup.exe`, the setup users download and run ([ADR-0011](../adr/0011-windows-setup.md)).
  Its name never changes, so `releases/latest/download/MENEL-Setup.exe` is a permanent link.
- `menel-vX.Y.Z-windows-x64.zip` (`menel.exe`, `menel-host.exe`, `menel-cli.exe`, the Linux
  `menel-guest`, the install [README](install.md) and `SHA256SUMS`), for manual installs and for
  the updater.
- `menel-update.json`, the manifest the in-app updater reads ([ADR-0010](../adr/0010-in-app-updates.md)):
  version, tag, IPC protocol version and the archive's size and SHA-256. Installed copies of MENEL
see the release within 6 hours, or at once with *Check for updates*.

The owner runs every step that commits, merges or pushes. Agents may run `make release-prep`,
which only creates a branch and edits files.

## The four steps

```bash
make release-prep bump=minor        # or ver=vX.Y.Z; optional notes=highlights.md
git add -A && git commit -m "chore: release vX.Y.Z" && make ship
make promote                        # develop → main
make release                        # tag main, wait for the Release workflow
```

1. **`make release-prep`** starts `chore/release-vX.Y.Z` from an up-to-date `develop`, sets the
   workspace version in `Cargo.toml` (and the workspace crates in `Cargo.lock`), and closes the
   devlog: every `unreleased` entry becomes `vX.Y.Z` and `docs/devlog/releases/vX.Y.Z.md` is
   written. Read that card before committing: it becomes the release notes. `notes=file.md` adds
   a highlights section to it.
2. **`make ship`** merges the release branch into `develop` like any other branch. A release
   branch has no devlog entry of its own: its record is the release card, and `make devlog`
   checks that the card is added instead.
3. **`make promote`** opens (or reuses) the `develop → main` PR, waits for CI, asks, merges it
   with a merge commit and leaves you on an up-to-date `main`.
4. **`make release`** checks that `main` is clean and equal to `origin/main`, that the release
   card exists, that the tag is new and that CI passed on that commit; asks; then creates the
   annotated tag, pushes it, waits for the Release workflow and prints the release URL. Go back
   to work with `git switch develop`.

`yes=1` skips the confirmation of `promote` and `release`.

## Manual checks

Some behaviour only the real window shows. Before `make promote`, on Windows 11 with the
release build:

- **Title bar** ([ADR-0020](../adr/0020-integrated-title-bar.md)): hovering maximise opens the
  snap layouts flyout; dragging the free space moves the window, double-click maximises and
  right-click opens the system menu; `Win+Arrow` snaps; the edges and the top row resize; the
  window maximises to the work area (an auto-hide taskbar still shows); dragging between monitors
  of different scale keeps the bar right; close hovers red. Over remote desktop the same holds.
  `[window] title_bar = "native"` brings the dark system bar back after a restart.

## When something fails

| Situation | What to do |
| --- | --- |
| `release-prep` says *uncommitted changes* | commit or discard them; it always starts from a clean `develop` |
| `release` warns about *unreleased entries* | something reached `main` after the card was written; to list it, prepare a newer version instead |
| The tag is pushed but the Release workflow failed | fix the workflow on `main`, then `gh workflow run release.yml -f tag=vX.Y.Z`; it reuses the tag and replaces the archive if the release already exists |
| The build itself is broken at that tag | do not move the tag; fix it and release the next patch version |

Changing `PROTOCOL_VERSION` (`crates/menel-ipc/src/msg.rs`) in a release means the updater
stops the running host, which ends the users' sessions; the dialog warns them. Keep it unchanged
unless the protocol really changed.

The workflow refuses a tag that disagrees with the workspace version, so a tag pushed by hand
without `release-prep` fails early instead of publishing the wrong version.

## Versioning

`0.y.z` while MENEL is pre-1.0: `minor` for a milestone or a visible feature set, `patch` for
fixes. `release-prep` derives the card's `type` from the number, whichever way it was given.
