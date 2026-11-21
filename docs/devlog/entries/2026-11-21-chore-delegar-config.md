---
date: 2026-11-21
branch: chore/delegar-config
type: chore
author: Marcos Ramos Jacome
agents: claude:orchestrator, opencode:deepseek-v4.1-flash-free (runner)
pr: pending
version: unreleased
---

# Team delegation settings (delegar v2)

## What changes

- `.claude/delegar.json` configures the `delegar` skill in team mode for MENEL:
  - **Branch:** one branch per activity, created with `make start` from `develop`.
  - **Implementers:** Claude Sonnet subagents with medium effort.
  - **Runner:** opencode's free `deepseek-v4.1-flash-free`, with a 30-minute limit per command.
  - **Implementer checks:** light checks scoped to one crate.
  - **Runner checks before closing a wave:** `make fmt-check`, `lint`, `test`, `portability` and
    `check-targets`.
  - **Handover:** the owner's `git commit` followed by `make ship`.
- Git-writing `make` targets are denied to agents.
- The devlog, roadmap, ADR index, `CLAUDE.md`, `README.md`, `.claude/`, `Makefile` and `.github/`
  are reserved for the TL.
- `CLAUDE.md` gets a "Team workflow" section describing the four roles.

## Why

From now on the TL plans, delegates and validates, Sonnet implements, free opencode agents run the
heavy verification, and the owner commits and merges. The repo settings make that split explicit,
so every session delegates the same way.

## Files and areas

- `.claude/delegar.json`
- `CLAUDE.md`

## How to test

- `python3 -m json.tool .claude/delegar.json` parses.
- `make ci` passes.
- End-to-end runner check: an opencode runner prepared with `preparar-runner.sh` ran the five
  closing checks on this branch. All five exited 0 per `resultados.tsv`, and `cerrar.sh` reported
  the working tree unchanged.

## Notes and follow-ups

- Requires `delegar` v2 (team mode), pending its commit and plugin update in the delegar repo.
