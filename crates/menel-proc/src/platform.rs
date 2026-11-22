//! Platform backends for process snapshots, sampling and process-tree control.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;
// Pure command-line parser; compiled everywhere so it is unit-tested on Linux.
#[cfg_attr(not(windows), allow(dead_code))]
mod winargs;

#[cfg(windows)]
pub use windows::JobObject;

#[cfg(target_os = "linux")]
use linux as sys;
#[cfg(target_os = "macos")]
use macos as sys;
#[cfg(windows)]
use windows as sys;

use std::io;

use crate::{ProcEntry, ProcSample};

/// Keeps a console-subsystem child (such as `wsl.exe`) from opening a console window when the
/// parent has none, by setting `CREATE_NO_WINDOW` on Windows. A no-op on other platforms.
///
/// The child's standard handles are unaffected, so piped stdio keeps working.
pub fn hide_console_window(cmd: &mut std::process::Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        /// `CREATE_NO_WINDOW` from the Win32 process-creation flags.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        let _ = cmd;
    }
}

/// Name of the process-control mechanism used on this platform.
pub fn mechanism() -> &'static str {
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    {
        sys::MECHANISM
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        "unsupported"
    }
}

#[cfg_attr(any(windows, target_os = "linux"), allow(dead_code))]
fn unsupported() -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        "process inspection is not supported on this platform",
    )
}

pub(crate) fn snapshot() -> io::Result<Vec<ProcEntry>> {
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    {
        sys::snapshot()
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        Err(unsupported())
    }
}

pub(crate) fn sample(pid: u32) -> io::Result<ProcSample> {
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    {
        sys::sample(pid)
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        let _ = pid;
        Err(unsupported())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn mechanism_is_named() {
        assert!(!super::mechanism().is_empty());
    }
}
