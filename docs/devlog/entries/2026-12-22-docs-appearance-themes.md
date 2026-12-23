---
date: 2026-12-22
branch: docs/appearance-themes
type: docs
author: Marcos Ramos
agents: claude:orchestrator
pr: pending
version: unreleased
---

# ADR-0024: appearance themes as data

## What changes

- New [ADR-0024](../../adr/0024-appearance-themes.md), status Proposed. It describes how the
  background (*base*) and the *accent* become themes:
  - **Themes as TOML data:** built-in ones in `crates/menel/themes/`, user ones in a `themes/`
    folder next to `config.toml`.
  - **Choice:** made from a new **Settings › Appearance** section and the palette; Settings
    writes it to `[appearance]` in `config.toml`.
  - **Validation:** a pure checker for contrast, surface order and distance from the status
    colours, also available as `menel --check-theme`.
- **Rendering:** view code names roles, and `Canvas` resolves them with the active palette, so
  changes apply live. The status and project colours stay fixed.
- **Phases:** A–F. The first three change no pixel.
- The ADR index lists 0024.

## Why

MENEL reads as navy: every surface leans blue and the accent is cyan. The owner asked for:

- a sober look that is not dull;
- a choice made from the window, without editing a file;
- a way for another agent to propose new options without touching code.

The options were first tried in the MENEL Feature Demo (*Propuesta*, Settings › Appearance).

## Files and areas

- `docs/adr/0024-appearance-themes.md` (new)
- `docs/adr/README.md`

## How to test

Documentation only. The owner runs:

```sh
.claude/skills/devlog/scripts/verify.sh --base main
make ci
```

## Notes and follow-ups

- Open for the owner: the default pair. The proposal is `warm` + `steel`; `slate` + `cyan`
  stays until phase F.
- Once the ADR is accepted, phases A–F are built one branch at a time with agents.
