//! MENEL guest agent.
//!
//! Responsibility: Linux-only component that runs inside WSL2 next to the user's shells.
//! Implemented in a later milestone.
//!
//! OS-specific code: ALLOWED here (ADR-006), because the binary only makes sense on Linux.

#[cfg(target_os = "linux")]
fn main() {
    println!("menel-guest: WSL2 guest agent — not implemented yet");
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("menel-guest only runs on Linux (WSL2)");
    std::process::exit(2);
}
