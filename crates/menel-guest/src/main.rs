//! MENEL guest agent.
//!
//! Responsibility: Linux-only component that runs inside WSL2 next to the user's shells. The
//! host starts it as `wsl.exe -d <distro> -e menel-guest --stdio` and speaks the `menel-ipc`
//! guest protocol over its stdin/stdout (ADR-0002, Decision 3). It opens native PTYs through
//! `menel-pty` and measures each session's process tree through `menel-proc`.
//!
//! OS-specific code: ALLOWED here (ADR-006), because the binary only makes sense on Linux.

#[cfg(target_os = "linux")]
mod spike;
#[cfg(target_os = "linux")]
mod stdio;

#[cfg(target_os = "linux")]
const USAGE: &str = "usage:
  menel-guest --stdio    speak the guest protocol on stdin/stdout (started by the host)
  menel-guest spike      acceptance harness: runs itself with --stdio over pipes";

#[cfg(target_os = "linux")]
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match args.first().map(String::as_str) {
        Some("--stdio") => match stdio::run_stdio() {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("menel-guest: {e}");
                1
            }
        },
        Some("spike") => spike::run(),
        _ => {
            eprintln!("menel-guest: missing or unknown subcommand\n{USAGE}");
            2
        }
    };
    std::process::exit(code);
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("menel-guest only runs on Linux (WSL2)");
    std::process::exit(2);
}
