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

MENEL checks for a new release on its own, 5 seconds after it starts and every 6 hours. The
version you run is shown next to the MENEL wordmark at the top left (`v0.1.0`); when a newer
one exists it reads `v0.1.0 → v0.2.0` with a cyan dot. Click it to see what changes and choose
**Update** or **Later**. The command palette (`Ctrl+Shift+P`) has *Check for updates* and
*Update MENEL*.

The update downloads the new archive, checks it against the release's checksum and replaces
these files, then MENEL restarts by itself. **Your sessions stay open** unless the new version
speaks a different protocol to the session host; then the dialog says beforehand that running
sessions will end. If anything fails, the installed version is left as it was.

From a terminal:

```powershell
menel-cli update --check   # only tell me
menel-cli update           # install it (asks first; --yes skips the question)
```

To turn the automatic check off, add this to `%APPDATA%\menel\config.toml`:

```toml
[updates]
check = false
```

The WSL guest is updated in every distro that already has it. If that step fails, MENEL says so
and the Windows programs are still updated; copy `menel-guest` by hand as in
[First install](#first-install).

## If Windows warns about the download

These programs are not code-signed yet, so SmartScreen may say "Windows protected your PC" or
your browser may hold the download back. Verify the archive against `SHA256SUMS` before trusting
it:

```powershell
Get-FileHash menel.exe -Algorithm SHA256
```

and compare with the matching line of `SHA256SUMS`.
