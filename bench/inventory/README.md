# Reference machine inventory

Every baseline result must be tied to the exact machine and software versions it was measured on
([methodology rules](../../docs/benchmarks/methodology.md): "record exact versions of OS, WSL,
distributions, terminals, shells, runtimes and agents"). These two read-only scripts produce a JSON
inventory, one per side.

## What is collected

| Side | Script | Content |
|------|--------|---------|
| Windows | `inventory.ps1` | OS caption/version/build/UBR, CPU, RAM, GPUs and driver versions, display resolution and refresh rate, active power scheme and AC/battery, Defender real-time protection, `wsl --version`, WSL distros (name, state, version), `.wslconfig` keys/values, Windows Terminal, Warp and VS Code versions, PowerShell/pwsh/git/node versions, agent versions (`claude`, `codex`, `qwen`, `opencode`) |
| WSL | `inventory.sh` | distro name and version, kernel, CPU model and count, MemTotal, `/etc/wsl.conf` keys/values, systemd running, bash/zsh/fish, git/node/cargo/rustc/python3, agent versions, MENEL repo commit and dirty flag |

Both files carry `schema: "menel-inventory/1"`, `side`, `collected_utc` and `notes` (probes that
failed or timed out; a failed probe yields `null`, never an abort). Agent probes run
`--version` with a 10 s timeout.

## How to run

Windows (Windows PowerShell 5.1, no admin):

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File bench\inventory\inventory.ps1
# optional: -OutDir <dir>
```

WSL:

```sh
bash bench/inventory/inventory.sh
# optional: --out-dir <dir>
```

Each script prints the path of the file it wrote. Run both right before a baseline session, with the
same load and settings as the measurement.

## Where the files go

- Windows default: `%LOCALAPPDATA%\menel-bench\inventory\inventory-windows-<yyyyMMdd-HHmmss>.json`
- WSL default: `<repo>/target/bench/inventory-wsl-<YYYYmmdd-HHMMSS>.json`

Both are outside version control (`target/` is ignored). Copy the files you used into the baseline
result folder.

## Privacy rule

Results may be published, so the inventory contains no personal data: no user name, computer name
or hostname, home or user-profile path, serial number, MAC/IP address or license key. Path-like
values in `.wslconfig` and the `[user]` section and `hostname` key of `wsl.conf` are omitted or
redacted. Review a file before publishing it; the WSL distro names and hardware model strings are
reported as-is.

## Referencing from results

Each baseline result folder must reference the inventory files used (file names) in its own
metadata or README, so a result can always be traced to its machine and versions.

## Notes

- `wsl --version` labels follow the Windows display language (for example Spanish); they are kept
  as printed.
- `power_source` is `ac_no_battery` when no battery is present.
