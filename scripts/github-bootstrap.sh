#!/usr/bin/env bash
# Create MENEL's GitHub milestones (M0–M8) and labels. Safe to run more than once:
# existing milestones are skipped and existing labels are updated.
#
#   scripts/github-bootstrap.sh [owner/repo]
#
# Without an argument it uses the repository of the current directory's `origin` remote.
# Requires the GitHub CLI (`gh`) authenticated with write access to the repository.
set -euo pipefail

repo=${1:-$(gh repo view --json nameWithOwner --jq .nameWithOwner)}
echo "Repository: $repo"

milestones=(
  "M0 — Foundations|Workspace, CI on three OSes, base ADRs and benchmark methodology."
  "M1 — Measurement tools|menel-bench, menel-sample, menel-latency, scenario harness and inventory. Running the baseline is optional."
  "M2 — Transport spikes|ConPTY spike and menel-guest WSL2 path; ADR-0002 and ADR-0005 v1 (session and agent model)."
  "M3 — Headless core and session host|menel-core, persistent menel-host, session protocol, per-session metrics, agent detection v0."
  "M4 — Internal alpha|UI with MENEL identity, sessions/agents panel, menel.toml workspaces; ADR-0004; daily use."
  "M5 — Multi-agent workflows|Parallel agents with per-agent worktrees, attention queue, agent templates, resource budgets and priorities."
  "M6 — Public beta (MVP)|Installer, documentation and public repository."
  "M7 — Native Linux|Full support on any Linux distribution (X11 and Wayland)."
  "M8 — macOS|Full support on macOS."
)

existing=$(gh api "repos/$repo/milestones?state=all&per_page=100" --jq '.[].title')
for item in "${milestones[@]}"; do
  title=${item%%|*}
  description=${item#*|}
  if grep -Fxq "$title" <<<"$existing"; then
    echo "  milestone exists: $title"
  else
    gh api "repos/$repo/milestones" -f title="$title" -f description="$description" >/dev/null
    echo "  milestone created: $title"
  fi
done

labels=(
  "area:pty|1B2230|PTY layer (ConPTY, openpty)"
  "area:proc|1B2230|Process control and metrics"
  "area:ipc|1B2230|Host/client transport and session protocol"
  "area:core|1B2230|TerminalEngine and VT state"
  "area:host|1B2230|Session host"
  "area:guest|1B2230|WSL2 guest component"
  "area:bench|1B2230|Benchmarks and fixtures"
  "area:ui|1B2230|Desktop application"
  "area:ci|1B2230|CI, tooling and release"
  "platform:windows|64C7D8|Windows-specific"
  "platform:wsl2|64C7D8|WSL2-specific"
  "platform:linux|64C7D8|Linux-specific"
  "platform:macos|64C7D8|macOS-specific"
  "type:adr|929DAC|Architecture decision"
  "type:spike|929DAC|Time-boxed investigation"
  "type:bug|D73A4A|Something is broken"
  "type:feature|929DAC|New capability"
  "type:docs|929DAC|Documentation"
)

for item in "${labels[@]}"; do
  IFS='|' read -r name color description <<<"$item"
  gh label create "$name" --repo "$repo" --color "$color" --description "$description" --force >/dev/null
  echo "  label ready: $name"
done

echo "Done."
