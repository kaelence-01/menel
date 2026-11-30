# Benchmark harness (scenarios B0-B8)

Operator-assisted harness that runs **one scenario x terminal x repetition** reproducibly. It
prints exactly what to type and when, runs two process samplers for the scenario duration and
stores everything, with metadata, in one results folder. Scenario numbering and attribution
categories are defined in [`docs/benchmarks/methodology.md`](../../docs/benchmarks/methodology.md).

Terminals that cannot be scripted (Warp, VS Code) are supported: the operator starts the
sessions and the load; only Windows Terminal can be auto-launched (`-AutoLaunch`).

## Files

| File | Purpose |
| --- | --- |
| `build.sh` | Builds `menel-bench` / `menel-sample` (and `menel-latency` when the crate has it) for Linux and for Windows (`x86_64-pc-windows-gnu`). |
| `scenarios.json` | One object per scenario: isolates, default duration, session counts, fixture command templates, operator steps, latency and manual flags. |
| `run-scenario.ps1` | The runner (Windows PowerShell 5.1 compatible). |

## Prerequisites

1. Build the binaries from WSL: `bash bench/harness/build.sh`.
2. Run the machine inventory first (`bench/inventory/`) so versions of OS, WSL, terminals and
   shells are recorded next to the results.
3. Same machine, power profile, window size, font, theme and background load for every run.
   Close every other WSL session and application: the WSL sampler sees **all** sessions of the
   distro.

## Running

From Windows PowerShell (the script can be run from the `\\wsl.localhost\...` path):

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File <repo>\bench\harness\run-scenario.ps1 `
    -Terminal WindowsTerminal -Scenario B1 -Repetition 1 -AutoLaunch
```

Main parameters (see the script header for all):

| Parameter | Meaning |
| --- | --- |
| `-Terminal WindowsTerminal\|Warp\|VSCode\|Other` | Terminal under test. `Other` requires `-TerminalProcess <exe>`; defaults are `WindowsTerminal.exe`, `warp.exe`, `Code.exe`. |
| `-Scenario B0..B8` | Scenario id. |
| `-Sessions <n>` | Required for B3 (2 or 4: run once per count). |
| `-Shell WSL\|PowerShell` | B4 only: which side this run measures (default WSL). Run B4 twice per terminal. |
| `-DurationS <n>` | Override the default duration from `scenarios.json`. |
| `-Repetition <n>` | Repetition number, used in the folder name. |
| `-AutoLaunch` | Windows Terminal only: opens a new window with one tab per session already running the fixture. |
| `-Latency` | Run `menel-latency` after the load phase (see caveat below). |
| `-DryRun` | Print the plan (paths, commands, steps) and exit; nothing is launched or written. |
| `-Distro`, `-RepoWsl`, `-OutRoot` | WSL distro (default: WSL default), repo path inside WSL, results root (default `%LOCALAPPDATA%\menel-bench\results`). |

Always start with `-DryRun` to read the plan. Without `-AutoLaunch` the harness asks you to start
the sessions and press Enter once the load is running; sampling begins right after.

### Per scenario

| Scenario | Default duration | What the operator does |
| --- | --- | --- |
| B0 | 60 s | Idle session at the prompt. Touch nothing. |
| B1 | 60 s | Run the plain-output fixture (20 000 lines/s, width 120). |
| B2 | 60 s | Run the TUI fixture (60 fps, 40x120; resize the window first). The ANSI-styles variant (`menel-bench ansi ...`) is listed in the steps and should be recorded as a separate series. |
| B3 | 60 s | Run once with `-Sessions 2` and once with `-Sessions 4`; the B1 fixture in every session. |
| B4 | 60 s | Run once with `-Shell WSL` (Linux fixture) and once with `-Shell PowerShell` (Windows `menel-bench.exe`). |
| B5 | - | Not run by this harness: `bash bench/suite-c/run.sh` (filesystem cost, no terminal involved; see `bench/suite-c/README.md`). |
| B6 | 300 s | Manual: 1 agent, then 3-4 agents with comparable tasks. The harness only samples; note agent names and versions. |
| B7 | 120 s | Run 2 000 000 plain lines unthrottled, let it finish, then scroll and search the history until sampling ends. Same routine for every terminal. Unlimited scrollback. |
| B8 | 90 s | Prompts at 1/3 ("MINIMIZE") and 2/3 ("RESTORE") of the duration, with a beep. |

### Repetitions

Run **at least 3 repetitions** of every scenario x terminal (`-Repetition 1..3`) and report the
median and spread, as required by the methodology. Keep cold starts (first run after launching
the terminal) separate from warm runs.

## Output files

Folder: `<OutRoot>\<yyyyMMdd-HHmmss>-<terminal>-<scenario>[-s<sessions>]-r<rep>\`

| File | Contents |
| --- | --- |
| `meta.json` | Scenario, terminal and process, sessions, duration, repetition, distro, UTC start/end, binary paths relative to the repo root, harness version, operator steps, sampler exit codes. No usernames or hostnames. |
| `samples-windows.csv` | Windows sampler: terminal, OpenConsole/conhost (PTY layer), `wsl.exe` and other environment processes, shells and agents on the Windows side. Raw cumulative counters. |
| `samples-wsl.csv` | Linux sampler inside WSL: shells, agents and fixtures inside the VM, which Windows cannot see. |
| `summary-windows.txt`, `summary-wsl.txt` | Per-category summaries printed by each sampler. |
| `events.csv` | B8 only: `t_ms,event` (offset from sampling start). |
| `latency.csv`, `summary-latency.txt` | Only with `-Latency` when `menel-latency.exe` exists. |

Both samplers start together but are separate processes: align them with their own timestamps
(`t_ms` is relative to each sampler's first tick). Never use cumulative CPU time as
instantaneous CPU percentage, and never sum Working Set with Private Bytes.

## Caveats

- **WSL "terminal" category.** Inside WSL the Linux sampler is started with
  `--terminal init --terminal SessionLeader`. Session processes there are named `init`,
  `SessionLeader` and `Relay(N)` and descend from them (on systemd distributions the session
  parent is `SessionLeader`, not `init`). So on the Linux side the `terminal` category means
  **WSL session infrastructure, not the terminal application**; the terminal itself is only
  visible in `samples-windows.csv`. The Linux sampler also sees every other WSL session on the
  distro, so close them before measuring.
- **Latency needs operator focus.** `menel-latency` injects keystrokes into the *foreground
  window*. With `-Latency` the harness runs it after the sampling phase, with the load still
  running, and asks you to focus an **idle** tab or pane of the same terminal window (open it
  beforehand; with one session there is otherwise nothing idle to type into). Do not touch
  anything during the countdown and the run. It is skipped with a warning when the exe is not
  built, and is not offered for B0, B5, B6, B7 and B8.
- Loads are sized to the duration (`rate x (DurationS + 10 s)`, plus a `timeout DurationS+30` safety net on WSL fixtures) and stop on their own; nothing needs killing. With `-AutoLaunch` the tabs close when the fixture ends, except B7, whose tab stays open with a shell so the history remains visible (close it yourself).
- The harness does not reset, disable or tune anything on the machine.
