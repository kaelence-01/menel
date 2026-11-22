//! Unix domain socket back end.
//!
//! Security model: the socket lives in a directory owned by the current user with mode 0700, so
//! other users cannot reach the socket (path traversal is denied by the directory). The directory
//! is verified (owner, mode, not a symlink) on every bind and connect.

use std::fs::{self, DirBuilder};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;

fn err(kind: io::ErrorKind, msg: impl Into<String>) -> io::Error {
    io::Error::new(kind, msg.into())
}

fn check_name(name: &str) -> io::Result<()> {
    let ok = !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
        && !name.starts_with('.');
    if ok {
        Ok(())
    } else {
        Err(err(
            io::ErrorKind::InvalidInput,
            "transport name must be 1-64 chars of [A-Za-z0-9._-] and not start with '.'",
        ))
    }
}

fn euid() -> u32 {
    // SAFETY: `geteuid` has no preconditions and cannot fail.
    unsafe { libc::geteuid() }
}

fn base_dir() -> PathBuf {
    match std::env::var_os("XDG_RUNTIME_DIR") {
        Some(d) if !d.is_empty() => PathBuf::from(d).join("menel"),
        _ => PathBuf::from(format!("/tmp/menel-{}", euid())),
    }
}

/// Verifies that `dir` is a real directory owned by us and closed to group/others.
fn verify_dir(dir: &std::path::Path) -> io::Result<()> {
    let md = fs::symlink_metadata(dir)?;
    if !md.is_dir() {
        return Err(err(
            io::ErrorKind::PermissionDenied,
            format!("{} is not a directory", dir.display()),
        ));
    }
    if md.uid() != euid() {
        return Err(err(
            io::ErrorKind::PermissionDenied,
            format!("{} is not owned by the current user", dir.display()),
        ));
    }
    if md.permissions().mode() & 0o077 != 0 {
        return Err(err(
            io::ErrorKind::PermissionDenied,
            format!("{} is accessible by group or others", dir.display()),
        ));
    }
    Ok(())
}

/// Returns the verified socket directory, creating it (mode 0700) when missing.
fn ensure_dir() -> io::Result<PathBuf> {
    let dir = base_dir();
    // The parent (XDG_RUNTIME_DIR or /tmp) must already exist; it is not ours to create.
    match DirBuilder::new().mode(0o700).create(&dir) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e),
    }
    verify_dir(&dir)?;
    Ok(dir)
}

/// Path of the socket for `name`, for diagnostics and tests.
fn socket_path(name: &str) -> io::Result<PathBuf> {
    check_name(name)?;
    Ok(ensure_dir()?.join(format!("{name}.sock")))
}

/// Server side of the transport: accepts [`Connection`]s on a Unix domain socket.
///
/// Dropping the listener removes the socket file.
#[derive(Debug)]
pub struct Listener {
    inner: UnixListener,
    path: PathBuf,
}

impl Listener {
    /// Binds `name` at `$XDG_RUNTIME_DIR/menel/<name>.sock` (or `/tmp/menel-<uid>/<name>.sock`).
    ///
    /// Refuses to use a directory that is not owned by the current user or is group/world
    /// accessible. A leftover socket file is removed only when nobody is listening on it;
    /// otherwise this fails with `AddrInUse`.
    pub fn bind(name: &str) -> io::Result<Listener> {
        let path = socket_path(name)?;
        if path.exists() || fs::symlink_metadata(&path).is_ok() {
            match UnixStream::connect(&path) {
                Ok(_) => {
                    return Err(err(
                        io::ErrorKind::AddrInUse,
                        format!("{} is already served", path.display()),
                    ));
                }
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::ConnectionRefused | io::ErrorKind::NotFound
                    ) =>
                {
                    fs::remove_file(&path)?;
                }
                Err(e) => return Err(e),
            }
        }
        let inner = UnixListener::bind(&path)?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
        Ok(Listener { inner, path })
    }

    /// Blocks until a client connects.
    pub fn accept(&self) -> io::Result<Connection> {
        let (stream, _) = self.inner.accept()?;
        Ok(Connection { inner: stream })
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

/// One end of an established connection. Implements `Read + Write`.
#[derive(Debug)]
pub struct Connection {
    inner: UnixStream,
}

impl Connection {
    /// Connects to the listener bound to `name` by the same user.
    pub fn connect(name: &str) -> io::Result<Connection> {
        check_name(name)?;
        let dir = base_dir();
        verify_dir(&dir)?;
        let inner = UnixStream::connect(dir.join(format!("{name}.sock")))?;
        Ok(Connection { inner })
    }

    /// Duplicates the connection so one thread can read while another writes.
    pub fn try_clone(&self) -> io::Result<Connection> {
        Ok(Connection {
            inner: self.inner.try_clone()?,
        })
    }

    /// Closes both directions of the connection for every clone of it. A thread blocked in
    /// `read` or `write` on any clone returns promptly (`Ok(0)` or an error), and the peer sees
    /// the end of the stream. Safe to call from any thread and more than once.
    pub fn shutdown(&self) -> io::Result<()> {
        match self.inner.shutdown(std::net::Shutdown::Both) {
            // Already closed by the peer or by an earlier call.
            Err(e) if e.kind() == io::ErrorKind::NotConnected => Ok(()),
            other => other,
        }
    }
}

impl Read for Connection {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.inner.read(buf)
    }
}

impl Write for Connection {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.inner.write(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unique(tag: &str) -> String {
        format!("uds-{tag}-{}", std::process::id())
    }

    #[test]
    fn socket_and_dir_are_private() {
        let name = unique("perm");
        let l = Listener::bind(&name).unwrap();
        let dir = base_dir();
        assert_eq!(
            fs::metadata(&dir).unwrap().permissions().mode() & 0o777,
            0o700
        );
        let sock = fs::metadata(dir.join(format!("{name}.sock"))).unwrap();
        assert_eq!(sock.permissions().mode() & 0o077, 0);
        drop(l);
        assert!(!dir.join(format!("{name}.sock")).exists());
    }

    #[test]
    fn stale_socket_is_recovered() {
        let name = unique("stale");
        let path = socket_path(&name).unwrap();
        // Leave a socket file behind without a listener (forget skips our Drop cleanup).
        let raw = UnixListener::bind(&path).unwrap();
        drop(raw);
        assert!(path.exists());
        let l = Listener::bind(&name).unwrap();
        let t = std::thread::spawn(move || l.accept().map(|_| ()));
        Connection::connect(&name).unwrap();
        t.join().unwrap().unwrap();
    }

    #[test]
    fn rejects_bad_names() {
        assert!(Listener::bind("../x").is_err());
        assert!(Listener::bind("").is_err());
        assert!(Connection::connect("a/b").is_err());
    }

    #[test]
    fn open_directory_is_refused() {
        let tmp = std::env::temp_dir().join(format!("menel-ipc-perm-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        DirBuilder::new().mode(0o755).create(&tmp).unwrap();
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(verify_dir(&tmp).is_err());
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o700)).unwrap();
        assert!(verify_dir(&tmp).is_ok());
        fs::remove_dir_all(&tmp).unwrap();
    }
}
