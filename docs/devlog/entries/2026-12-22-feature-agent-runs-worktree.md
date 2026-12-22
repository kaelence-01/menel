---
date: 2026-12-22
branch: feature/agent-runs-worktree
type: feat
author: Marcos Ramos
agents: claude:orchestrator, claude-sonnet:implementer
pr: pending
version: unreleased
---

# `menel-cli worktree add` (R4)

## What changes

- **`menel-cli worktree add ID --branch B [--base REF] [--reuse] [--json]`** (ADR-0023 §4, slice
  R4) adds a Git worktree for the repository of session `ID`, at `<repo>.worktrees/<branch>`
  (ADR-0014).
  - **With `--base`:** a branch that does not exist is created from `REF` with
    `git worktree add -b`. `REF` is checked first with `rev-parse --verify`.
  - **An existing branch, local or remote-only:** answered `BranchExists`, unless `--reuse` is
    given. With `--reuse`, its existing worktree is returned, or the branch is checked out in a new
    one.
  - **A taken folder,** even an empty one: answered `PathExists`. The host checks it with
    `git -C <path> rev-parse` before git runs. git 2.43 creates the branch before it finds the
    folder taken, so this order is what avoids an orphan branch.
  - Never `--force`, never delete, reset or overwrite.
  - `--json` prints `{"session","branch","base","path"}`. Failures exit 1 with what to do.
- **Protocol:**
  - `FEATURE_WORKTREE_ADD`, and `ClientMsg::GitWorktreeAdd { session, branch, base, reuse }`
    (index 20). The answer is the existing `GitDone`.
  - `GitErrorKind::BranchExists` and `PathExists { path }`, both appended.
  - `GitSwitch` and `GitWorktree` still report them as `Failed`, because older clients cannot
    decode the new kinds.
  - `PROTOCOL_VERSION` stays 4.
- **App:** the branch switcher has messages for the two new kinds.
- **ADR-0023 §4** now matches what is built: the folder check, remote-only branches, an empty
  folder refused, and `--reuse` returning the branch's worktree wherever it is.

## Why

It is the first step of `menel-cli run`, which needs a worktree on a new branch for each agent.
Today an orchestrator runs `git worktree add -b` itself.

## Files and areas

- `crates/menel-ipc/src/msg.rs`, `crates/menel-ipc/src/msg/git.rs`
- `crates/menel-host/src/registry.rs`
- `crates/menel-host/src/git/{jobs,mod,parse,run}.rs`: `worktree_add`, `check_free`,
  `check_base`, `path_probe_argv`, `worktree_add_new_argv`, `verify_commit_argv`.
- `crates/menel-host/tests/host.rs`: `git_worktree_add_creates_reuses_and_refuses`.
- `crates/menel-cli/src/worktree.rs` (new), `commands.rs`, `lib.rs`, `tests/cli.rs`
- `crates/menel/src/switcher.rs`
- `docs/adr/0023-agent-runs.md`, `docs/guide/alpha.md`, `docs/roadmap.md`

## How to test

The owner runs:

```sh
cargo test -p menel-ipc
cargo test -p menel-host
cargo test -p menel-cli
cargo test -p menel
make ci
```

The git integration tests need `git` installed; they are skipped without it.

## Notes and follow-ups

- The orphan branch was reproduced by the orchestrator with git 2.43 in a scratch repository: the
  folder was taken and git exited 128, but the branch was created.
- The folder check and `worktree add` are two steps: a folder created between them still reaches
  git. `classify_failure` maps that message to `PathExists`.
- The implementer ran in a MENEL child tab (`r4-worktree`) without building or testing. The
  orchestrator added `check_free` and the matching tests.
- `worktree remove` comes in R7.
