# ADR-0006 — Cross-platform: portable by design, Windows first

- **Status:** Accepted
- **Date:** 2026-11-21

## Context

MENEL must reach Linux (any distribution) and macOS, but the MVP focuses on Windows 11 + WSL2.
Retrofitting portability after the MVP would mean a rewrite.

## Decision

- OS-specific code lives only in platform crates, behind traits: `menel-pty`, `menel-proc`,
  `menel-ipc`, plus the probes in `menel-bench` and the Linux-only `menel-guest`.
  `scripts/check-portability.sh` enforces this in CI.
- CI compiles the workspace and runs portable tests on Windows, Linux and macOS from M0.
- Full functional testing is required only on Windows + WSL2 until M6 (Linux) and M7 (macOS).

## Platform backends

| Component | Windows | Linux | macOS |
| --- | --- | --- | --- |
| PTY | ConPTY | `openpty` | `openpty` |
| Process-tree shutdown | Job Objects (kill-on-close) | Process groups + cgroups v2 when available | Process groups |
| Per-process metrics | Win32 APIs | `/proc` | `libproc` |
| IPC | Named pipes | Unix domain sockets | Unix domain sockets |
| GPU (`wgpu`) | Direct3D 12 | Vulkan (OpenGL fallback) | Metal |
| Packaging | MSIX / winget | .deb, .rpm, AppImage / Flatpak | Signed and notarised .dmg |

The Linux backend built for `menel-guest` (WSL2) is the base for native Linux and much of macOS.

## Consequences

- A small, constant CI cost in exchange for avoiding a later rewrite.
- New dependencies must support all three systems.

## Revisit if

Keeping portability delays the MVP materially.
