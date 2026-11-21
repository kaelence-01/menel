# Benchmark methodology (v0.2)

Goal: a reproducible baseline that separates the cost of the terminal from the cost of the
processes it runs. No performance claim is made without these measurements.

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

Black-box method, identical for every terminal: inject a key with `SendInput`, detect the pixel
change with Windows Graphics Capture, timestamp with `QueryPerformanceCounter`. Record monitor
refresh rate and capture resolution, which bound the precision.
