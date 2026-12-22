---
date: 2026-12-22
branch: feature/agent-runs-wait
type: feat
author: Marcos Ramos
agents: claude:orchestrator, claude-sonnet:implementer
pr: pending
version: unreleased
---

# Agent runs ADR and `menel-cli wait` (R1)

## What changes

- **`menel-cli wait ID... [--until STATES] [--any] [--timeout SECS] [--json]`** (ADR-0023 §2,
  slice R1):
  - It follows the host's event feed, without polling.
  - The state is the session's root agent (`working`, `waiting`, `idle`, `done`, `failed`). An
    ended process wins: `done` for code 0, `failed` otherwise, and it also matches `exited`.
  - A state counts once it is reached. A restarted session is followed to its new id.
  - Exit codes: 4 on timeout, 5 when a session is unknown, removed or lost.
  - `--file` comes with run worktrees (R6).
- **`spawn --json`** prints the created session, and **`--env K=V`** can be repeated.
- **`spawn` and `up` take only their own `SessionCreated`**, matched on name, parent and project
  through one shared `spawn_and_wait`. Before, `spawn` took the first one from any client, so
  parallel spawns could swap ids.
- **ADR-0023 accepted** with the owner's decisions. The changes below were first drafted as a
  docs branch and ship here.

- **ADR-0023** (Proposed) designs native agent runs for M5:
  - `menel-cli wait`: event based, with exit codes and a `--file` signal;
  - `menel-cli screen`: plain text from the host's `TerminalEngine`;
  - `worktree add` from a new branch with a base, and `--reuse`;
  - launch templates `[agent_template.<name>]` in `config.toml` and `menel.toml`;
  - `menel-cli run`, which chains these steps, keeps what it created on failure, and is safe to
    retry;
  - `worktree remove`, which refuses uncommitted or unpushed work;
  - the UI for all of this.

  New messages go at the end of the enums behind `FEATURE_SCREEN`, `FEATURE_WORKTREE_ADD` and
  `FEATURE_RUNS`. `PROTOCOL_VERSION` stays 4.
- The ADR records two findings:
  - The WSL `UtilAcceptVsock … accept4 failed 110` error was reproduced. It also happens with
    `cmd.exe`, so it is WSL interop, not MENEL. Retry safety is the answer.
  - `spawn` takes the first `SessionCreated` from any client, so parallel spawns can swap ids.
- The ADR explains why `ls` shows `-` in CWD and decides the fix: the launch folder until the
  first OSC 7.
- The ADR index gets the row, and the roadmap's M5 checklist gets slices R1–R9.

## Why

The owner launches parallel agents through scripts around `menel-cli spawn` (worktree, task
file, launcher, `dump` plus ANSI stripping, a wait loop). M5 makes that native.

## Files and areas

- `crates/menel-cli/src/wait.rs` (new), `commands.rs` (help, dispatch, `spawn`,
  `spawn_and_wait`, `answers`), `client.rs` (`EXIT_TIMEOUT`, `EXIT_GONE`), `workspace.rs` (uses
  the shared `spawn_and_wait`), `lib.rs`, `tests/cli.rs`.
- `docs/adr/0023-agent-runs.md`, `docs/adr/README.md`, `docs/roadmap.md`, `docs/guide/alpha.md`.

## How to test

- `cargo test -p menel-cli`:
  - unit tests for states, `--until`, gone sessions and restart;
  - `wait_for_the_end_of_a_session`, `wait_times_out_wakes_on_kill_and_reports_gone_sessions`,
    `spawn_json_and_env` and `parallel_spawns_get_their_own_ids`.
- By hand: `menel-cli spawn --json --name t -- sh -c "sleep 3; exit 2"`, then `menel-cli wait <id>`
  prints `<id> t failed exit=2`.
- `make ci`.

- Read the ADR. The interop figures come from `menel-cli.exe ls` and `cmd.exe /c ver` run in
  loops from WSL2 (see the ADR's table).

## Notes and follow-ups

- Owner decisions listed in the hand-over: where templates live, the task file location, the
  unpushed rule, and the `ls` CWD fallback.
- R1 is CLI only, with no protocol change.
- R2 (`screen`) and R3 (`ls` launch folder) have partial work in their worktrees, paused at the
  owner's request (2026-12-21). They resume after R1.
- The implementer ran in a MENEL child tab and stopped before writing its report. The
  orchestrator reviewed and finished the slice: an unused import left after moving
  `spawn_and_wait`.
