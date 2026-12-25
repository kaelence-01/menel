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
| `menel-cli spawn --name <n> --parent <id> [--env K=V]... [--json] -- <program>` | Opens a program as a child tab of `<id>`; `--json` prints the new session |
| `menel-cli wait <id>... [--until STATES] [--any] [--timeout S] [--json]` | Waits until the sessions reach a state (`working`, `waiting`, `idle`, `done`, `failed`, `exited`; default `waiting,idle,done,failed`). Exit 4 on timeout, 5 when a session is gone |
| `menel-cli screen <id> [--lines N] [--json]` | Prints a session's screen as plain text, without escape codes; `--lines N` gives the last N rows, scrollback included (up to 2000) |
| `menel-cli worktree add <id> --branch B [--base REF] [--reuse] [--json]` | Adds a Git worktree next to the repository of session `<id>` (`<repo>.worktrees/<branch>`). With `--base` it creates the branch from `REF`. An existing branch or folder is refused unless `--reuse` is given for the branch. Never forces or deletes |

MENEL remembers the files it opened (`--workspace` included) in `ui-state.toml`, up to 20, and
forgets those that are gone.

## Settings

`Ctrl+,` (or **Settings** in the palette) opens a **Settings** tab after the session tabs. It has
no shell of its own: the terminals keep running while it is open, and a click on a session tab or
a sidebar row, or `Ctrl+Tab`, goes back to them with what you typed still there. `×` closes it,
asking first when there are unsaved changes. A segmented control switches between **Workspaces**,
**Updates** and **General**.

### Workspaces

The left column lists the workspaces in the workspaces folder and the files MENEL knows, with
their colour and whether their sessions run. Select one to edit it in the centre; the TOML that
**Save** would write is on the right, read-only.

- **Save open tabs as workspace** asks for a name and turns the running sessions of the focused
  project into a new file in the workspaces folder. Saving adopts them without restarting them.
- **Add or change a session:** each session of the workspace is a card under the workspace's own
  name, colour, root and default shell. The card shows its shell, its folder and where it will
  open. Click it for the rest: Name, Parent, Runs and Environment. **+ Add session** is after the
  last card.
- **Choose folders:** **Browse…** opens the [folder picker](#choose-a-folder). A session browses
  the folders of its own shell, so one workspace can mix Windows and WSL sessions. A Windows root
  works for both, because WSL sees it under `/mnt`. If a shell cannot start in a folder, the card
  says so; Command Prompt, for example, cannot start in a WSL folder.
- **Nest sessions:** drag a card by its handle (six dots) onto another one to make it a child,
  or drop it between cards to place it at that level. The **Parent** select does the same from the
  keyboard, and so do `Alt+→` (nest under the session above) and `Alt+←` (move up a level) with
  the cards focused. `Esc` cancels a drag.
- **Open in pane ↗** opens the file in a new tab running your editor: `[editor] command` in
  `config.toml`, else `$EDITOR`, else `nano` in WSL and `notepad` native. Edit the TOML there by
  hand; the form follows the file on disk.
- **Save** (`Ctrl+S`) writes the file, keeping comments, order and the M5 keys. **Save and start**
  (`Ctrl+Enter`) also starts the declared sessions that are not running. A running session keeps
  its old settings until you restart it; the footer offers **Restart now** or **Restart changed
  (N)**. If the file changed on disk, choose **Reload** or **Overwrite**.

The old **Edit workspace…**, **New workspace…**, **New workspace in folder…**, **Save as
workspace…** and **Add to workspace…** actions, and a project's `⋯`, now open this section.

### General

Font family, font size, default shell, title bar, editor command and the switches *Warn before pasting
several lines*, *Copy on select* and *Check for updates*, with the `config.toml` that **Save**
would write beside the form. Saving writes only the keys that changed and keeps your comments.
Font family, font size, the default shell and the title bar (*Integrated* or *Native*) apply
after a restart; the switches take effect when you save.

### Updates

The version in the brand band opens **Settings › Updates**. The chip in the command line, left of
the host status, says what is available: `v0.2.3 ready`, `v0.3.0 · restarts`, `↓ 61%` or
`Installing…`, `✓ v0.2.3` after a new version starts, or `Update failed`. Click the chip for the
release summary, which sessions keep running or will end, and **Update**, **Later** or
**Details** (or **Update now**, **On close** or **Details** when the release restarts the host).
An *On close* update installs when you close the window. In Settings › Updates you can also
**Check now** and turn the automatic check off.

## Keys

| Keys | Action |
| --- | --- |
| Ctrl+Shift+P | Command palette: every action below, plus sessions with another shell, in a folder or from a profile |
| Ctrl+, | Settings: workspaces, updates and general |
| Ctrl+Shift+T | New tab here (same project and folder as the focused tab) |
| Ctrl+Shift+D | Split the focused pane: a picker asks on which side the new tab opens |
| Ctrl+Shift+W, twice within 3 s | Kill the focused session |
| Ctrl+Tab / Ctrl+Shift+Tab | Next / previous session in the same workspace |
| Ctrl+Shift+G | Cycle the layout presets of the project (Main + stack shows the focused tab's orchestrator and its sub-agents) |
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
stays highlighted. Turn it off with the *Copy on select* switch in Settings › General (or
`copy_on_select = false` under `[selection]` in the config file); Ctrl+Shift+C, Ctrl+Insert and
right click still copy.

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
PSReadLine) receive the paste directly. Turn the question off with *Warn before pasting several
lines* in Settings › General (or `warn_multiline = false` under `[paste]` in the config file).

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

### Choose a folder

**New session in folder…**, **New workspace in folder…** and **Browse…** in Settings open the same
picker. It shows the folders of one system at a time: Windows, or one of your WSL distributions.

| Key | Does |
|---|---|
| Type | Filters the folders, and finds the ones of your projects from anywhere |
| Enter | Opens the selected folder |
| Backspace, with nothing typed | Goes up |
| Ctrl+Enter, or the button | Chooses the folder shown at the bottom |
| Tab | Changes between Windows and WSL |
| Esc | Goes back |

You can also type or paste a whole path; `~` is your home. In WSL, `C:\src` becomes `/mnt/c/src`.
A path that only exists in WSL offers to switch to it. The first time a stopped distribution is
opened, it takes a few seconds to start.

### Session folder

The pane header shows the folder the shell is in (`~/kaelence/menel`), and the palette offers
**New session here** to open another session with the same kind of shell in that folder. MENEL
learns the folder from the shell itself, which reports it at every prompt (OSC 7, or OSC 9;9 on
Windows). Until it reports one, MENEL uses the folder the session was started in when that
path is absolute (`--cwd`, `menel.toml`, **New session here**). A program that never reports,
such as an agent, keeps that folder. Otherwise the header shows the session kind (`wsl`,
`native`). `menel-cli ls` shows the folder too, and `menel-cli watch` prints `session_cwd` when it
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

### WSL distributions

On Windows the `+` next to **Projects** in the sidebar lists the shells of a new session: each WSL
distribution, PowerShell, and PowerShell 7 when it is installed. The list opens on your default
shell, so `+` and Enter opens it; pick another with a click, or Up/Down and Enter (Esc closes). On
Linux and macOS the `+` opens the default shell at once. The command palette has the same
distributions and marks the one Windows uses by default. Docker Desktop's internal distributions
are not listed. A distribution needs `menel-guest` (see [Install and run](#install-and-run));
without it the session fails to start and MENEL says so.

A shell setting of `wsl` opens the distribution Windows marks as default, even if that changes. To
always use one, set `default = "wsl:<distro>"` under `[shell]`.

### The `+` of a project

The `+` of the tab bar and of each project opens a tab in that project with your default shell, set
in Settings › General or under `[shell]`. It keeps the folder of the project's tab when that shell
can open it: `C:\src` becomes `/mnt/c/src` in WSL, but a WSL folder does not exist for PowerShell, so
that tab starts in your home. With no default shell set, it opens the same kind of shell as the
project's tab, as Ctrl+Shift+T always does.

### Command palette

Ctrl+Shift+P opens a list of every action. Type to filter it (all the words you type must appear
in the name), move with Up/Down and run with Enter or a click. Esc or a click outside closes it.
Besides the shortcuts above it has:

- **New session: WSL / PowerShell / PowerShell 7 / Command Prompt** (Windows): a session with
  that shell, whatever the default is. WSL shows as one **New session: WSL \<distro\>** per
  distribution (see [WSL distributions](#wsl-distributions)).
- **New session here**: a session with the focused session's kind of shell (the same WSL
  distribution, or a Windows shell) in its folder. Only there once the shell reports its folder
  (see [Session folder](#session-folder)).
- **Profile: \<name\>**: one per `[[profile]]` in the config file.
- **New session in folder…**: opens the [folder picker](#choose-a-folder) and starts a session in
  the folder you choose, with the shell of the system you chose it in.
- **Reload config**: reads the config file again (font, size, default shell, profiles).
- **Settings**, **Settings: Workspaces**, **Settings: Updates** and **Settings: General**: open
  the Settings tab (see [Settings](#settings)). The old workspace actions (*Edit workspace…*,
  *New workspace…*, *Save as workspace…*) also land there.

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

[updates]
check = true               # look for new releases automatically

[editor]
command = "code --wait"    # Open in pane ↗: program and args (else $EDITOR, then nano/notepad)

[window]
title_bar = "integrated"   # integrated: tabs in the title bar | native: the system's, dark
                           # default integrated on Windows and macOS; applies on next start
```

A mistake in the file never keeps the app from opening: MENEL uses the defaults for what it
cannot read and says why on the status line. Unknown keys are reported and ignored. After editing
it by hand, run **Reload config** from the palette; you can also change the same values in
Settings › General and save there. Settings writes only the keys you changed, through
`toml_edit`, so your comments and the rest of the file stay as they are. The zoom is remembered
between runs in `ui-state.toml`, next to `config.toml`. Ctrl+0 or **Reload config** goes back to
the configured size and forgets the zoom.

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

Closing the MENEL window does not end sessions: the host keeps them and the next window attaches
to them again. They are lost when the host stops (an update, or Windows signing out or
restarting) or when WSL stops (`wsl --shutdown`, its idle shutdown).

Typing into a finished session shows its state on the status line. **Enter** starts it again in
the same tab and pane, with the same program and the folder it was last in; its screen starts
empty. After a host restart, a banner counts the lost sessions and the palette offers
**Restart lost sessions**. Nothing restarts on its own. When it happens, copy the lines around
the time from the log into the report.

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
