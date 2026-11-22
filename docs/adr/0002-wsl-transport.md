# ADR-0002 — WSL2 session transport: `menel-guest` first, ConPTY fallback

- **Status:** Accepted (2026-11-22). Decision 3 confirmed in M3: stdio of `wsl.exe`
- **Date:** 2026-11-22

## Context

MENEL must host WSL2 sessions, where most agents run, and the [vision](../product/vision.md)
needs more than bytes from them: agent detection, per-agent state and per-agent resources
([ADR-0005](0005-agent-session.md)). M2 spiked both candidate paths on the reference machine
(Windows 11 build 26300, WSL 2.6.3, Debian):

| | (a) `wsl.exe` through ConPTY | (b) `menel-guest` (native Linux PTY inside WSL2) |
| --- | --- | --- |
| Acceptance tests | 10/10 (echo, interactive, resize, sustained, Ctrl+C, close under load, 4 sessions, `wsl.exe` tree kill, 1000 cycles with no handle leak, UTF-8) | 10/10 (echo, interactive, resize, sustained, Ctrl+C, 4 sessions, process-group kill, metrics, Windows reachability, latency) |
| Throughput, `menel-bench plain --lines 200000 --width 100` | ~225–245k lines/s, 0 gaps (identical through `wsl.exe` and for a native Windows process: ConPTY is the bottleneck) | ~1.2M lines/s per session, ~2.8M lines/s across 4 sessions, 0 gaps |
| Output fidelity | Near passthrough for plain text, but ConPTY **re-renders**: repaint after resize, VT re-emitted | Bytes exactly as the program wrote them |
| Visibility inside WSL | Only `wsl.exe`, `wslhost.exe` and `conhost.exe`; the Linux processes are invisible | Full process tree from `/proc`: CPU, RSS, I/O and process count per session |
| Agent detection (ADR-0005) | Not possible on the WSL side (no process tree), output heuristics only | Process-tree matching plus output signals, the same as on Windows |
| Tree shutdown | Job Object kills `wsl.exe` and the Linux child within ~0.2 s (`wsl -e` case) | Process-group SIGHUP then SIGKILL, tree gone in 6 ms |
| Guest's own echo latency | (part of the ConPTY path) | p50 0.11 ms, p95 0.26 ms over loopback |
| Extra moving parts | None | A guest process to start, keep alive and secure |

Throughput alone does not decide. ~235k lines/s is far beyond what a person or a 144 Hz
renderer can show. What decides is that the agent-native pillars (Clarity and Control of agents
and resources) are **impossible** for WSL sessions without seeing the Linux process tree. The
Linux backend built for the guest is also the base of native Linux (M7) and macOS (M8).

## Decision

1. **WSL2 sessions use `menel-guest` by default.** The host starts one guest per distro on demand
   and opens sessions through it: native PTYs, `/proc` metrics and Linux-side agent detection.
2. **Native Windows sessions use ConPTY** (PowerShell, cmd and Windows CLIs). This has no
   alternative and is validated by the spike. **ConPTY is also the fallback for WSL** when the
   guest cannot start or the user opts out (`transport = "conpty"` in `menel.toml`). In that mode
   WSL sessions work but agent detection and metrics are reduced, and the UI says so.
3. **Transport between host and guest.** The spike used TCP on `127.0.0.1` through WSL localhost
   forwarding, without authentication. That is **not acceptable for the product**: any local
   process could open shells. M3 must pick one of these, in this order of preference:
   - **stdio of `wsl.exe`:** the host runs `wsl.exe -d <distro> -e menel-guest --stdio` with
     plain pipes (no ConPTY) and exchanges frames over stdin and stdout. Only the host can talk to
     the guest, and it does not depend on network modes. Its throughput must be measured.
   - **Hyper-V socket (AF_VSOCK / hvsocket)** if stdio throughput is not enough.
   - **TCP on loopback** only with a per-launch random token sent through a channel only the host
     controls, and only as a last resort.
4. **Implementation rules learned in the spikes**, which apply to the M3 host:
   - When spawning into a pseudoconsole, always set `STARTF_USESTDHANDLES` with
     `INVALID_HANDLE_VALUE` std handles. Otherwise the child inherits the host's redirected handles
     and bypasses ConPTY.
   - Create the child suspended, assign it to a kill-on-close Job Object, then resume it.
   - ConPTY's output does not reach EOF when the child exits, only after `ClosePseudoConsole`. Use
     the exit code plus a quiet rule, and drain while closing.
   - Bounded channels give backpressure without dropping bytes on both paths. Keep them.
5. The guest's PTY and `/proc` code currently lives in `menel-guest`. In M3 it moves to the Unix
   backend of `menel-pty` and the Linux module of `menel-proc`, so native Linux (M7) reuses it.

## Consequences

- ADR-0005 open question 1 is answered: Linux-side detection and per-agent metrics come from the
  guest.
- M3 gains a guest lifecycle: install or update the binary inside the distro, start it per distro,
  handle WSL shutting down idle distros, reconnect, and keep versions compatible (a `Hello` frame
  with a version, already present).
- The protocol frames of the spike (`Spawn`, `Input`, `Resize`, `Kill`, `Output` with `seq`,
  `Exited`, `Metrics`, `Hello`) are the starting point for `menel-ipc`, plus the ADR-0005 events.
- Two code paths for WSL (guest and fallback) must both stay tested.

## Alternatives considered

- **ConPTY only:** simplest, and validated. But WSL agents would be invisible to MENEL, which
  would empty the main value of the product for most users.
- **Guest only, no fallback:** fails hard when the guest cannot run (locked-down machines,
  unusual distros).

## Revisit if

- The stdio and vsock transports both fail to deliver acceptable throughput or reliability in M3.
- A future WSL release exposes the Linux process tree to Windows.

## M3 confirmation (Decision 3)

M3 runs `menel-guest --stdio` through plain `wsl.exe` pipes, started by the host with
`GuestBackend`. The real Windows path was measured with 200 000 lines of `menel-bench plain`:
**~1.05–1.09M lines/s with 0 gaps**. That is about 4.5× ConPTY and close to the spike's TCP,
with no network listener at all. Hyper-V sockets are not needed. The spike's TCP mode was removed.

## Not yet tested

Interactive long-lived WSL shells and daemons under the ConPTY path; WSL network modes other than
the default (mirrored, localhost forwarding off); WSL idle shutdown with a running guest.
