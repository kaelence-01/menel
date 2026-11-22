//! `conpty-spike`: acceptance tests for the Windows ConPTY backend (M2 spike).
//!
//! Usage: `conpty-spike <echo|interactive|resize|sustained|ctrlc|close-busy|four|wsl|leaks|utf8|all>`
//! Each test prints `PASS`/`FAIL` with numbers; the exit code is non-zero if any test fails.

#[cfg(windows)]
mod spike;

#[cfg(windows)]
fn main() {
    std::process::exit(spike::run(std::env::args().skip(1).collect()));
}

#[cfg(not(windows))]
fn main() {
    eprintln!("conpty-spike only runs on Windows (build with --target x86_64-pc-windows-gnu)");
    std::process::exit(2);
}
