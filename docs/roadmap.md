# Roadmap

Each milestone ends with a gate: the next one does not start until its exit criteria are met.
Dates are estimates for one part-time developer and are recalculated at every gate.

| Milestone | Goal | Window | Exit gate |
| --- | --- | --- | --- |
| **M0 — Foundations** | Workspace, CI on three OSes, base ADRs, methodology | Nov – Dec 2026 | Repo and backlog on GitHub; methodology v0.2 approved |
| **M1 — Baseline** | Measure current terminals with `menel-bench` | Dec 2026 – Jan 2027 | Invalidation criterion applied; MVP thresholds set |
| **M2 — Transport spikes** | ConPTY spike + `menel-guest` WSL2 path; validate the stack | Jan – Feb 2027 | ConPTY acceptance tests green; ADR-0002, ADR-0005 v1 |
| **M3 — Headless core** | Core, host and session protocol without UI | Feb – Mar 2027 | 4 sessions with real agents for 1 h, no loss or leaks; reconnection |
| **M4 — Internal alpha** | Minimal UI with MENEL identity; daily use | Mar – Apr 2027 | M1 thresholds met; 2 weeks of daily use |
| **M5 — Public beta (MVP)** | Installer, docs, public repository | May – Jun 2027 | MVP success criteria met |
| **M6 — Native Linux** | Full support on any distribution (X11, Wayland) | After MVP | Benchmarks vs native Linux terminals |
| **M7 — macOS** | Full support on macOS | After M6 | Benchmarks vs native macOS terminals |

## M0 checklist

- [x] Cargo workspace with the planned crates
- [x] CI on Windows, Linux and macOS; portability check
- [x] ADR-0001, ADR-0003, ADR-0006 accepted; ADR-0005 v0 drafted
- [x] Benchmark methodology v0.2: unified scenarios B0–B8 and process attribution
- [x] ADR-0000 license accepted (Apache-2.0)
- [ ] GitHub repository, milestones and labels (`scripts/github-bootstrap.sh`)
- [ ] Name, domain and trademark check before the repository goes public
- [x] Reference machine version inventory (done in M1 wave 2: `bench/inventory/`)

## M1 checklist

- [x] Wave 1: deterministic fixtures (`plain`, `ansi`, `tui`, `burst`) with pacing
- [x] Wave 1: `menel-sample` process sampler with attribution categories (Windows and Linux)
- [x] Wave 1: Suite C filesystem benchmark (B5)
- [x] Wave 2: `menel-latency` input latency probe
- [x] Wave 2: B0–B8 scenario harness (Windows sampler + Linux sampler inside WSL)
- [x] Wave 2: version inventory scripts (Windows and WSL)
- [ ] Baseline run on the reference machine (owner), following `docs/benchmarks/m1-measurement-plan.md`
- [ ] Baseline report, invalidation criterion applied and MVP thresholds set (gate)
