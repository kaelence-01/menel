//! MENEL command-line client (`menel-cli`).
//!
//! Responsibility: scriptable access to the session host. Only `--version`/`--help` for now.
//!
//! OS-specific code: NOT allowed (ADR-006).
#![forbid(unsafe_code)]

const USAGE: &str = "Usage: menel-cli [--version | --help]";

fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("--version" | "-V") => println!("{}", env!("CARGO_PKG_VERSION")),
        Some("--help" | "-h") => println!("menel-cli — MENEL command-line client\n\n{USAGE}"),
        _ => println!("{USAGE}"),
    }
}
