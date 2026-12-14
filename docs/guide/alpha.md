# MENEL internal alpha (M4): install and daily use

This is the build the owner uses every day during the M4 gate (two weeks as the main terminal). It
targets Windows 11 with WSL2 and is installed from a clone of the repository inside WSL.

## Requirements

Inside WSL, once:

```bash
sudo apt install mingw-w64                       # linker and dlltool for the Windows build
sudo apt install libssl-dev pkg-config           # OpenSSL for menel-update's native-tls on Linux
rustup target add x86_64-pc-windows-gnu          # run inside the repo: the pinned toolchain
rustup target add x86_64-apple-darwin            # only for `make check-targets` / `make ci`
sudo apt install nsis                            # only for `make setup` (the Windows setup)
```

`make dev-install` checks the first two and says what is missing. Run `rustup` from the
repository so it applies to the toolchain pinned in `rust-toolchain.toml`.

## Install and run

One command, from the repository inside WSL:

```bash
make run              # build, install and open the app
make run trace=1      # the same, recording agent traces (docs/guide/calibration.md)
```

`make run` stops the running host (which ends its sessions, the only way to replace a locked
`menel-host.exe`), installs, and opens the window. `make dev-install` does the same without
stopping anything and without opening the app; it fails with the shutdown command if the host
holds a binary.

What gets installed:

- `menel.exe`, `menel-host.exe` and `menel-cli.exe` into `%LOCALAPPDATA%\menel\bin`;
- `menel-guest` into `~/.local/share/menel/bin/` inside this distro. The host starts it there
  for WSL sessions (ADR-0002).

The copy goes through `/mnt/c`, where an antivirus scans every `.exe` as it is written, so it
takes minutes. The binaries are stripped of symbols first (a third off the size) and only the
ones whose bytes changed are copied; the `installed:` line says how many were kept. A panic in
an installed binary therefore has no function names: debug it with the unstripped build under
`target/x86_64-pc-windows-gnu/release/`.

## Start

- **The app:** `make run`, or `menel.exe` from Windows (pin it to the taskbar). If no host is
  running, the app starts one, and the host keeps running after the window closes. Closing the
  window never ends sessions: open the app again and they are still there.
- **A workspace:** `menel.exe --workspace <dir>` opens the app and starts the sessions that
  `<dir>/menel.toml` declares. Sessions that are already running are left alone. From a shell,
  `menel-cli.exe up <dir>` does the same without opening a window.
- **Checks:** `menel.exe --selftest` renders off screen and prints the GPU adapter.
  `menel-cli.exe ls` and `menel-cli.exe agents` show what the host sees. `menel.exe` is a
  window application: its text output (`--help`, `--version`, `--selftest`, argument errors)
  appears in the terminal that started it, after the prompt has already returned.
- **From PowerShell**, put the binaries on the path first:
  `$env:Path = "$env:LOCALAPPDATA\menel\bin;$env:Path"`.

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

### Session trees and the workspaces folder

A session can be the child of another session of the same file with `parent`. It then opens as a
sub-tab (`↳`) of its parent. A child without its own `shell` or `cwd` uses its parent's.

```toml
[workspace]
name  = "echo"
root  = '\\wsl.localhost\Ubuntu-24.04\home\me\tyt'

[[session]]
name = "tyt"                 # parent: runs in the root

[[session]]
name   = "api"
parent = "tyt"               # child of tyt
cwd    = "api-service"       # relative to the root
```

`up` starts parents before their children. If a parent fails, its children are reported as
`skipped: parent failed`. Order in the file does not matter. An unknown parent or a cycle is an
error.

Workspaces that belong to you rather than to a repository go in the **workspaces folder**,
`%APPDATA%\menel\workspaces\<name>.toml` on Windows (`~/.config/menel/workspaces/` elsewhere).
Commands and the window then find them by name: `menel-cli up echo` works from any folder.

Keys planned for M5 (`worktree`, `budget`, `[[service]]`, `[attention]`, `[agent_template.*]`)
are accepted with a warning and ignored. Any other unknown key is an error. In WSL sessions,
Windows paths are converted (`C:\x` becomes `/mnt/c/x`, and `\\wsl.localhost\<Distro>\home\x`
becomes `/home/x`).

| Command | What it does |
| --- | --- |
| `menel-cli up [dir\|name]` | Starts the host if needed and the declared sessions that are not running, parents first |
| `menel-cli status [dir\|name]` | Shows the declared sessions as a tree, then the undeclared ones, with their states |
| `menel-cli down [dir\|name] [--forget]` | Kills the workspace's sessions, children first; `--forget` also removes them from the host |
| `menel-cli git <id> [--json]` | Shows the Git state (branch, upstream, ahead/behind, changes) of a session's folder |

### Edit a workspace from the window

**Edit workspace…** in the palette (`Ctrl+Shift+P`), or the `⋯` on a project's header in the
sidebar, opens a form over the panes with the project (name, colour, root, default shell) and
its sessions (name, shell, folder, shell/agent/command, environment). **New workspace in
folder…** opens the folder's `menel.toml`, or starts a new one there. **New workspace…** asks
only for a name and starts `<name>.toml` in the workspaces folder. The form checks the file as
you type and shows the first error at the bottom.

- `Ctrl+S` saves. Comments, order and the M5 keys of the file are kept. If the file changed on
  disk meanwhile, choose **Reload** or **Overwrite**.
- `Ctrl+Enter` (**Save and start**) saves and starts the declared sessions that are not running,
  like `--workspace`. Running sessions keep their old settings until you restart them; the form
  says how many.
- `Esc` closes, asking first when there are unsaved changes. The terminals keep running under
  the form, but get no keys or clicks while it is open.

MENEL remembers the files it opened (`--workspace` included) in `ui-state.toml`, up to 20, and
forgets those that are gone.

## Keys

| Keys | Action |
| --- | --- |
| Ctrl+Shift+P | Command palette: every action below, plus sessions with another shell, in a folder or from a profile |
| Ctrl+Shift+T | New tab here (same project and folder as the focused tab) |
| Ctrl+Shift+D | Split the focused pane: a picker asks on which side the new tab opens |
| Ctrl+Shift+W, twice within 3 s | Kill the focused session |
| Ctrl+Tab / Ctrl+Shift+Tab | Next / previous session |
| Ctrl+Shift+G | Cycle the layout presets of the project |
| Alt+arrows / Alt+Shift+arrows | Move the focus to the neighbouring pane / move the focused pane's divider by one step |
| Ctrl+Shift+B | Show / hide the attention and resources panel |
| Ctrl+Shift+A | Open the oldest attention item |
| Ctrl+Shift+C / Ctrl+Shift+V | Copy the selection (or the visible screen) / paste |
| Ctrl+Insert / Shift+Insert | The same copy / paste, for when another program owns Ctrl+Shift+C |
| Select with the mouse | Copies the selection as soon as you release the button (copy on select) |
| Right click | Copy the selection, or paste when nothing is selected |
| Shift+PageUp / Shift+PageDown, mouse wheel | Scroll back |
| Shift+drag | Select even when the program uses the mouse |
| Ctrl+= (or Ctrl++) / Ctrl+- / Ctrl+0, Ctrl+wheel | Zoom the whole window in / out / back to the configured font size |
| Ctrl+Shift+F | Search the scrollback of the focused session |
| Ctrl+Shift+R | Rename the focused session |
| Ctrl+click on a link | Open it in the browser (Ctrl+hover underlines it) |

### Copy on select

Selecting text with the mouse (drag, double-click for a word, triple-click for a line) copies it
when you release the button, and the status line says how many lines were copied. The selection
stays highlighted. Turn it off with `copy_on_select = false` under `[selection]` in the config
file; Ctrl+Shift+C, Ctrl+Insert and right click still copy.

### Links

Hold Ctrl and move the pointer over a link: it is underlined and the pointer becomes a hand.
Ctrl+click opens it with your default browser, even inside programs that use the mouse. MENEL
finds `http://` and `https://` addresses in the output (also when they wrap onto the next row)
and the links programs mark with OSC 8. Only `http` and `https` links open: `file://` and other
schemes could start programs, so MENEL leaves them alone and says so on the status line.

### Clipboard from programs

Programs can copy text to your clipboard with OSC 52 (vim, tmux, Neovim over ssh, some agents),
and the status line says how many lines were copied. They can never read your clipboard.

### Bell

When a program rings the bell, its pane border flashes briefly. If the session is not the
focused one, its row in the sidebar keeps a yellow mark until you open it. A session rings at
most once a second.

### Pasting several lines

Pasting text with line breaks into a program that does not use bracketed paste (a plain shell
prompt, for example) would run each line as a command, so MENEL asks first: **Paste N lines**
(Enter) or **Cancel** (Esc). Shells with bracketed paste (bash 5.1+, zsh, PowerShell 7 with
PSReadLine) receive the paste directly. Turn the question off with `warn_multiline = false`
under `[paste]` in the config file.

### Search

Ctrl+Shift+F opens a search bar at the top right of the focused session. Type to search the whole
scrollback and the screen. Every match is highlighted, and the current one stands out and is
scrolled into view, starting from the newest. Enter or Up goes to the previous (older) match,
Shift+Enter or Down to the next one, and Esc or Ctrl+Shift+F closes the bar. The search ignores
case unless you type an uppercase letter. It keeps up with new output while the bar is open.

### Rename

Ctrl+Shift+R (or **Rename session…** in the palette) asks for a new name with the current one
already typed. The name is kept by the host, so `menel-cli ls` and other windows see it too, and
it survives a reconnection. Names are up to 64 characters, cannot contain `/` and must be unique.
Sessions of a `menel.toml` workspace keep their name, because `menel-cli up`, `down` and `status`
find them by it. From a shell: `menel-cli rename <id> <name>`.

### Session folder

The pane header shows the folder the shell is in (`~/kaelence/menel`), and the palette offers
**New session here** to open another session with the same kind of shell in that folder. MENEL
learns the folder from the shell itself, which reports it at every prompt (OSC 7, or OSC 9;9 on
Windows). Until a shell reports one, the header shows the session kind (`wsl`, `native`) as
before. `menel-cli ls` shows the folder too, and `menel-cli watch` prints `session_cwd` when it
changes.

fish reports the folder on its own. The other shells need one addition to their startup file:

- **bash** (`~/.bashrc`, in WSL or Linux):

  ```bash
  __menel_cwd() { local p=${PWD//\%/%25}; printf '\e]7;file://%s%s\e\\' "$HOSTNAME" "${p// /%20}"; }
  PROMPT_COMMAND="__menel_cwd${PROMPT_COMMAND:+;$PROMPT_COMMAND}"
  ```

- **zsh** (`~/.zshrc`):

  ```zsh
  __menel_cwd() { local p=${PWD//\%/%25}; printf '\e]7;file://%s%s\e\\' "$HOST" "${p// /%20}"; }
  autoload -Uz add-zsh-hook && add-zsh-hook precmd __menel_cwd
  ```

- **PowerShell** (5.1 or 7; at the end of the file `$PROFILE` names, after any prompt theme
  such as oh-my-posh, because it wraps the prompt that is already there):

  ```powershell
  $__menelPrompt = $function:prompt
  function prompt {
    $loc = $executionContext.SessionState.Path.CurrentLocation
    $osc = if ($loc.Provider.Name -eq 'FileSystem') { "$([char]27)]9;9;`"$($loc.ProviderPath)`"$([char]27)\" } else { '' }
    $osc + (& $__menelPrompt)
  }
  ```

- **Command Prompt**: `setx PROMPT "$e]9;9;$P$e\$P$G"` (applies to new windows).

The same lines work in Windows Terminal, which reads the same sequences. A folder reported from
an `ssh` session belongs to the remote machine, but MENEL treats it as local: **New session
here** then opens a local session in a folder that may not exist.

### Command palette

Ctrl+Shift+P opens a list of every action. Type to filter it (all the words you type must appear
in the name), move with Up/Down and run with Enter or a click. Esc or a click outside closes it.
Besides the shortcuts above it has:

- **New session: WSL / PowerShell / PowerShell 7 / Command Prompt** (Windows): a session with
  that shell, whatever the default is.
- **New session here**: a session with the focused session's kind of shell (the same WSL
  distribution, or a Windows shell) in its folder. Only there once the shell reports its folder
  (see [Session folder](#session-folder)).
- **Profile: \<name\>**: one per `[[profile]]` in the config file.
- **New session in folder…**: asks for a folder and opens a session with the default shell
  there. Windows paths work in WSL sessions too (`C:\src` becomes `/mnt/c/src`). `~` is your
  home on either side, and a relative path is taken from your home.
- **Reload config**: reads the config file again (font, size, default shell, profiles).
- **Edit workspace…** and **New workspace in folder…**: see
  [Edit a workspace from the window](#edit-a-workspace-from-the-window).

## Config file

Optional. MENEL works without it. It lives at `%APPDATA%\menel\config.toml` on Windows
(`$XDG_CONFIG_HOME/menel/config.toml` or `~/.config/menel/config.toml` elsewhere), or wherever
`MENEL_CONFIG` points.

```toml
[font]
family = "Cascadia Mono"   # any installed monospace font
size = 15                  # 8 to 32, in logical pixels

[shell]
default = "wsl"            # wsl | wsl:<Distro> | pwsh | powershell | cmd | any program

[[profile]]                # one palette entry each
name = "menel"
shell = "wsl"              # optional: the default shell otherwise
cwd = "~/kaelence/menel"   # optional

[paste]
warn_multiline = true      # ask before pasting several lines without bracketed paste

[selection]
copy_on_select = true      # copy a mouse selection as soon as it is made
```

A mistake in the file never keeps the app from opening: MENEL uses the defaults for what it
cannot read and says why on the status line. Unknown keys are reported and ignored. After editing
it, run **Reload config** from the palette. The zoom is remembered between runs in
`ui-state.toml`, next to `config.toml` (MENEL never rewrites your `config.toml`). Ctrl+0 or
**Reload config** goes back to the configured size and forgets the zoom.

The default shell applies to new sessions from the UI. Workspaces keep their own: the `shell`
of each session in `menel.toml`, or its `[defaults]`.

MENEL never answers an agent for you. The attention panel only takes you to the session that
needs you ("Open") or clears the item ("Dismiss").

## When a session ends by itself

The host records why every session ended in `%LOCALAPPDATA%\menel\logs\host-default.log`
(on Linux, `~/.local/state/menel/logs/`), one timestamped line (UTC) per event: sessions started
and ended with their exit code, kills and shutdowns with the client that asked, and WSL guests
that started or were lost, with what `wsl.exe` printed and its exit status. The file is rotated
to `host-default.log.1` at 1 MB.

What the states mean:

- **Exited N**: the shell or program finished by itself with exit code N.
- **Killed**: someone asked: Ctrl+Shift+W, `menel-cli kill`, or a host shutdown
  (`menel-cli shutdown`, `make run`).
- **Lost**: the host lost the process without seeing it exit. Either the WSL guest died, which
  takes every WSL session with it, or the host itself restarted.

Typing into a finished session shows its state on the status line. When it happens, copy the
lines around the time from the log into the report.

## What to note during the gate

Write down anything that gets in the way, for the M4 gate review. In particular:

- rendering problems: misaligned wide characters or emoji, missing glyphs, colours;
- keys that do not reach a program, or reach it twice;
- utilities you reach for and cannot find, or that take too many steps;
- memory and CPU of `menel.exe` and `menel-host.exe` with several busy sessions;
- agents whose state is wrong or late (not part of the M4 gate: these notes feed the M5
  calibration).

## Known limits of the alpha

- Several MENEL windows on the same session resize it to the last window's size.
- Fonts come from the system. Without `font.family` in the config file, JetBrains Mono is used
  if installed, otherwise Cascadia Mono or Consolas.
- Search is plain text (no regular expressions) and does not match combining accents typed
  as a separate mark.
- The zoom is saved when the window closes; if the app crashes, the last change is lost.
- File paths in the output (`src/main.rs:42`) are not clickable yet; only `http` and `https`
  links are.
- A program in a session that is not on screen cannot copy to the clipboard (OSC 52): MENEL
  only reads the output of the sessions it shows.
