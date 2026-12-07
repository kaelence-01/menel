# Installing MENEL

This archive holds one MENEL build: three Windows programs and one Linux program. They are one
release and must stay together — the host and the guest check each other's protocol version.

| File | Where it goes | What it is |
| --- | --- | --- |
| `menel.exe` | `%LOCALAPPDATA%\menel\bin` | the terminal window |
| `menel-host.exe` | `%LOCALAPPDATA%\menel\bin` | the session host; it keeps your sessions alive after the window closes |
| `menel-cli.exe` | `%LOCALAPPDATA%\menel\bin` | the command-line client |
| `menel-guest` | `~/.local/share/menel/bin/` **inside your WSL distro** | runs WSL sessions |

## First install

In PowerShell, from the folder you unpacked:

```powershell
$bin = "$env:LOCALAPPDATA\menel\bin"
New-Item -ItemType Directory -Force $bin | Out-Null
Copy-Item menel.exe, menel-host.exe, menel-cli.exe $bin -Force
$env:Path += ";$bin"
```

Then put the WSL guest in place, from the same folder:

```powershell
wsl.exe -- sh -c 'mkdir -p ~/.local/share/menel/bin && cp "$(wslpath "'"$PWD"'")/menel-guest" ~/.local/share/menel/bin/ && chmod +x ~/.local/share/menel/bin/menel-guest'
```

To have `menel-cli` on your path in every new terminal, add it to your profile once:

```powershell
Add-Content $PROFILE '$env:Path += ";$env:LOCALAPPDATA\menel\bin"'
```

## Start

```powershell
menel
```

The window opens and starts the host if it is not running. Closing the window does not end your
sessions: open it again and they are still there. `menel-cli ls` lists them.

## Updating

Download the newer archive from the repository's Releases page and unpack it. Then stop the
host — **this ends the running sessions**, because Windows cannot replace a program while it
runs — and repeat the copy steps of [First install](#first-install) from the new folder:

```powershell
menel-cli shutdown
```

`menel-cli --version` prints the installed version.

A `menel-cli update` command that does all of this by itself is planned, not yet available.

## If Windows warns about the download

These programs are not code-signed yet, so SmartScreen may say "Windows protected your PC" or
your browser may hold the download back. Verify the archive against `SHA256SUMS` before trusting
it:

```powershell
Get-FileHash menel.exe -Algorithm SHA256
```

and compare with the matching line of `SHA256SUMS`.
