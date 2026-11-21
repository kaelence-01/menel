//! Platform backends (ConPTY on Windows, `openpty` on Unix), landing in M2.

#[cfg(windows)]
mod conpty;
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
