//! Windows named pipe back end.
//!
//! Pipe name: `\\.\pipe\menel-<name>-<user>`, where `<user>` is the sanitised `USERNAME`.
//!
//! Security model (do not rely on the default DACL):
//! - A pipe created with a NULL security descriptor gets the default DACL, which grants full
//!   control to SYSTEM, Administrators and the creator **and read access to Everyone**. That would
//!   let any local user connect and read host output, so the pipe is created with an explicit DACL
//!   `D:P(A;;GA;;;OW)`: protected, a single ACE giving all access to OWNER RIGHTS, i.e. the
//!   creating user. Nobody else (not even SYSTEM or Administrators) is granted access.
//! - `PIPE_REJECT_REMOTE_CLIENTS` blocks SMB access.
//! - The first instance uses `FILE_FLAG_FIRST_PIPE_INSTANCE`, so binding fails if another process
//!   already owns the name (no pipe squatting after we start). Clients open the pipe with
//!   `SECURITY_IDENTIFICATION` so a server cannot impersonate them.
//!
//! I/O is overlapped internally (one event per direction per connection) because synchronous pipe
//! handles serialise a blocked read against a concurrent write on the same file object.

use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use windows::Win32::Foundation::{
    CloseHandle, DUPLICATE_SAME_ACCESS, DuplicateHandle, ERROR_BROKEN_PIPE, ERROR_IO_PENDING,
    ERROR_NO_DATA, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, ERROR_PIPE_NOT_CONNECTED, GENERIC_READ,
    GENERIC_WRITE, HANDLE, HLOCAL, INVALID_HANDLE_VALUE, LocalFree,
};
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, FILE_SHARE_NONE,
    OPEN_EXISTING, PIPE_ACCESS_DUPLEX, ReadFile, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT,
    WriteFile,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
    WaitNamedPipeW,
};
use windows::Win32::System::Threading::{CreateEventW, GetCurrentProcess};
use windows::core::{HRESULT, PCWSTR};

const BUF: u32 = 64 * 1024;
const SDDL: &str = "D:P(A;;GA;;;OW)";

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn win_err(e: windows::core::Error) -> io::Error {
    io::Error::from_raw_os_error(e.code().0 & 0xFFFF)
}

fn is_code(e: &windows::core::Error, win32: u32) -> bool {
    e.code() == HRESULT::from_win32(win32)
}

fn pipe_path(name: &str) -> io::Result<String> {
    let ok = !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.');
    if !ok {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "transport name must be 1-64 chars of [A-Za-z0-9._-]",
        ));
    }
    let mut user: String = std::env::var("USERNAME")
        .unwrap_or_default()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    if user.is_empty() {
        user.push_str("user");
    }
    Ok(format!(r"\\.\pipe\menel-{name}-{user}"))
}

/// Owned kernel handle.
struct Handle(HANDLE);

// SAFETY: kernel handles may be used and closed from any thread.
unsafe impl Send for Handle {}
// SAFETY: see above; the wrapper adds no unsynchronised state.
unsafe impl Sync for Handle {}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle is owned by this wrapper and closed exactly once.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

fn new_event() -> io::Result<Handle> {
    // SAFETY: plain call with no pointers; manual-reset, initially non-signalled, unnamed.
    unsafe { CreateEventW(None, true, false, PCWSTR::null()) }
        .map(Handle)
        .map_err(win_err)
}

/// Security descriptor built from [`SDDL`], freed on drop.
struct SecDesc(PSECURITY_DESCRIPTOR);

// SAFETY: the descriptor is immutable after creation.
unsafe impl Send for SecDesc {}
// SAFETY: the descriptor is immutable after creation.
unsafe impl Sync for SecDesc {}

impl SecDesc {
    fn owner_only() -> io::Result<SecDesc> {
        let sddl = wide(SDDL);
        let mut sd = PSECURITY_DESCRIPTOR::default();
        // SAFETY: `sddl` is NUL-terminated and outlives the call; `sd` receives a LocalAlloc'd
        // descriptor that `Drop` releases with `LocalFree`.
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                PCWSTR(sddl.as_ptr()),
                SDDL_REVISION_1,
                &mut sd,
                None,
            )
        }
        .map_err(win_err)?;
        Ok(SecDesc(sd))
    }
}

impl Drop for SecDesc {
    fn drop(&mut self) {
        // SAFETY: the descriptor was allocated by the conversion call with LocalAlloc.
        unsafe {
            let _ = LocalFree(Some(HLOCAL(self.0.0)));
        }
    }
}

/// Server side of the transport: accepts [`Connection`]s on a named pipe.
pub struct Listener {
    path: Vec<u16>,
    sd: SecDesc,
    /// Instance created ahead of time so a client never finds the name without a free instance.
    pending: Mutex<Option<Handle>>,
}

impl std::fmt::Debug for Listener {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Listener").finish_non_exhaustive()
    }
}

impl Listener {
    fn create_instance(&self, first: bool) -> io::Result<Handle> {
        let sa = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: self.sd.0.0,
            bInheritHandle: false.into(),
        };
        let mut open = PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED;
        if first {
            open |= FILE_FLAG_FIRST_PIPE_INSTANCE;
        }
        // SAFETY: `path` is NUL-terminated; `sa` and the descriptor it points to outlive the call.
        let h = unsafe {
            CreateNamedPipeW(
                PCWSTR(self.path.as_ptr()),
                open,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                BUF,
                BUF,
                0,
                Some(&sa),
            )
        };
        if h == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        Ok(Handle(h))
    }

    /// Creates the first pipe instance for `name`.
    ///
    /// The pipe is private to the current user (see the module docs). Fails with an access or
    /// "pipe busy" error if the name is already served.
    pub fn bind(name: &str) -> io::Result<Listener> {
        let path = wide(&pipe_path(name)?);
        let l = Listener {
            path,
            sd: SecDesc::owner_only()?,
            pending: Mutex::new(None),
        };
        let first = l.create_instance(true)?;
        *l.pending.lock().unwrap() = Some(first);
        Ok(l)
    }

    /// Blocks until a client connects. A fresh instance is created for the next client.
    pub fn accept(&self) -> io::Result<Connection> {
        let inst = {
            let mut p = self.pending.lock().unwrap();
            let inst = match p.take() {
                Some(h) => h,
                None => self.create_instance(false)?,
            };
            *p = Some(self.create_instance(false)?);
            inst
        };
        let conn = Connection::from_handle(inst, true)?;
        let mut ov = OVERLAPPED {
            hEvent: conn.read_ev.0,
            ..Default::default()
        };
        // SAFETY: the handle is a valid overlapped pipe instance; `ov` and its event live until
        // the operation completes (we wait for it below).
        let r = unsafe { ConnectNamedPipe(conn.handle.0, Some(&mut ov)) };
        match r {
            Ok(()) => {}
            Err(e) if is_code(&e, ERROR_PIPE_CONNECTED.0) => {}
            Err(e) if is_code(&e, ERROR_IO_PENDING.0) => {
                wait(&conn.handle, &ov)?;
            }
            Err(e) => return Err(win_err(e)),
        }
        Ok(conn)
    }
}

/// Waits for an overlapped operation to finish and returns the transferred byte count.
fn wait(h: &Handle, ov: &OVERLAPPED) -> io::Result<usize> {
    let mut n = 0u32;
    // SAFETY: `ov` was passed to the pending operation on `h` and is still alive.
    unsafe { GetOverlappedResult(h.0, ov, &mut n, true) }.map_err(win_err)?;
    Ok(n as usize)
}

/// One end of an established connection. Implements `Read + Write`.
pub struct Connection {
    handle: Handle,
    read_ev: Handle,
    write_ev: Handle,
    /// Set by [`Connection::shutdown`]; shared by every clone.
    closed: Arc<AtomicBool>,
    /// Server end (created by `Listener::accept`): shutdown also disconnects the pipe.
    server: bool,
}

impl std::fmt::Debug for Connection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Connection").finish_non_exhaustive()
    }
}

impl Connection {
    fn from_handle(handle: Handle, server: bool) -> io::Result<Connection> {
        Ok(Connection {
            handle,
            read_ev: new_event()?,
            write_ev: new_event()?,
            closed: Arc::new(AtomicBool::new(false)),
            server,
        })
    }

    /// Closes the connection for every clone of it: pending and future reads and writes fail
    /// promptly (a read may also report end of stream) and the peer sees the pipe broken. Safe
    /// to call from any thread and more than once.
    pub fn shutdown(&self) -> io::Result<()> {
        self.closed.store(true, Ordering::SeqCst);
        self.cancel_pending();
        if self.server {
            // SAFETY: valid server pipe handle. Fails harmlessly if already disconnected.
            let _ = unsafe { DisconnectNamedPipe(self.handle.0) };
        }
        Ok(())
    }

    /// Cancels every outstanding overlapped request on this connection's file object.
    fn cancel_pending(&self) {
        // SAFETY: valid handle; a null OVERLAPPED cancels all requests (none is fine: the call
        // then fails with ERROR_NOT_FOUND, which is ignored).
        let _ = unsafe { CancelIoEx(self.handle.0, None) };
    }

    /// Waits for a request issued on this connection, honouring `shutdown` racing with the
    /// issue: if the flag is set once the request is pending, cancel it.
    fn wait_op(&self, ov: &OVERLAPPED) -> io::Result<usize> {
        if self.closed.load(Ordering::SeqCst) {
            self.cancel_pending();
        }
        wait(&self.handle, ov)
    }

    /// Connects to the listener bound to `name` by the same user.
    ///
    /// Waits briefly if all instances are busy.
    pub fn connect(name: &str) -> io::Result<Connection> {
        let path = wide(&pipe_path(name)?);
        let mut tries = 0;
        loop {
            // SAFETY: `path` is NUL-terminated and outlives the call.
            let r = unsafe {
                CreateFileW(
                    PCWSTR(path.as_ptr()),
                    GENERIC_READ.0 | GENERIC_WRITE.0,
                    FILE_SHARE_NONE,
                    None,
                    OPEN_EXISTING,
                    FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                    None,
                )
            };
            match r {
                Ok(h) => return Connection::from_handle(Handle(h), false),
                Err(e) if is_code(&e, ERROR_PIPE_BUSY.0) && tries < 10 => {
                    tries += 1;
                    // SAFETY: `path` is NUL-terminated; the call only waits.
                    let _ = unsafe { WaitNamedPipeW(PCWSTR(path.as_ptr()), 2000) };
                }
                Err(e) => return Err(win_err(e)),
            }
        }
    }

    /// Duplicates the connection so one thread can read while another writes.
    pub fn try_clone(&self) -> io::Result<Connection> {
        let mut dup = HANDLE::default();
        // SAFETY: both process handles are the current process pseudo-handle; the source handle
        // is valid; `dup` receives a new handle we own.
        unsafe {
            DuplicateHandle(
                GetCurrentProcess(),
                self.handle.0,
                GetCurrentProcess(),
                &mut dup,
                0,
                false,
                DUPLICATE_SAME_ACCESS,
            )
        }
        .map_err(win_err)?;
        let mut c = Connection::from_handle(Handle(dup), self.server)?;
        c.closed = Arc::clone(&self.closed);
        Ok(c)
    }
}

impl Read for Connection {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() || self.closed.load(Ordering::SeqCst) {
            return Ok(0);
        }
        let mut ov = OVERLAPPED {
            hEvent: self.read_ev.0,
            ..Default::default()
        };
        // SAFETY: `buf` and `ov` stay alive until the operation completes (waited below).
        let r = unsafe { ReadFile(self.handle.0, Some(buf), None, Some(&mut ov)) };
        let res = match r {
            Ok(()) => wait(&self.handle, &ov),
            Err(e) if is_code(&e, ERROR_IO_PENDING.0) => self.wait_op(&ov),
            Err(e) => Err(win_err(e)),
        };
        match res {
            // Cancelled by `shutdown`: report end of stream.
            Err(_) if self.closed.load(Ordering::SeqCst) => Ok(0),
            Err(e) if e.raw_os_error() == Some(ERROR_BROKEN_PIPE.0 as i32) => Ok(0),
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_NOT_CONNECTED.0 as i32) => Ok(0),
            other => other,
        }
    }
}

impl Write for Connection {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.closed.load(Ordering::SeqCst) {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        if buf.is_empty() {
            return Ok(0);
        }
        let mut ov = OVERLAPPED {
            hEvent: self.write_ev.0,
            ..Default::default()
        };
        // SAFETY: `buf` and `ov` stay alive until the operation completes (waited below).
        let r = unsafe { WriteFile(self.handle.0, Some(buf), None, Some(&mut ov)) };
        let res = match r {
            Ok(()) => wait(&self.handle, &ov),
            Err(e) if is_code(&e, ERROR_IO_PENDING.0) => self.wait_op(&ov),
            Err(e) => Err(win_err(e)),
        };
        match res {
            Err(_) if self.closed.load(Ordering::SeqCst) => Err(io::ErrorKind::BrokenPipe.into()),
            Err(e)
                if matches!(
                    e.raw_os_error(),
                    Some(c) if c == ERROR_BROKEN_PIPE.0 as i32
                        || c == ERROR_PIPE_NOT_CONNECTED.0 as i32
                        || c == ERROR_NO_DATA.0 as i32
                ) =>
            {
                Err(io::ErrorKind::BrokenPipe.into())
            }
            other => other,
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        // Writes complete into the pipe buffer before returning; `FlushFileBuffers` would block
        // until the peer drains it, which could hang a host on a stuck client.
        Ok(())
    }
}
