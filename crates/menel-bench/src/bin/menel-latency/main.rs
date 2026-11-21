//! `menel-latency`: black-box keystroke-to-echo latency probe for terminals (Windows only).
//!
//! Injects a key with `SendInput`, detects the echo as a pixel change on screen (GDI `BitBlt`)
//! and timestamps with `QueryPerformanceCounter`. The method is identical for every terminal.

// The pure modules are also compiled for unit tests on any host; there the Windows-only driver
// is absent, so their items look unused.
#![cfg_attr(all(test, not(windows)), allow(dead_code))]

#[cfg(windows)]
mod app;
#[cfg(any(windows, test))]
mod csv;
#[cfg(any(windows, test))]
mod diff;
#[cfg(windows)]
mod selftest;
#[cfg(any(windows, test))]
mod stats;
#[cfg(windows)]
mod win;

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    app::main()
}

#[cfg(not(windows))]
fn main() -> std::process::ExitCode {
    eprintln!("menel-latency: Windows only");
    std::process::ExitCode::from(2)
}
