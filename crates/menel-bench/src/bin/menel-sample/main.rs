//! `menel-sample`: fixed-interval per-process resource sampler for terminal baselines.
//!
//! Writes raw cumulative counters to CSV; CPU percentages etc. are derived later.

#[cfg(any(windows, target_os = "linux"))]
mod app;
#[cfg(any(windows, target_os = "linux"))]
mod classify;
#[cfg(any(windows, target_os = "linux"))]
mod csv;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod windows;

#[cfg(any(windows, target_os = "linux"))]
fn main() -> std::process::ExitCode {
    app::main()
}

#[cfg(not(any(windows, target_os = "linux")))]
fn main() -> std::process::ExitCode {
    eprintln!("menel-sample: unsupported platform");
    std::process::ExitCode::from(2)
}
