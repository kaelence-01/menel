# CLAUDE.md

Guide for agents working on MENEL. Code, comments and repository docs are in English.

## Product direction

MENEL is an agent-native terminal: workspaces, parallel agents, agent status and per-session
resource control on an efficient core. Read [docs/product/vision.md](docs/product/vision.md) before
designing features. Resource benchmarks (`bench/`) are an optional track and never block a
milestone.

## Architecture rules

- **Portable by design, Windows first** ([ADR-006](docs/adr/0006-cross-platform.md)). OS-specific
  code (`cfg(windows)`, `cfg(unix)`, `cfg(target_os = …)`, target-specific dependencies) lives
  only in `menel-pty`, `menel-proc`, `menel-ipc`, `menel-bench` and `menel-guest`.
  `make portability` must pass. Every new dependency must support Windows, Linux and macOS.
- `menel-core` exposes `TerminalEngine`; no other crate depends on `alacritty_terminal`
  directly ([ADR-003](docs/adr/0003-vt-parser.md)).
- The session host is a separate process from the UI. Never block the UI thread with I/O.
- Under pressure drop render frames, never output bytes. Output chunks carry sequence numbers.
- Decisions that change architecture need an ADR in `docs/adr/` before the code.
- UI work follows the design system ([ADR-0009](docs/adr/0009-ui-design-system.md),
  [docs/product/ui.md](docs/product/ui.md)). View code uses the tokens in `view/theme.rs` and the
  components in `view/ui/`; a test rejects raw colours and sizes. Check changes with
  `make gallery-diff` (before/after against `develop` in `target/gallery-diff/index.html`).

## Comments

Comment only what the code cannot say: why, invariants, units and edge cases, `// SAFETY:` on
`unsafe`, and non-obvious public behaviour. Don't add line-by-line narration, and don't document
items whose name and type already say it all. This applies to new and changed code; existing
comments stay as they are. Full rule: the `comments` skill
([.claude/skills/comments/SKILL.md](.claude/skills/comments/SKILL.md)).

## Quality gate

`make ci` must pass before a change is considered done: format, clippy with `-D warnings`,
tests, portability check and cross-target checks (Windows, Linux, macOS).

## Branches

```
main ── develop ── feature/<topic>   (PR → develop, never to main)
```

- All work starts from an up-to-date `develop` on `feature/*`, `fix/*`, `docs/*` or `chore/*`
  (`make start name=<topic> type=…`) and reaches `develop` through a PR with a merge commit.
- Never commit work directly on `main` or `develop`.
- **The project owner makes every commit, push, merge and tag** (`make ship`, `make promote`,
  `make release`). Agents leave the changes and the devlog entry ready in the working tree and
  never run `git commit`, `git push`, `git tag`, `make push`/`pr`/`merge`/`ship`/`promote`/`release`
  or `gh` commands that write.
- Releases follow [docs/guide/releasing.md](docs/guide/releasing.md). A `chore/release-vX.Y.Z`
  branch from `make release-prep` carries its release card instead of a devlog entry.
- Agents hand work over with `make ci` passing and the devlog entry written. `make check`
  (= `make ci` + devlog entry against `develop`) only passes once the entry is committed, so it
  runs inside `make ship` after the owner commits.

## Team workflow

Work is delegated with the `delegar` skill (team mode, settings in `.claude/delegar.json`):

- **TL (Claude):** strategy, detailed tasks, review and validation; writes the devlog and the
  files listed in `archivos_orquestador`.
- **Implementers (Claude Sonnet, medium effort):** write the code of their task only, in the same
  branch, with no overlapping files; run light checks on their own crate.
- **Runners (opencode free models):** run `make` verification and builds, and diagnose failures
  without editing code.
- **Owner:** approves the plan and the branch; commits and runs `make ship`.

## Change log (mandatory)

Every change on a branch needs its entry in the devlog (`docs/devlog/`, settings in
`.devlog.conf`). Follow the `devlog` skill before committing or opening a PR: a change without an
entry is not finished. Check it with
`.claude/skills/devlog/scripts/verify.sh --base main`.

With several agents, only the orchestrator writes the entry; subagents return a `DEVLOG
CONTRIBUTION` block in their report (`agent:`, `what:`, `why:`, `files:`, `test:`, `follow-up:`)
and the orchestrator consolidates it.
