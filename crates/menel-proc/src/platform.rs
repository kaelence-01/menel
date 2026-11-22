//! Platform-specific process control stubs.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

#[cfg(windows)]
pub use windows::JobObject;

/// Name of the process-control mechanism used on this platform.
pub fn mechanism() -> &'static str {
    #[cfg(windows)]
    {
        windows::MECHANISM
    }
    #[cfg(target_os = "linux")]
    {
        linux::MECHANISM
    }
    #[cfg(target_os = "macos")]
    {
        macos::MECHANISM
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        "unsupported"
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn mechanism_is_named() {
        assert!(!super::mechanism().is_empty());
    }
}
