//! MENEL guest agent.
//!
//! Responsibility: Linux-only component that runs inside WSL2 next to the user's shells. It
//! opens native PTYs, measures each session's process tree from `/proc` and streams everything
//! to the Windows host over a TCP control channel (M2 spike, see ADR-0002).
//!
//! OS-specific code: ALLOWED here (ADR-006), because the binary only makes sense on Linux.

#[cfg(target_os = "linux")]
mod client;
#[cfg(target_os = "linux")]
mod frame;
#[cfg(target_os = "linux")]
mod procfs;
#[cfg(target_os = "linux")]
mod pty;
#[cfg(target_os = "linux")]
mod server;
#[cfg(target_os = "linux")]
mod spike;

#[cfg(target_os = "linux")]
fn main() {
    std::process::exit(cli(std::env::args().skip(1).collect()));
}

#[cfg(target_os = "linux")]
const USAGE: &str = "usage:
  menel-guest serve --port <p> [--bind 127.0.0.1]
  menel-guest client --port <p> -- <argv...>
  menel-guest spike [--port <p>]";

/// Returns the value following `flag`, if present.
#[cfg(target_os = "linux")]
fn flag<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    let i = args.iter().position(|a| a == flag)?;
    args.get(i + 1).map(String::as_str)
}

#[cfg(target_os = "linux")]
fn cli(args: Vec<String>) -> i32 {
    use std::net::{IpAddr, TcpListener};

    let port = flag(&args, "--port").map(str::parse::<u16>);
    let fail = |msg: &str| {
        eprintln!("menel-guest: {msg}\n{USAGE}");
        2
    };
    match args.first().map(String::as_str) {
        Some("serve") => {
            let Some(Ok(port)) = port else {
                return fail("serve needs a valid --port");
            };
            let bind = flag(&args, "--bind").unwrap_or("127.0.0.1");
            let Ok(ip) = bind.parse::<IpAddr>() else {
                return fail("--bind must be an IP address");
            };
            if !ip.is_loopback() {
                return fail("--bind must be a loopback address (spike policy)");
            }
            match TcpListener::bind((ip, port)).and_then(server::serve) {
                Ok(()) => 0,
                Err(e) => {
                    eprintln!("menel-guest: serve failed: {e}");
                    1
                }
            }
        }
        Some("client") => {
            let Some(Ok(port)) = port else {
                return fail("client needs a valid --port");
            };
            let Some(dash) = args.iter().position(|a| a == "--") else {
                return fail("client needs `-- <argv...>`");
            };
            let argv = &args[dash + 1..];
            if argv.is_empty() {
                return fail("client needs a command after `--`");
            }
            match client::run_cli(port, argv) {
                Ok(code) => code,
                Err(e) => {
                    eprintln!("menel-guest: client failed: {e}");
                    1
                }
            }
        }
        Some("spike") => {
            let port = match port {
                None => 0,
                Some(Ok(p)) => p,
                Some(Err(_)) => return fail("invalid --port"),
            };
            spike::run(port)
        }
        _ => fail("missing or unknown subcommand"),
    }
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("menel-guest only runs on Linux (WSL2)");
    std::process::exit(2);
}
