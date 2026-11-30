# Baseline measurement session plan (optional)

> **Optional track.** This baseline is no longer an M1 gate. Run it whenever there is time: it
> feeds resource comparisons and published benchmarks, and does not block development
> ([roadmap](../roadmap.md)).

Step-by-step guide for the owner to measure Windows Terminal and the VS Code terminal on the
reference machine. It follows the [methodology](methodology.md) and uses the tools in `bench/`.
The result is one folder of raw data that the TL turns into the baseline report. That report is
the reference to compare MENEL against from M4 on.

**Scope:** Warp is out of scope for this baseline. It is not installed on the reference machine,
and Windows Terminal is the main reference. It can be added later with the same
harness (`-Terminal Warp`), for example before a public comparison in M5.

**Total time:** about 3 h, split into three sittings. Each sitting can happen on a different
day, as long as the machine setup (section 1) is the same.

| Sitting | Content | Time |
| --- | --- | --- |
| 0 | Preparation, inventory, latency self-test, Suite C (B5) | ~45 min |
| 1 | Windows Terminal: B0–B4, B7, B8 × 3 repetitions, latency, B6 once | ~75 min |
| 2 | VS Code terminal: same as sitting 1 | ~75 min |

## 1. Fixed machine setup (every sitting)

Record anything that differs in `notes.md` inside the data folder (section 6).

- Plugged in to AC power, same Windows power plan as the inventory records.
- Close every application that is not the terminal under test: editors, browsers, chat apps,
  other terminals, and every other WSL session. The WSL sampler sees every session in the
  distro, and the latency probe aborts if another window takes the foreground.
- Windows **Do not disturb** on, so no notifications steal focus.
- **Cursor blinking off** (the latency probe refuses to measure otherwise):
  - Windows: Settings → Accessibility → Text cursor (or Control Panel → Keyboard → Cursor blink
    rate) → no blinking.
  - VS Code: `"terminal.integrated.cursorBlinking": false`.
  - Windows Terminal follows the Windows setting. Check that the cursor no longer blinks in each
    terminal.
- Same appearance in both terminals: font **JetBrains Mono 12 pt**, dark theme, window
  **maximised on the primary monitor**, unlimited or the largest available scrollback, and no
  background image, acrylic or transparency.
- VS Code: launch it as `code --new-window --disable-extensions` with no folder open, and use only
  the terminal panel, maximised. `Code.exe` also counts the editor; disabling extensions keeps
  that cost small and the same across runs.
- Run the harness from a **classic console**, not from the terminal under test. Press Win+R and
  run `conhost.exe powershell.exe -NoProfile -ExecutionPolicy Bypass`. If the harness ran inside
  Windows Terminal, its own window would be counted as part of `WindowsTerminal.exe`.

In that console, set two shortcuts once per sitting:

```powershell
$Repo = '\\wsl.localhost\Debian\home\mrfahrenheit\kaelence\menel'
function H { & "$Repo\bench\harness\run-scenario.ps1" @args }
```

Always read the plan first with `H … -DryRun`.

## 2. Sitting 0 — preparation (~45 min)

1. **Up-to-date code and binaries.** In WSL, on an up-to-date `develop`:
   ```bash
   cd ~/kaelence/menel && make sync && bash bench/harness/build.sh
   ```
2. **Inventory** (both sides):
   ```powershell
   & "$Repo\bench\inventory\inventory.ps1" -OutDir "$env:LOCALAPPDATA\menel-bench\inventory"
   ```
   ```bash
   bash ~/kaelence/menel/bench/inventory/inventory.sh --out-dir ~/menel-baseline/inventory
   ```
3. **Latency probe floor** (a small window opens; do not touch anything):
   ```powershell
   & "$Repo\target\x86_64-pc-windows-gnu\release\menel-latency.exe" --self-test --iterations 300 --out "$env:LOCALAPPDATA\menel-bench\selftest-1.csv" --summary
   ```
   Repeat it with `selftest-2.csv` and `selftest-3.csv`. Expect a p50 of a few milliseconds. A
   much higher value means something is still loading the machine.
4. **Suite C (B5)**, filesystem cost, with no terminal involved. It takes 15–30 min. Leave the
   machine alone while it runs:
   ```bash
   cd ~/kaelence/menel && bash bench/suite-c/run.sh --out ~/menel-baseline/suite-c.csv
   bash bench/suite-c/run.sh --clean
   ```

## 3. Sittings 1–2 — one terminal per sitting (~75 min each)

Replace `<T>` with `WindowsTerminal` or `VSCode`. Open the terminal under test before
you start and leave it **idle for 2 minutes** (warm-up). The first run after a fresh launch is a
cold start; this plan measures warm runs only.

`-AutoLaunch` only works with Windows Terminal. With VS Code, open the tabs or panes
the harness asks for, paste the command it prints, and press Enter in the harness when the load
is running.

### 3.1 Repetitions 1, 2 and 3

Run this block three times, with `-Repetition 1`, then `2`, then `3`:

| Order | Command | Duration | Operator |
| --- | --- | --- | --- |
| 1 | `H -Terminal <T> -Scenario B0 -Repetition N` | 60 s | Idle prompt, touch nothing |
| 2 | `H -Terminal <T> -Scenario B1 -Repetition N -Latency` | 60 s + latency | Open a second, idle tab first; focus it during the countdown |
| 3 | `H -Terminal <T> -Scenario B2 -Repetition N -Latency` | 60 s + latency | Same as above |
| 4 | `H -Terminal <T> -Scenario B3 -Sessions 2 -Repetition N` | 60 s | 2 tabs running the load |
| 5 | `H -Terminal <T> -Scenario B3 -Sessions 4 -Repetition N` | 60 s | 4 tabs running the load |
| 6 | `H -Terminal <T> -Scenario B4 -Shell WSL -Repetition N` | 60 s | WSL tab |
| 7 | `H -Terminal <T> -Scenario B4 -Shell PowerShell -Repetition N` | 60 s | PowerShell tab |
| 8 | `H -Terminal <T> -Scenario B7 -Repetition N` | 120 s | After the load ends, scroll to the top and back, then search `0000500000` |
| 9 | `H -Terminal <T> -Scenario B8 -Repetition N` | 90 s | Minimise at the first beep, restore at the second |

Close the extra tabs between runs so each scenario starts from a single idle tab. With
Windows Terminal and `-AutoLaunch`, the harness opens its own window. Close it when the run
ends, unless it is B7.

### 3.2 Standalone idle latency (3 times)

Focus an idle tab of the terminal and run `menel-latency` with a 5 s delay, so you can click into
the terminal after pressing Enter:

```powershell
& "$Repo\target\x86_64-pc-windows-gnu\release\menel-latency.exe" --iterations 300 --delay-s 5 --out "$env:LOCALAPPDATA\menel-bench\latency-<T>-idle-N.csv" --summary
```

If it exits with code 5 ("screen not static"), the cursor still blinks. Fix it and repeat.

### 3.3 B6 — real agents (once per terminal)

B6 is exploratory, and real agents cost money and give variable loads, so run it **once** per
terminal, not three times:

1. `H -Terminal <T> -Scenario B6 -Repetition 1`: one agent (e.g. Claude Code) working on the same
   task in a throwaway copy of a repository, for the full 300 s.
2. `H -Terminal <T> -Scenario B6 -Repetition 2`: 3–4 agents in separate tabs (Claude Code, Codex,
   Qwen Code, OpenCode), each on a comparable task.

Use the same prompt and repository in both terminals. Write the agents, models and the
prompt in `notes.md`.

## 4. Known gaps (not measured in M1)

- Startup time to a usable prompt and cold starts.
- GPU cost of the VS Code renderer (only CPU, memory and I/O are
  sampled).
- `vmmemWSL` (the WSL VM's memory) is protected and has no metrics. The WSL side is covered by
  the Linux sampler.

These are recorded as limitations in the report.

## 5. If something goes wrong

| Symptom | What to do |
| --- | --- |
| The latency probe exits 3 (foreground changed) | Something took focus. Close it and repeat that run |
| The latency probe exits 4 (echo not detected) | The focused tab is not at an idle prompt. Repeat |
| A sampler exit code is not 0 in the harness summary | Repeat the run and note it |
| A run was disturbed (click, notification, update) | Repeat it with the same `-Repetition` and delete the disturbed folder |
| The harness says binaries are missing | `bash bench/harness/build.sh` in WSL |

## 6. Handing over the data

When all sittings are done, gather everything in **one folder inside WSL**:

```bash
mkdir -p ~/menel-baseline
cp -r "/mnt/c/Users/$(cmd.exe /c 'echo %USERNAME%' 2>/dev/null | tr -d '\r')/AppData/Local/menel-bench" ~/menel-baseline/windows
```

`~/menel-baseline/` should then contain:

- `windows/results/`: one folder per run
- `windows/inventory/`
- `windows/selftest-*.csv` and `windows/latency-*.csv`
- `inventory/`: the WSL side
- `suite-c.csv`
- `notes.md`: anything unusual, the B6 agents and prompt

Then tell the TL the folder is ready. The data stays outside the repository; only the report
and the derived tables are committed.
