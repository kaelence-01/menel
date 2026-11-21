//! MENEL session host.
//!
//! Responsibility: own PTYs and sessions in a process separate from the UI so sessions survive
//! UI restarts (Continuity). Implemented in M3.
//!
//! OS-specific code: NOT allowed (ADR-006); it goes through `menel-pty`/`menel-proc`/`menel-ipc`.
#![forbid(unsafe_code)]

fn main() {
    println!("menel-host: session host (M3) — not implemented yet");
}
