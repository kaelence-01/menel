//! Platform backends: ConPTY on Windows (M2 spike), `openpty` on Unix (stub for now).

#[cfg(windows)]
mod conpty;
#[cfg(windows)]
pub use conpty::ConPty;
#[cfg(unix)]
mod unix;

/// Name of the backend compiled for this platform.
pub fn backend_name() -> &'static str {
    #[cfg(windows)]
    {
        conpty::NAME
    }
    #[cfg(unix)]
    {
        unix::NAME
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn backend_name_matches_platform() {
        let expected = if cfg!(windows) { "conpty" } else { "openpty" };
        assert_eq!(super::backend_name(), expected);
    }
}
