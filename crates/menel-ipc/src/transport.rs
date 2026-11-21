//! Transport stubs: named pipes on Windows, Unix domain sockets elsewhere.

#[cfg(windows)]
mod named_pipe;
#[cfg(not(windows))]
mod uds;

/// Name of the transport used on this platform.
pub fn transport_name() -> &'static str {
    #[cfg(windows)]
    {
        named_pipe::NAME
    }
    #[cfg(not(windows))]
    {
        uds::NAME
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn transport_matches_platform() {
        let expected = if cfg!(windows) {
            "named-pipe"
        } else {
            "unix-socket"
        };
        assert_eq!(super::transport_name(), expected);
    }
}
