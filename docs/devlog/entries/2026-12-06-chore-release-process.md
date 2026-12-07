---
date: 2026-12-06
branch: chore/release-process
type: chore
author: Marcos Ramos Jacome
agents: claude:orchestrator
pr: pending
version: unreleased
---

# Release process: make release-prep, promote and release

## What changes

- **Releasing is now four commands**, the same flow as the owner's other projects, adapted to
  MENEL's rule that nothing is committed on `main` or `develop`:
  `make release-prep bump=…|ver=…` → commit + `make ship` → `make promote` → `make release`.
  The process is written down in `docs/guide/releasing.md`.
- **`make release-prep`** (`scripts/release-prep.sh`) starts `chore/release-vX.Y.Z` from an
  up-to-date `develop`, sets the workspace version in `Cargo.toml`, refreshes only the workspace
  crates in `Cargo.lock` (`cargo update --workspace --offline`) and closes the devlog with
  `close-release.sh`, deriving the card's type (major/minor/patch) from the version number. It
  commits nothing.
- **`make promote`** (`scripts/promote.sh`) opens or reuses the `develop → main` PR, waits for
  CI, asks, merges it with a merge commit and leaves local `main` and `develop` up to date.
- **`make release`** (`scripts/release.sh`) checks that `main` is clean and equal to
  `origin/main`, that the release card exists, that the tag is new and newer than the last one,
  and that CI passed on that commit; warns about entries that would ship without being in the
  card; asks; then pushes an annotated tag, waits for the Release workflow and prints the
  release URL.
- **`make devlog` accepts a release branch**: on `chore/release-v*` it requires the release card
  to be added instead of an entry.
- **Release workflow**: the notes are the devlog card without its front matter, with the entry
  links made absolute (relative ones break on a release page), plus an *Install* section;
  `--verify-tag` refuses to create a missing tag; a rerun on an existing release only replaces
  the archive.
- **The install README shipped in the archive no longer promises `menel-cli update`**, which does
  not exist yet: updating is described by hand (`menel-cli shutdown`, copy the new files).
- `CLAUDE.md` and `.claude/delegar.json`: agents never tag, promote or release.

## Why

The owner wants to publish v0.1.0 as a tagged GitHub Release with the binaries, the way their
other projects do with `make release`. The workflow that builds the archive already existed
(ADR-0008), but getting to a tag was several manual steps, and two of them (the version bump and
closing the devlog) cannot be committed on `main`, so the draco flow could not be copied as is:
here the bookkeeping travels on its own release branch and `make release` only tags.

`release-prep` and `promote` accept a local `develop` that holds earlier promotion merges from
`main`: the current checkout is in that state, and draco's check would have refused it.

## Files and areas

- `scripts/release-prep.sh`, `scripts/promote.sh`, `scripts/release.sh` (new)
- `Makefile` (Release section, `devlog` target, help options)
- `.github/workflows/release.yml` (Publish step)
- `docs/guide/releasing.md` (new), `docs/guide/install.md` (Updating)
- `CLAUDE.md`, `.claude/delegar.json`

## How to test

```bash
make ci
make help        # Release section
```

`release-prep` was run end to end in a throwaway clone with a local bare remote: v0.0.0 → v0.1.0
(minor), branch created, 23 entries marked, card and README index written; a version bump moves
only the 13 workspace crates in `Cargo.lock`. Its guards (no bump, malformed version, dirty tree)
fail as expected. `make release` and `make devlog BRANCH=chore/release-v0.1.0` were checked for
their refusals; the Publish step was run locally against a sample card with a stubbed `gh`. The
tag push, `promote` and the Release workflow itself are only exercised by the real release.

## Notes and follow-ups

- **First release:** after this branch is shipped, `make release-prep ver=v0.1.0`, commit,
  `make ship`, `make promote`, `make release`. This entry ships in v0.1.0.
- This branch starts from the local `develop`, which holds the main merges of PRs #17 and #25;
  its PR brings them into `develop`, which leaves `develop` and `main` aligned.
- `menel-cli update` (ADR-0008 phase 2) is still pending; the archive stays Windows-only (with
  the Linux guest) as ADR-0008 decides.
