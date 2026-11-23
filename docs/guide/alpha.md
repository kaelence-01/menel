# MENEL internal alpha (M4): install and daily use

This is the build the owner uses every day during the M4 gate (two weeks with 3–4 agents). It
targets Windows 11 with WSL2 and is installed from a clone of the repository inside WSL.

## Requirements

Inside WSL, once:

```bash
sudo apt install mingw-w64                       # linker and dlltool for the Windows build
rustup target add x86_64-pc-windows-gnu          # run inside the repo: the pinned toolchain
rustup target add x86_64-apple-darwin            # only for `make check-targets` / `make ci`
```

`make dev-install` checks the first two and says what is missing. Run `rustup` from the
repository so it applies to the toolchain pinned in `rust-toolchain.toml`.

## Install or update

From the repository, inside WSL:

```bash
make dev-install
```

It builds release binaries and installs:

- `menel.exe`, `menel-host.exe` and `menel-cli.exe` into `%LOCALAPPDATA%\menel\bin`;
- `menel-guest` into `~/.local/share/menel/bin/` inside this distro. The host starts it there
  for WSL sessions (ADR-0002).

A running host locks `menel-host.exe`. To update, stop it first with
`menel-cli.exe shutdown`. That ends every session.

Copying the `.exe` files to Windows goes through `/mnt/c` and an antivirus may scan them as
they are written: it can take several minutes. Wait for the `installed:` line.

## Start

- **The app:** run `menel.exe`. Pin it to the taskbar. If no host is running, the app starts one,
  and the host keeps running after the window closes. Closing the window never ends sessions:
  open the app again and they are still there.
- **A workspace:** `menel.exe --workspace <dir>` opens the app and starts the sessions that
  `<dir>/menel.toml` declares. Sessions that are already running are left alone. From a shell,
  `menel-cli.exe up <dir>` does the same without opening a window.
- **Checks:** `menel.exe --selftest` renders off screen and prints the GPU adapter.
  `menel-cli.exe ls` and `menel-cli.exe agents` show what the host sees. `menel.exe` is a
  window application: its text output (`--help`, `--version`, `--selftest`, argument errors)
  appears in the terminal that started it, after the prompt has already returned.

## `menel.toml`

```toml
[workspace]
name = "shop-api"            # sessions appear as shop-api/<name>
root = "."                   # relative to this file

[defaults]
shell = "wsl"                # wsl | wsl:<Distro> | pwsh | powershell | cmd | any program

[[session]]
name  = "agent"
agent = "claude"             # runs `claude` instead of the shell

[[session]]
name    = "tests"
cwd     = "services/api"
command = ["cargo", "watch", "-x", "test"]
env     = { RUST_LOG = "info" }

[[session]]
name  = "pwsh"
shell = "pwsh"
```

Keys planned for M5 (`worktree`, `budget`, `[[service]]`, `[attention]`, `[agent_template.*]`)
are accepted with a warning and ignored. Any other unknown key is an error. In WSL sessions,
Windows paths are converted (`C:\x` becomes `/mnt/c/x`, and `\\wsl.localhost\<Distro>\home\x`
becomes `/home/x`).

| Command | What it does |
| --- | --- |
| `menel-cli up [dir]` | Starts the host if needed and the declared sessions that are not running |
| `menel-cli status [dir]` | Shows declared and undeclared sessions and their states |
| `menel-cli down [dir] [--forget]` | Kills the workspace's sessions; `--forget` also removes them from the host |

## Keys

| Keys | Action |
| --- | --- |
| Ctrl+Shift+T | New shell session |
| Ctrl+Shift+W, twice within 3 s | Kill the focused session |
| Ctrl+Tab / Ctrl+Shift+Tab | Next / previous session |
| Ctrl+Shift+G | Switch between Focus (one session) and Grid (up to four) |
| Ctrl+Shift+B | Show / hide the attention and resources panel |
| Ctrl+Shift+A | Open the oldest attention item |
| Ctrl+Shift+C / Ctrl+Shift+V | Copy the selection (or the visible screen) / paste |
| Right click | Copy the selection, or paste when nothing is selected |
| Shift+PageUp / Shift+PageDown, mouse wheel | Scroll back |
| Shift+drag | Select even when the program uses the mouse |

MENEL never answers an agent for you. The attention panel only takes you to the session that
needs you ("Open") or clears the item ("Dismiss").

## What to note during the gate

Write down anything that gets in the way, for the M4 gate review. In particular:

- agents whose state is wrong or late, such as waiting-for-input not shown or shown when the
  agent is working (detection is calibrated with these notes);
- rendering problems: misaligned wide characters or emoji, missing glyphs, colours;
- keys that do not reach a program, or reach it twice;
- memory and CPU of `menel.exe` and `menel-host.exe` with 3–4 busy agents.

## Known limits of the alpha

- Copying covers the visible screen only, not the scrollback above it.
- Mouse drag and motion are not forwarded to programs (clicks and the wheel are).
- The sidebar and the attention list do not scroll.
- Several MENEL windows on the same session resize it to the last window's size.
- Fonts come from the system. JetBrains Mono is used if installed, otherwise Cascadia Mono or
  Consolas.
