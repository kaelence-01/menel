# Benchmark methodology (v0.2)

Goal: a reproducible baseline that separates the cost of the terminal from the cost of the
processes it runs. No performance claim is made without these measurements.

> **Optional track.** These benchmarks compare MENEL with other terminals on resources and latency.
> They are run when there is time and never block a milestone ([roadmap](../roadmap.md)).

## Scenarios

This numbering is the single source of truth for scenarios.

| ID | Scenario | Isolates |
| --- | --- | --- |
| B0 | Application open, idle session | Terminal base cost |
| B1 | One session, sustained plain output | Output pipeline |
| B2 | One session, ANSI styles and TUI updates | Parser and renderer |
| B3 | 2 and 4 sessions with identical load | Per-session scalability |
| B4 | Windows shell vs WSL2 shell | Host/environment cost |
| B5 | Same Linux workload in `~/projects` vs `/mnt/c` | Filesystem cost |
| B6 | 1 and 3–4 real agents | Validity in daily work |
| B7 | Long history and scrollback | Buffer and navigation cost |
| B8 | Window minimised / in background, then restored | Background behaviour and recovery |

B0–B5, B7 and B8 use deterministic fixtures from `menel-bench`. B6 is exploratory: model
responses, network and tools make the load variable.

## Process attribution

Every sampled process is assigned to exactly one category:

| Category | Processes |
| --- | --- |
| MENEL / terminal under test | UI process and session host |
| PTY layer | `conhost.exe` / `OpenConsole.exe` created for ConPTY |
| Environment | `wsl.exe`, `wslhost.exe`, `vmmemWSL` |
| Shell | PowerShell, Bash, … |
| Agent and descendants | The agent process and everything it starts |

The PTY layer is reported separately from the terminal: every Windows terminal that uses ConPTY
pays it, including MENEL.

## Rules

- Same machine, Windows/WSL versions, power profile, window size, font, theme and background load.
- Record exact versions of OS, WSL, distributions, terminals, shells, runtimes and agents.
- At least 3 repetitions per scenario; report median and spread. Hundreds of keystrokes per run
  for latency percentiles.
- Separate cold start from warm runs.
- Working Set and Private Bytes are different metrics: never sum or swap them.
- Never use cumulative CPU time as instantaneous CPU percentage.
- Output loss is detected with sequence numbers, not byte counts (ConPTY re-emits VT sequences).
- Do not disable antivirus or system protections.
- Publish unfavourable results and limitations too.

## Input latency

Black-box method, identical for every terminal (`menel-latency`):

1. Inject a key with `SendInput`.
2. Detect the pixel change of the echo with GDI `BitBlt` screen capture (DPI-aware, physical
   pixels).
3. Timestamp with `QueryPerformanceCounter`.

The echo region is calibrated once: type `x`, diff the client area, then press backspace. Each
sample types `x` and backspace at the same cell. Percentiles use the nearest-rank method over
valid samples. Record the monitor refresh rate, which bounds the precision.

Requirements:

- **Cursor blinking disabled** in the terminal and in Windows (keyboard settings, cursor blink
  rate = none). A pre-flight check refuses to measure if the screen is not static, and
  per-sample checks discard unstable samples.
- The terminal shows an idle prompt and nothing else takes the foreground. The probe aborts as
  soon as the foreground window changes, so it never types into another window.
- `menel-latency --self-test` measures the probe's own floor against its own window. Run it
  before each session.

## Tools

| Tool | Purpose |
| --- | --- |
| `menel-bench` | Deterministic loads (`plain`, `ansi`, `tui`, `burst`) with sequence numbers |
| `menel-sample` | Per-process counters with attribution categories. Run the Windows build and the Linux build (inside WSL, rooted at `init` and `SessionLeader`) together: Windows cannot see processes inside the WSL VM |
| `menel-latency` | Input latency probe (Windows) |
| `bench/harness/run-scenario.ps1` | Runs one scenario × terminal × repetition and stores results with metadata |
| `bench/suite-c/run.sh` | B5 filesystem benchmark |
| `bench/inventory/` | Machine and software inventory (no personal data) referenced by every result |

Close other WSL sessions while measuring: the Linux sampler sees every session in the distro.
