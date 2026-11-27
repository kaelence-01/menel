# Calibrating agent detection with real agents

Agent detection ([ADR-0005](../adr/0005-agent-session.md)) decides from the outside whether an
agent is working, waiting for you, idle or finished: process trees, output activity, BEL, OSC
9/777 notifications, window titles and, optionally, text on screen. Its windows and hints were
set without real agents. This guide records real sessions, labels what was really happening, and
replays them offline to tune the detector.

The loop:

1. Start the host with tracing on.
2. Run the scenarios below with one agent, labelling each change with `menel-cli agents mark`.
3. Replay the trace: `menel-cli agents replay <file>` scores the detector against your marks.
4. Change templates or windows (`--templates`, `--set`) and replay again until the score is good.
   Good traces become regression fixtures in `crates/menel-agent`.

## Data and privacy

A trace holds, per session: process names and full argument vectors, output chunk sizes, BEL and
notification signals, window titles, input timestamps (not the keys), metrics, and the detector's
conclusions. With text tails on, it also holds the last 256 characters of visible text, a few
times per second.

- Use a **demo repository and fictitious data**. Agents put file contents and your prompts on
  screen and in window titles, and command lines can carry prompts (`claude -p "…"`).
- Traces never leave the machine on their own. Review a trace before sharing it. Raw traces are
  never committed: fixtures are trimmed and anonymised by hand.

## 1. Start a traced host

From the repository inside WSL:

```bash
make run trace=1
```

That stops the running host (ending its sessions), installs the current build and opens the app
with `MENEL_AGENT_TRACE` set to `%LOCALAPPDATA%\menel\traces` and `MENEL_AGENT_TRACE_TEXT=1`
(visible-text tails, needed to find prompt hints). The host the app starts inherits both.

By hand instead, from a PowerShell window you keep open:

```powershell
menel-cli.exe shutdown                     # ends every session of the running host
$env:MENEL_AGENT_TRACE = "$env:LOCALAPPDATA\menel\traces"
$env:MENEL_AGENT_TRACE_TEXT = "1"
menel-cli.exe start-host
menel.exe                                  # the app connects to the traced host
```

The host prints `writing agent traces to …` on start and writes one file per session,
`s<session>-<ms>.jsonl`. A session's file starts at its first process-tree observation, about a
second after it starts. To stop tracing, run `menel-cli.exe shutdown` and start the host without
the variables (`make run` does exactly that).

The marks of section 2 need `MENEL_AGENT_TRACE` in **their own** shell, so they know where to
write. In a PowerShell window, set it as above before the first mark.

## 2. Label what is really happening

```powershell
menel-cli.exe ls                                          # session ids
menel-cli.exe agents mark waiting --session 3 --note "permission prompt"
```

Labels describe the agent at the top of the session, from the moment you type the mark:

| Label | When |
| --- | --- |
| `working` | It is producing output, thinking, or running tools. Mark it when you press Enter on a prompt. |
| `waiting` | It cannot go on without you: a permission prompt, a question, its turn ended, or it just started and shows its prompt. |
| `idle` | It is open and nobody needs to act, but it is not waiting for you (rare in these scenarios). |
| `done` | It exited normally. |
| `failed` | It crashed or was killed. |

Marks go to `marks.jsonl` in the trace directory. Type them as soon as you see the change. The
replay reports how late the detector was against your mark, so a slow mark makes the detector
look early, never wrong.

## 3. Scenarios

Run them in order in one session per agent and platform. Each one says what to type and which
marks to add. `--note` with the scenario number makes the timeline easy to read.

| # | Scenario | What to do | Marks |
| --- | --- | --- | --- |
| S1 | Start | Start the agent in a new session (`agent = "…"` in a workspace, or type its command in a shell session) | `waiting` when its prompt appears |
| S2 | Short turn | Ask something answered in under 10 s ("what does this repo do, one line") | `working` on Enter, `waiting` when the answer ends |
| S3 | Long turn with tools | Ask for a multi-step task over a minute long (read several files and summarise them) | `working` on Enter, `waiting` at the end |
| S4 | Silent thinking | Ask something that makes it think a long time before writing (a tricky design question, high reasoning effort) | `working` on Enter, `waiting` at the end |
| S5 | Permission prompt | Ask it to run a shell command it must ask permission for | `working` on Enter, `waiting` when the prompt shows, `working` after you approve, `waiting` at the end |
| S6 | Question to you | Ask it to ask you a clarifying question before acting | `working`, `waiting` when the question shows, then answer it: `working`, `waiting` |
| S7 | Interrupt | Start a long task and interrupt it (Esc or Ctrl+C) | `working`, `waiting` once it stopped |
| S8 | Left alone | Leave the agent at its prompt for 2 minutes without touching anything | none (the previous `waiting` still holds) |
| S9 | Exit | Exit it normally (`/exit`, Ctrl+D…) | `done` |
| S10 | Killed | In a second session started the same way, start the agent and run `menel-cli.exe kill <id>` | `waiting` at the prompt, then `failed` |

### Agents and platforms

Calibrate first the agents you use every day, and each on the platforms where you run it:

- **Windows session** (`shell = "pwsh"`): the agent runs as a Windows process (`claude.exe`,
  `codex.exe`, `node.exe` with a script, `.cmd` shims).
- **WSL session** (`shell = "wsl"`): the agent runs in Linux and `menel-guest` reports the Linux
  process tree. Also try an agent installed on Windows but started from WSL (`claude.exe` from
  `/mnt/c/…`): its Linux `argv[0]` is `/init`.

Do each agent twice: first **without integrations** (what most users get), then **with** the
integration below. Each round is about 20 minutes.

## 4. Optional integrations

Integrations are optional accelerators (ADR-0005): the agent tells MENEL explicitly that it needs
you, which is a high-confidence hint. The host sets `MENEL_SESSION_ID` in every session, so
`menel-cli notify` knows which session the hook runs in.

WSL does not pass `MENEL_SESSION_ID` to Windows programs on its own. From WSL, pass it
explicitly: `menel-cli.exe notify --session "$MENEL_SESSION_ID" "…"` (with
`%LOCALAPPDATA%\menel\bin` reachable from WSL, or the full `/mnt/c/…/menel-cli.exe` path).

These setups are the starting point of the calibration and are verified during it. Record in the
results what actually happened.

- **Claude Code.** Two options, each to verify:
  - Terminal notifications: `claude config set --global preferredNotifChannel terminal_bell`
    makes it ring BEL when it needs you.
  - Hooks in `~/.claude/settings.json`: a `Notification` hook (permission prompts, long waits)
    and a `Stop` hook (turn ended), both running `menel-cli notify "claude needs you"`.
- **Codex.** `notify = ["menel-cli", "notify"]` in `~/.codex/config.toml` runs the command at
  the end of a turn, with a JSON argument that becomes the notification text. Codex's TUI may
  also emit OSC 9 notifications on its own; record whether it does.
- **Qwen Code, OpenCode.** No integration known yet. Calibrate them without one and note any
  notification setting found.

## 5. Replay and score

```powershell
menel-cli.exe agents replay "$env:LOCALAPPDATA\menel\traces\s3-1764000000000.jsonl"
menel-cli.exe agents replay <file> --set quiet_window_ms=4000 --set hint_grace_ms=1000
menel-cli.exe agents replay <file> --templates my-templates.json --verbose
```

The report shows the inputs the detector saw, each agent's time per state, the timeline merged
with your marks and, with marks, the score: agreement over time, the confusions
(`truth=waiting predicted=idle 1m12s`) and the latency of each mark. With the recorded templates
and windows, it also checks that the replay reproduces what the host concluded live
(`recorded vs replayed: identical`).

`--set` takes the detector windows: `quiet_window_ms`, `idle_window_ms`, `busy_cpu_percent`,
`exit_grace_ms`, `hint_grace_ms`. `--templates` takes a JSON array in the format of
`MENEL_AGENT_TEMPLATES`, which can add `prompt_hints` found in the text tails (`--verbose` shows
the signals and titles that came with each change).

## 6. What to send back

For each agent and platform: the trace file names, the marks file, which integration was on,
and anything the scenarios did not show (a state that never appeared, a prompt that was not a
real question). The orchestrator turns them into template and window changes and regression
fixtures.
