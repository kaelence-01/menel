# MENEL

**The Developer Terminal** — *One environment. Infinite possibilities.*

MENEL is an agent-native terminal for developers who work with AI agents. It does not add yet
another chat box. It gives you:

- declarative workspaces to set up your environment in one command;
- several agents and subagents running in parallel, each in its own session;
- a live view of what every agent is doing and what every session costs.

All of this runs on an efficient core that keeps input responsive and avoids resource
bottlenecks, and sessions survive window restarts. See the [product vision](docs/product/vision.md).

> **Status: M2 — Transport spikes next.** There is no usable terminal yet. M0 (foundations) and M1
> (measurement tools) are done. See [docs/roadmap.md](docs/roadmap.md).

## Platforms

| Platform | Status |
| --- | --- |
| Windows 11 + WSL2 | First target (MVP) |
| Linux (any distribution, X11 and Wayland) | Compiles and runs portable tests from day one; full support after the MVP (M6) |
| macOS | Compiles and runs portable tests from day one; full support after Linux (M7) |

MENEL is **portable by design, Windows first** ([ADR-006](docs/adr/0006-cross-platform.md)).

## Principles

1. Agent-native: sessions and agents are first-class objects, not tabs.
2. Measure before claiming. No performance claim without a reproducible benchmark.
3. Compatibility with PTY/ConPTY and VT sequences; MENEL is not a shell.
4. Separate terminal core, session host and presentation.
5. Never block the UI thread with I/O, parsing or process work.
6. Bounded buffers and backpressure. Under pressure, drop intermediate render frames — never
   output bytes.
7. Never start or modify user processes without an explicit action.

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

- [Product vision](docs/product/vision.md)
- [Roadmap](docs/roadmap.md)
- [Architecture decisions (ADRs)](docs/adr/README.md)
- [Benchmark methodology](docs/benchmarks/methodology.md)
- [Baseline measurement plan (optional)](docs/benchmarks/m1-measurement-plan.md)
- [Change log (devlog)](docs/devlog/README.md)

## License

Licensed under the [Apache License, Version 2.0](LICENSE) ([ADR-0000](docs/adr/0000-license.md)).
