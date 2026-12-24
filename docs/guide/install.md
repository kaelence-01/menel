# Installing MENEL

MENEL runs on 64-bit Windows 10 or 11. WSL is optional: Windows sessions work without it, and
WSL sessions need it.

## With the setup (recommended)

1. Download **`MENEL-Setup.exe`**: it always points to the newest release,
   <https://github.com/kaelence-01/menel/releases/latest/download/MENEL-Setup.exe>.
2. Run it and click **Install**. It needs no administrator rights. If Windows says "Windows
   protected your PC", see [If Windows warns](#if-windows-warns-about-the-download).
3. On the last page, leave **Launch MENEL** ticked, and tick the desktop shortcut if you want
   one.

The setup does everything the manual steps below do:

- puts `menel.exe`, `menel-host.exe` and `menel-cli.exe` in `%LOCALAPPDATA%\menel\bin`;
- keeps a copy of `menel-guest` in the same folder and installs it into every WSL distro
  (Docker Desktop's own are skipped); a distro you add later gets it on its first WSL session;
- adds MENEL to the Start menu and `menel-cli` to your `Path`;
- registers MENEL under *Settings → Apps*.

If WSL is missing, the setup still finishes and says so. Install WSL and run the setup again to
get WSL sessions. Running the setup over an existing install upgrades it; if MENEL is running,
it asks first, because open sessions end.

### Uninstalling

*Settings → Apps → MENEL → Uninstall*. This removes the programs, the shortcuts and the `Path`
entry, and ends open sessions. It keeps your settings (`%APPDATA%\menel\config.toml`) and your
list of sessions (`%LOCALAPPDATA%\menel\state.json`), and the host log in
`%LOCALAPPDATA%\menel\logs`. It also leaves `menel-guest` inside WSL;
delete `~/.local/share/menel/bin` there to remove it.

## From the zip (manual)

The release also has `menel-vX.Y.Z-windows-x64.zip`, with the same programs. They are one
release and must stay together — the host and the guest check each other's protocol version.

| File | Where it goes | What it is |
| --- | --- | --- |
| `menel.exe` | `%LOCALAPPDATA%\menel\bin` | the terminal window |
| `menel-host.exe` | `%LOCALAPPDATA%\menel\bin` | the session host; it keeps your sessions alive after the window closes |
| `menel-cli.exe` | `%LOCALAPPDATA%\menel\bin` | the command-line client |
| `menel-guest` | `%LOCALAPPDATA%\menel\bin`, and from there into each WSL distro | runs WSL sessions |

### First install

In PowerShell, from the folder you unpacked:

```powershell
$bin = "$env:LOCALAPPDATA\menel\bin"
New-Item -ItemType Directory -Force $bin | Out-Null
Copy-Item menel.exe, menel-host.exe, menel-cli.exe, menel-guest $bin -Force
$env:Path += ";$bin"
```

Then install the WSL guest into every distro:

```powershell
menel-cli setup guest
```

To install it into one distro only, for example to repair it:

```powershell
menel-cli setup guest --distro <name>
```

To have `menel-cli` on your path in every new terminal, add it to your profile once:

```powershell
Add-Content $PROFILE '$env:Path += ";$env:LOCALAPPDATA\menel\bin"'
```

## Start

Open **MENEL** from the Start menu, or run it from a terminal:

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

The WSL guest is updated in every distro. If that step fails in one, MENEL says so, and the
others and the Windows programs are still updated; run `menel-cli setup guest --distro <name>`
for the one that failed.

## If Windows warns about the download

The setup and these programs are not code-signed yet, so your browser may hold the download
back and SmartScreen may say "Windows protected your PC". Choose *More info* → *Run anyway* to
continue. If you installed from the zip, you can verify each program against `SHA256SUMS` first:

```powershell
Get-FileHash menel.exe -Algorithm SHA256
```

and compare with the matching line of `SHA256SUMS`.
