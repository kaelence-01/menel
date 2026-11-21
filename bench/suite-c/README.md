# Suite C: WSL2 filesystem benchmark (scenario B5)

Suite C measures the cost of the filesystem, separately from any terminal. The same Linux
workload runs on a repository inside the WSL2 Linux filesystem (for example `~/projects/...`)
and on an identical copy on the Windows filesystem mounted under `/mnt/c/...` (9P/drvfs).

It is **not attributed to the terminal or to MENEL's renderer**: no terminal, PTY or UI is
involved. Plain `bash` runs `git`, `find`, `grep` and `cargo`, so the numbers show what any
terminal user pays for keeping a repository on `/mnt/c` instead of the Linux filesystem. Use
them to explain, not to blame, differences seen in other scenarios.

## Files

- `gen-repo.sh <dir> [--files N]`: generates a deterministic synthetic repository (default
  N=5000): N small text files in `src/dNN/dMM/` (about 100 per leaf directory), every 97th
  containing `MENEL_SUITE_C_TOKEN`, plus a dependency-free Rust crate in `crate/` with 40
  generated modules. The same N gives a byte-identical tree. It refuses to touch an existing
  directory without the `.menel-suite-c` marker; with the marker it deletes and recreates it.
- `run.sh`: generates both repositories if missing, runs the operations and writes a CSV.

## Operations

| Operation | What is timed |
| --- | --- |
| `status-clean` | `git status --porcelain` on a clean tree |
| `status-dirty` | the same after appending a line to 1% of the files (setup and restore are untimed) |
| `enumerate` | `find . -type f` (excluding `.git` and `crate/target`) piped to `wc -l` |
| `search` | `grep -rl MENEL_SUITE_C_TOKEN src` piped to `wc -l` |
| `build-clean` | `cargo build -q --offline` in `crate/` after an untimed `cargo clean` |

One untimed warm-up pass per location, then `--reps` timed passes, interleaving locations per
repetition (linux, windows, linux, windows, ...). Time comes from `date +%s%N`.

## Usage

```sh
# Defaults: 5 reps, 5000 files, ~/projects/menel-suite-c vs %USERPROFILE%\menel-suite-c
bash bench/suite-c/run.sh

# Custom size and locations
bash bench/suite-c/run.sh --reps 10 --files 20000 \
  --linux-dir "$HOME/projects/menel-suite-c" --win-dir /mnt/c/bench/menel-suite-c \
  --out target/bench/suite-c-manual.csv

# Force regeneration of both repositories
bash bench/suite-c/run.sh --regen

# Generate a single repository by hand
bash bench/suite-c/gen-repo.sh /tmp/menel-suite-c --files 1000
```

`--win-dir` must be under `/mnt/` and `--linux-dir` must not be; otherwise the run aborts.
Without `--win-dir`, the path is resolved with `cmd.exe` and `wslpath`; if either is missing,
pass `--win-dir`. The default output is `target/bench/suite-c-<YYYYmmdd-HHMMSS>.csv` under the
repository root. At the end the script prints median seconds per operation and location and
the windows/linux ratio.

## CSV format

Lines starting with `#` are environment metadata (UTC date, kernel, WSL version, git, cargo
and grep versions, file count, repetitions, directories). Then the header and one row per
measurement:

```
location,operation,rep,seconds
linux,status-clean,1,0.012
windows,status-clean,1,0.431
```

`location` is `linux` or `windows`; `seconds` has 3 decimals. Skip comments when loading, for
example `grep -v '^#' file.csv`.

## Methodology notes

- Keep machine, power profile and background load identical between runs; close other heavy
  workloads. Windows Defender real-time scanning affects `/mnt/c` and is left enabled on
  purpose (do not disable protections); record it with the results.
- The build is `cargo build` of a tiny crate with no dependencies, offline. Its target
  directory lives inside each location, so it measures that filesystem too.
- Publish the results with their spread and limitations, including unfavourable ones.

## Clean up

```sh
bash bench/suite-c/run.sh --clean                       # default locations
bash bench/suite-c/run.sh --clean --linux-dir DIR --win-dir DIR   # custom locations
```

Only directories carrying the `.menel-suite-c` marker are removed; anything else is skipped.
