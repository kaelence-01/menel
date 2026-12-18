---
date: 2026-12-18
branch: fix/restart-feature-not-enabled
type: fix
author: Marcos Ramos
agents: claude:orchestrator
pr: pending
version: unreleased
---

# Fix: restart of lost sessions never enabled in the window

## What changes

- A lost or finished session shows *Enter restarts it* again, `Enter` restarts it in place, the
  palette offers **Restart lost sessions**, and the banner on reopening appears (ADR-0018).
- `State::set_host_features` records the host's features on connect; the window calls it instead
  of `set_git_enabled` alone.

## Why

`menel-client` consumes the host's `Hello` during the handshake and keeps the features in
`Client::features()`. The window copied `git` and `adopt` from there but never `restart`, so
`State::restart_enabled` stayed `false` on every real connection. The tests missed it because
they feed `Hello` straight into `State`. Reported on v0.4.0: after Windows shut down, sessions
showed only *Ctrl+Shift+W removes it*.

## Files and areas

- `crates/menel/src/state.rs`: `set_host_features` and a test for the handshake path.
- `crates/menel/src/app.rs`: `UserEvent::Connected` uses it.

## How to test

- `cargo test -p menel features_from_the_client_handshake`
- Open MENEL after a host restart: lost sessions say *Enter restarts it*; `Enter` brings the
  session back in the same pane.

## Notes and follow-ups

- Sessions still die when Windows shuts down or signs out (the host is killed); restart is
  manual by design. Surviving that would need a new ADR.
