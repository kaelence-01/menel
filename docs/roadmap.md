# Roadmap

MENEL is an agent-native terminal: workspaces, parallel agents and resource control, on an
efficient core. See the [product vision](product/vision.md).

Each milestone ends with a gate, and the next one does not start until its exit criteria are met.
Dates are estimates for one part-time developer plus agents, and are recalculated at every gate.

| Milestone | Goal | Window | Exit gate |
| --- | --- | --- | --- |
| **M0 — Foundations** ✅ | Workspace, CI on three OSes, base ADRs, methodology | Nov 2026 | Done |
| **M1 — Measurement tools** ✅ | `menel-bench`, `menel-sample`, `menel-latency`, harness, inventory | Nov 2026 | Done (running the baseline is optional, see below) |
| **M2 — Transport spikes** | ConPTY spike + `menel-guest` WSL2 path; validate the stack | Dec 2026 | ConPTY acceptance tests green; ADR-0002; ADR-0005 v1 (session and agent model) |
| **M3 — Headless core and session host** | Core, persistent session host, protocol, per-session metrics, agent detection v0 | Jan – Feb 2027 | 4 sessions with real agents for 1 h, no loss or leaks; reconnection; agent status visible through `menel-cli` |
| **M4 — Internal alpha** | A terminal that works for real daily use: UI with MENEL identity, sessions panel, `menel.toml` workspaces, background sessions not rendered, everyday utilities easy to reach | Mar – Apr 2027 | 2 weeks as the owner's main terminal with nothing blocking; a workspace restores in one command |
| **M5 — Multi-agent workflows** | Agent detection calibrated with real agents, parallel agents with per-agent git worktrees, attention queue and notifications, agent templates, resource budgets and priorities | Apr – May 2027 | Detection calibrated with real agents; daily use with parallel agents launched from a workspace; budgets enforced; attention events reliable |
| **M6 — Public beta (MVP)** | Installer, docs, public repository | Jun 2027 | MVP success criteria met |
| **M7 — Native Linux** | Full support on any distribution (X11, Wayland) | After MVP | Agent workflows working on Linux |
| **M8 — macOS** | Full support on macOS | After M7 | Agent workflows working on macOS |

## Optional track — resource benchmarks

The measurement tools from M1 compare MENEL with other terminals on equal loads: CPU, memory, I/O
and input latency per session. Running them is **optional** and never blocks a milestone.

- **Baseline of existing terminals:** Windows Terminal and VS Code, following
  [`docs/benchmarks/m1-measurement-plan.md`](benchmarks/m1-measurement-plan.md). Run it whenever
  there is time. Useful before resource-related decisions and before publishing comparisons.
- **MENEL against the baseline:** from M4 on, the same scenarios run on MENEL to guide
  optimisation work and published benchmarks (M6).
- Already measured: the latency probe floor (~11 ms p50 at 144 Hz) and Suite C. `/mnt/c` is
  ~200–1000× slower than the Linux filesystem for git, search and file enumeration.

## Track — visual polish

The rest of the visual redesign (ADR-0019, ADR-0020) is planned in phases V0–V8 in the
[visual roadmap](product/visual-roadmap.md). V0–V6 run alongside M4 and never block its gate;
V7 (keyboard and accessibility) and V8 (refinement) finish before M6.

## M0 checklist

- [x] Cargo workspace with the planned crates
- [x] CI on Windows, Linux and macOS; portability check
- [x] ADR-0001, ADR-0003, ADR-0006 accepted; ADR-0005 v0 drafted
- [x] Benchmark methodology v0.2: unified scenarios B0–B8 and process attribution
- [x] ADR-0000 license accepted (Apache-2.0)
- [x] GitHub repository, milestones and labels (`scripts/github-bootstrap.sh`)
- [ ] Name, domain and trademark check before the repository goes public (needed by M6)
- [x] Reference machine version inventory (`bench/inventory/`)

## M1 checklist

- [x] Deterministic fixtures (`plain`, `ansi`, `tui`, `burst`) with pacing
- [x] `menel-sample` process sampler with attribution categories (Windows and Linux)
- [x] Suite C filesystem benchmark (B5), measured on the reference machine
- [x] `menel-latency` input latency probe; self-test floor measured
- [x] B0–B8 scenario harness (Windows sampler + Linux sampler inside WSL)
- [x] Version inventory scripts (Windows and WSL)
- [ ] *(Optional track)* Baseline of Windows Terminal and VS Code, and its report

## M2 checklist

- [x] Wave 1: ConPTY spike (`menel-pty` Windows backend, `JobObject` in `menel-proc`): 10/10 acceptance tests, ~235k lines/s with 0 gaps
- [x] Wave 1: `menel-guest` spike (native Linux PTY, `/proc` metrics, framed TCP): 10/10, ~1.2M lines/s, 0 gaps
- [x] ADR-0002 accepted: `menel-guest` first for WSL, ConPTY for Windows and as WSL fallback
- [x] ADR-0005 v1 proposed: session and agent model
- [x] Gate review with the owner

## M3 checklist

- [x] `menel-ipc` protocol v1 (postcard frames), same-user local transport (ADR-0007)
- [x] `UnixPty` and cross-platform process snapshots/metrics in `menel-pty` / `menel-proc`
- [x] `menel-core`: `AlacrittyEngine`, screen snapshots for reattach, terminal query replies, BEL/OSC 9/777 scanner
- [x] `menel-host`: persistent host, output ring with seq, attach by replay or snapshot, persistence, slow-client protection
- [x] `menel-guest` over `wsl.exe` stdio (~1.06M lines/s, 0 gaps; ADR-0002 Decision 3 confirmed)
- [x] `menel-agent` detection v0 wired into the host: agent states and attention queue
- [x] `menel-cli`: ls, spawn, attach, dump, send, kill, forget, agents, attention, ack, notify, watch, shutdown
- [x] Gate: 60-minute soak, 4 synthetic agents (2 Windows + 2 WSL): 28/28 checks, 281 prompts detected and answered, 64 reconnections without gaps, host memory plateau ~200 MB
- [ ] Calibrate detection with real agents (claude, codex, qwen, opencode) — moved to M5

## M4 checklist

- [x] ADR-0004 accepted: `winit` + `wgpu` + `glyphon`, our own thin UI layer, render on demand, only visible sessions streamed
- [x] Wave 1: `menel-core` renderable grid (`GridSnapshot`, MENEL theme, scroll, modes, dirty); `menel-render` (wgpu + glyphon, on-screen and off-screen); `menel-client` (shared connection and host autostart)
- [x] Wave 2: `menel` app (window, focus and grid layouts, keyboard and paste, sidebar, attention queue, resources); `menel-workspace` (`menel.toml`) with `menel-cli up/down/status`; host follow-ups (`SessionRemoved`, guest path in the distro, smaller ring)
- [x] Wave 3: workspace from the UI (`menel --workspace`), `menel --selftest`, `make dev-install`, mouse selection and mouse reports; Windows smoke run by the owner
- [x] Calibration tooling: opt-in agent traces in the host, `MENEL_SESSION_ID` in every session, offline replay scored against marks (`menel-cli agents replay|mark`), [calibration guide](guide/calibration.md)
- [x] Alpha polish: copy with scrollback, selection auto-scroll, mouse drag/motion reports, sidebar and attention scrolling, `menel.exe` console output, `dev-install` requirements check
- [x] Daily-driver wave 1: `config.toml` (font, size, default shell, profiles), zoom, sessions with another shell or in a folder, command palette (Ctrl+Shift+P)
- [x] Daily-driver wave 2: rename sessions (UI, host, `menel-cli rename`), scrollback search (Ctrl+Shift+F), remembered zoom
- [x] Daily-driver wave 3: clickable links (URLs and OSC 8), clipboard from programs (OSC 52, copy only), visual bell with a mark on background sessions, confirmation before a multi-line paste
- [x] UI design system (ADR-0009): bundled fonts, tokens, components, vector icons and window icon, UI gallery
- [x] UI restyle: every screen built from the design system (the approved canvas)
- [x] Quiet surfaces (ADR-0019): neutral palette, fewer borders, discreet focus; Settings errors under their field, sentence-case titles
- [x] Title bar (ADR-0020): dark native caption, tabs and caption buttons in the title bar on Windows and macOS, `[window] title_bar = "native"` as the way back
- [x] Session folder: OSC 7 / OSC 9;9 tracked by the host (protocol 2), shown in the pane header, **New session here**, `menel-cli ls`/`watch`; shell lines in the alpha guide
- [x] Folder picker (ADR-0025): browse Windows and WSL folders instead of typing paths; the sessions of a workspace are cards in the form, with the folder each one opens in
- [x] Releases: `make release-prep` → `make promote` → `make release` publishes a tagged GitHub Release with the binaries ([releasing guide](guide/releasing.md))
- [x] In-app updates (ADR-0010): version mark in the header, update dialog, *Check for updates* / *Update MENEL*, `menel-cli update`, sessions kept when the protocol is unchanged
- [x] First public release: v0.1.0
- [ ] Windows setup (ADR-0011): `MENEL-Setup.exe` with every release — per-user install, Start menu, `Path`, WSL guest, uninstall from *Settings → Apps*
- [ ] Terminal usable every day: fix what gets in the way during daily use (rendering, keys, scrollback, copy and paste, resize, sessions), from the owner's notes
- [ ] Everyday utilities easy to reach from the UI, picked from the owner's daily use
- [ ] Gate: 2 weeks as the owner's main terminal with nothing blocking; a workspace restores in one command

Agent detection calibration moved to M5 (2026-11-30): M4 makes MENEL a working terminal first.
Agents still run in it as ordinary programs, and the calibration tooling stays in place.

## M5 checklist

- [ ] Calibrate detection with the owner's traces (templates, prompt hints, windows, CPU as activity) and keep them as regression fixtures ([calibration guide](guide/calibration.md))
- [ ] Agent runs ([ADR-0023](adr/0023-agent-runs.md)):
  - [x] R1 `menel-cli wait`, `spawn --json --env`, the matched `SessionCreated`
  - [x] R2 `menel-cli screen` (`FEATURE_SCREEN`)
  - [x] R3 `ls` CWD falls back to the launch folder
  - [x] R4 `worktree add` from a new branch (`FEATURE_WORKTREE_ADD`)
  - [ ] R5 launch templates (`[agent_template.<name>]`)
  - [ ] R6 `menel-cli run`, the task file and `RunInfo` (`FEATURE_RUNS`), `wait --file`
  - [ ] R7 `worktree remove` with its checks
  - [ ] R8 UI: run branch on rows, run attention
  - [ ] R9 UI: **Launch agent…** and **Remove worktree…**
