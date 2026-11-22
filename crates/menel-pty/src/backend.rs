//! Platform backends: ConPTY on Windows, `openpt` pseudo-terminals on Unix.

#[cfg(windows)]
mod conpty;
#[cfg(windows)]
pub use conpty::ConPty;
#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub use unix::UnixPty;

/// A spawned PTY: the thread-shareable control object and the output receiver (single consumer).
pub type Spawned = (
    Box<dyn crate::Pty + Send + Sync>,
    std::sync::mpsc::Receiver<Vec<u8>>,
);

/// Spawns `cmd` on a new PTY of `size` using the backend of this platform (`ConPty` on Windows,
/// `UnixPty` on Unix).
///
/// Returns the control object (shareable between threads: `write_all`, `resize`, `wait`,
/// `kill`, ... may be called from any thread) and the output receiver, which has a single
/// consumer. The receiver is separate so that no `unsafe` is needed to share the control object.
pub fn spawn_native(cmd: &crate::PtyCommand, size: crate::PtySize) -> std::io::Result<Spawned> {
    #[cfg(windows)]
    let pty = ConPty::spawn(cmd, size)?;
    #[cfg(unix)]
    let pty = UnixPty::spawn(cmd, size)?;
    let rx = crate::Pty::take_output(&pty)
        .ok_or_else(|| std::io::Error::other("fresh PTY without an output channel"))?;
    Ok((Box::new(pty), rx))
}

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
