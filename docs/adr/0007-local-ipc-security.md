# ADR-0007 — Local IPC security between clients, host and guest

- **Status:** Accepted
- **Date:** 2026-11-22

## Context

`menel-host` can start processes and send input to every session, so anyone who can talk to it
can run commands as the user. Clients (`menel-cli` now, the UI in M4) reach it through
`menel-ipc`, and the host reaches WSL sessions through `menel-guest` (ADR-0002).

## Decision

1. **Same user only, local only.**
   - **Unix:** a Unix domain socket in `$XDG_RUNTIME_DIR/menel/` or `/tmp/menel-<uid>/`.
     - The directory is created with mode `0700`, and the socket file gets mode `0600`.
     - On every bind and connect the directory is checked: it must be a real directory (not a
       symlink), owned by the current user, with no group or world bits. Otherwise the host
       refuses to use it.
     - A stale socket is removed only if nobody is listening on it.
   - **Windows:** a named pipe created with an **explicit owner-only DACL**
     (`D:P(A;;GA;;;OW)`), `PIPE_REJECT_REMOTE_CLIENTS` and `FILE_FLAG_FIRST_PIPE_INSTANCE`.
     Clients connect with `SECURITY_IDENTIFICATION`, so the server cannot impersonate them. The
     default pipe DACL is **not** used, because it gives Everyone read access.
2. **No network listeners.** The host and the guest never open TCP/UDP ports. The host talks to
   the guest only over the stdio pipes of the `wsl.exe` process it started itself, so no other
   process can reach the guest.
3. **Transport names** are limited to `[A-Za-z0-9._-]`, 1–64 characters, not starting with `.`,
   to prevent path traversal.
4. Every client starts with a `Hello` that carries the protocol version. A mismatch is rejected.
5. A client that cannot keep up is disconnected with `Connection::shutdown`, so it never blocks
   the host. It can reattach with `from_seq`.

## Consequences

- An elevated host (owner = Administrators) is not reachable from a non-elevated client of the
  same user. Run the host unelevated.
- Any process running as the same user can still connect. That is the OS's trust boundary, the
  same as for the user's shells.

## Revisit if

MENEL needs remote access or multi-user sharing. That would need authentication and a new ADR.
