# MENEL

**The Developer Terminal** — *One environment. Infinite possibilities.*

MENEL is a modern terminal environment for developers who work across multiple shells,
processes, tools and AI agents. It is built to keep interactive input responsive under heavy
output, to show what every session costs, and to keep sessions alive across window restarts.

> **Status: M0 — Foundations.** There is no usable terminal yet. This repository currently holds
> the workspace layout, tooling, CI and architecture decisions. See [docs/roadmap.md](docs/roadmap.md).

## Platforms

| Platform | Status |
| --- | --- |
| Windows 11 + WSL2 | First target (MVP) |
| Linux (any distribution, X11 and Wayland) | Compiles and runs portable tests from day one; full support after the MVP (M6) |
| macOS | Compiles and runs portable tests from day one; full support after Linux (M7) |

MENEL is **portable by design, Windows first** ([ADR-006](docs/adr/0006-cross-platform.md)).

## Principles

1. Measure before optimising. No performance claim without a reproducible benchmark.
2. Compatibility with PTY/ConPTY and VT sequences; MENEL is not a shell.
3. Separate terminal core, session host and presentation.
4. Never block the UI thread with I/O, parsing or process work.
5. Bounded buffers and backpressure. Under pressure, drop intermediate render frames — never
   output bytes.
6. Never start or modify user processes without an explicit action.

## Workspace

| Crate | Responsibility | OS-specific code |
| --- | --- | --- |
| `menel` | Desktop application (UI pending [ADR-004](docs/adr/README.md)) | No |
| `menel-core` | `TerminalEngine` boundary over the VT parser and screen state | No |
| `menel-host` | Session host, a process separate from the UI | No |
| `menel-cli` | Debug CLI: list, attach and close sessions | No |
| `menel-pty` | `Pty` trait; ConPTY (Windows) and openpty (Unix) backends | Yes |
| `menel-proc` | Process-tree control and per-session metrics | Yes |
| `menel-ipc` | Host ↔ client transport and session event protocol | Yes |
| `menel-guest` | Component that runs inside WSL2 (Linux PTYs and `/proc` metrics) | Yes |
| `menel-bench` | Deterministic fixtures and benchmark harness | Yes (probes) |

`scripts/check-portability.sh` enforces that OS-specific code stays in the crates marked *Yes*.

## Development

Requirements: [rustup](https://rustup.rs). The toolchain is pinned in `rust-toolchain.toml`.

```bash
make help          # list targets
make ci            # format check, clippy, tests, portability and cross-target checks
make check-targets # cargo check/clippy for Windows, Linux and macOS targets
```

Git workflow (`develop` is the integration branch; `main` only receives `develop`):

```bash
make start name=<topic> [type=feature|fix|docs|chore]  # new branch from an up-to-date develop
make check         # make ci + devlog entry against develop
make ship          # check + push + PR into develop + wait for CI + merge commit + back to develop
make sync          # fetch and fast-forward develop from any branch
```

`make ship` stops at the first failing step. The pieces also run alone: `push`, `pr`, `merge`
(`yes=1` skips the confirmation, `nowait=1` skips waiting for CI), `finish`, `prune`.

Cross-target checks need the targets installed once:

```bash
rustup target add x86_64-pc-windows-gnu x86_64-unknown-linux-gnu x86_64-apple-darwin
```

## Documentation

- [Roadmap](docs/roadmap.md)
- [Architecture decisions (ADRs)](docs/adr/README.md)
- [Benchmark methodology](docs/benchmarks/methodology.md)
- [M1 measurement session plan](docs/benchmarks/m1-measurement-plan.md)
- [Change log (devlog)](docs/devlog/README.md)

## License

Licensed under the [Apache License, Version 2.0](LICENSE) ([ADR-0000](docs/adr/0000-license.md)).
