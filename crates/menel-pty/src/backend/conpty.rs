//! Windows backend: ConPTY (`CreatePseudoConsole`) with a Job Object around the process tree.
//!
//! Design (Microsoft guidance): two anonymous pipes feed the pseudoconsole; input and output are
//! serviced from different threads; the child is created suspended, put into a kill-on-close job
//! and only then resumed, so every descendant belongs to the job; shutdown keeps draining output
//! while `ClosePseudoConsole` runs because that call can block until the output pipe is read.

use std::ffi::c_void;
use std::io;
use std::mem::size_of;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use menel_proc::platform::JobObject;
use windows::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::Storage::FileSystem::{ReadFile, WriteFile};
use windows::Win32::System::Console::{
    COORD, ClosePseudoConsole, CreatePseudoConsole, HPCON, ResizePseudoConsole,
};
use windows::Win32::System::IO::CancelSynchronousIo;
use windows::Win32::System::Pipes::CreatePipe;
use windows::Win32::System::Threading::{
    CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList,
    EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess, INFINITE, InitializeProcThreadAttributeList,
    LPPROC_THREAD_ATTRIBUTE_LIST, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, PROCESS_INFORMATION,
    ResumeThread, STARTF_USESTDHANDLES, STARTUPINFOEXW, TerminateProcess,
    UpdateProcThreadAttribute, WaitForSingleObject,
};
use windows::core::{PCWSTR, PWSTR};

use crate::cmdline::{command_line, env_block};
use crate::{Pty, PtyCommand, PtySize};

pub(crate) const NAME: &str = "conpty";

/// Bytes read from the output pipe per `ReadFile`.
const READ_CHUNK: usize = 32 * 1024;
/// Chunks buffered between the reader thread and the consumer (backpressure beyond this).
const CHANNEL_CHUNKS: usize = 64;
/// Pipe buffer size requested from `CreatePipe`.
const PIPE_BUFFER: u32 = 64 * 1024;
/// Exit code used when the session is killed.
const KILL_EXIT_CODE: u32 = 0xC000_0001;

fn win_err(e: windows::core::Error) -> io::Error {
    io::Error::from_raw_os_error(e.code().0 & 0xFFFF)
}

fn raw(h: &OwnedHandle) -> HANDLE {
    HANDLE(h.as_raw_handle())
}

fn coord(size: PtySize) -> COORD {
    COORD {
        X: size.cols().min(i16::MAX as u16) as i16,
        Y: size.rows().min(i16::MAX as u16) as i16,
    }
}

/// `HPCON` is an opaque kernel-managed token; it is safe to use from any thread.
struct SendHpc(HPCON);
// SAFETY: HPCON is an integer token for a pseudoconsole whose API is thread-safe.
unsafe impl Send for SendHpc {}

/// RAII for a `PROC_THREAD_ATTRIBUTE_LIST` backed by a heap buffer.
struct AttributeList {
    // u64 elements guarantee 8-byte alignment of the list.
    buf: Vec<u64>,
}

impl AttributeList {
    fn with_pseudoconsole(hpc: HPCON) -> io::Result<Self> {
        let mut size = 0usize;
        // SAFETY: the sizing call with a null list is the documented way to query the size; it
        // is expected to fail with ERROR_INSUFFICIENT_BUFFER, which we ignore.
        let _ = unsafe { InitializeProcThreadAttributeList(None, 1, None, &mut size) };
        let mut buf = vec![0u64; size.div_ceil(8)];
        let list = LPPROC_THREAD_ATTRIBUTE_LIST(buf.as_mut_ptr().cast());
        // SAFETY: `buf` is at least `size` bytes, aligned and lives as long as the list.
        unsafe { InitializeProcThreadAttributeList(Some(list), 1, None, &mut size) }
            .map_err(win_err)?;
        let this = Self { buf };
        // SAFETY: the list is initialized; for PSEUDOCONSOLE the value is the HPCON itself and
        // the size is size_of::<HPCON>(), per the ConPTY documentation.
        unsafe {
            UpdateProcThreadAttribute(
                this.list(),
                0,
                PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
                Some(hpc.0 as *const c_void),
                size_of::<HPCON>(),
                None,
                None,
            )
        }
        .map_err(win_err)?;
        Ok(this)
    }

    fn list(&self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        LPPROC_THREAD_ATTRIBUTE_LIST(self.buf.as_ptr().cast_mut().cast())
    }
}

impl Drop for AttributeList {
    fn drop(&mut self) {
        // SAFETY: the list was initialized in `with_pseudoconsole` and is deleted exactly once.
        unsafe { DeleteProcThreadAttributeList(self.list()) };
    }
}

/// Creates an anonymous pipe, returning `(read, write)`.
fn pipe() -> io::Result<(OwnedHandle, OwnedHandle)> {
    let mut r = HANDLE::default();
    let mut w = HANDLE::default();
    // SAFETY: out-pointers are valid; null attributes make the handles non-inheritable.
    unsafe { CreatePipe(&mut r, &mut w, None, PIPE_BUFFER) }.map_err(win_err)?;
    // SAFETY: both handles were just created and are owned by nobody else.
    Ok(unsafe {
        (
            OwnedHandle::from_raw_handle(r.0),
            OwnedHandle::from_raw_handle(w.0),
        )
    })
}

/// Reader thread body: pump the output pipe into the bounded channel until EOF/error.
fn read_loop(pipe: OwnedHandle, tx: SyncSender<Vec<u8>>) {
    let mut buf = vec![0u8; READ_CHUNK];
    loop {
        let mut n = 0u32;
        // SAFETY: `buf` and `n` are valid for the call; the pipe handle is owned by this thread.
        let res = unsafe { ReadFile(raw(&pipe), Some(&mut buf), Some(&mut n), None) };
        if res.is_err() || n == 0 {
            return; // broken pipe after ClosePseudoConsole (or cancelled I/O)
        }
        if tx.send(buf[..n as usize].to_vec()).is_err() {
            return; // consumer gone
        }
    }
}

/// A child process hosted in a Windows pseudoconsole.
///
/// All `Pty` methods take `&self` and are safe to call from different threads.
pub struct ConPty {
    hpc: Option<SendHpc>,
    process: OwnedHandle,
    pid: u32,
    job: Option<JobObject>,
    input: Option<OwnedHandle>,
    /// Handed out once by `take_output`; the `Mutex` keeps the type `Sync` without `unsafe`.
    rx: Mutex<Option<Receiver<Vec<u8>>>>,
    reader: Option<JoinHandle<()>>,
}

impl ConPty {
    /// Spawns `cmd` attached to a new pseudoconsole of `size`.
    ///
    /// The process starts suspended, joins a kill-on-close job and is then resumed.
    pub fn spawn(cmd: &PtyCommand, size: PtySize) -> io::Result<Self> {
        let (in_read, in_write) = pipe()?;
        let (out_read, out_write) = pipe()?;

        // SAFETY: the pipe handles are valid; the call duplicates what it needs.
        let hpc = unsafe { CreatePseudoConsole(coord(size), raw(&in_read), raw(&out_write), 0) }
            .map_err(win_err)?;
        // The pseudoconsole holds its own references to these ends.
        drop(in_read);
        drop(out_write);

        let spawned = Self::create_child(cmd, hpc);
        let (process, pid, job) = match spawned {
            Ok(v) => v,
            Err(e) => {
                // Nothing is attached yet; closing cannot block on a non-existent client, but
                // keep draining like the normal path for safety.
                close_pseudoconsole_draining(hpc, out_read);
                return Err(e);
            }
        };

        let (tx, rx) = sync_channel(CHANNEL_CHUNKS);
        let reader = thread::Builder::new()
            .name("conpty-reader".into())
            .spawn(move || read_loop(out_read, tx))?;

        Ok(Self {
            hpc: Some(SendHpc(hpc)),
            process,
            pid,
            job: Some(job),
            input: Some(in_write),
            rx: Mutex::new(Some(rx)),
            reader: Some(reader),
        })
    }

    fn create_child(cmd: &PtyCommand, hpc: HPCON) -> io::Result<(OwnedHandle, u32, JobObject)> {
        let attrs = AttributeList::with_pseudoconsole(hpc)?;
        let mut si = STARTUPINFOEXW::default();
        si.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        si.lpAttributeList = attrs.list();
        // Without this, a console child can inherit OUR redirected std handles and bypass the
        // pseudoconsole; INVALID_HANDLE_VALUE makes it use the pseudoconsole's.
        si.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        si.StartupInfo.hStdInput = INVALID_HANDLE_VALUE;
        si.StartupInfo.hStdOutput = INVALID_HANDLE_VALUE;
        si.StartupInfo.hStdError = INVALID_HANDLE_VALUE;

        let mut cmdline = command_line(&cmd.program, &cmd.args);
        let env = (!cmd.env.is_empty()).then(|| {
            let base = std::env::vars_os()
                .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)));
            env_block(base, &cmd.env)
        });
        let cwd: Option<Vec<u16>> = cmd.cwd.as_ref().map(|p| {
            use std::os::windows::ffi::OsStrExt;
            p.as_os_str().encode_wide().chain(Some(0)).collect()
        });

        let job = JobObject::kill_on_close()?;
        let mut pi = PROCESS_INFORMATION::default();
        // SAFETY: all pointers (command line, env block, cwd, startup info, attribute list)
        // outlive the call; the command line buffer is mutable as CreateProcessW requires.
        unsafe {
            CreateProcessW(
                PCWSTR::null(),
                Some(PWSTR(cmdline.as_mut_ptr())),
                None,
                None,
                false,
                CREATE_SUSPENDED | EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT,
                env.as_ref().map(|e| e.as_ptr().cast::<c_void>()),
                cwd.as_ref().map_or(PCWSTR::null(), |c| PCWSTR(c.as_ptr())),
                &si.StartupInfo,
                &mut pi,
            )
        }
        .map_err(win_err)?;
        // SAFETY: CreateProcessW returned two fresh handles that we now own.
        let (process, thread) = unsafe {
            (
                OwnedHandle::from_raw_handle(pi.hProcess.0),
                OwnedHandle::from_raw_handle(pi.hThread.0),
            )
        };

        let setup = job.assign(raw(&process)).and_then(|()| {
            // SAFETY: valid thread handle of the suspended primary thread.
            let prev = unsafe { ResumeThread(raw(&thread)) };
            if prev == u32::MAX {
                Err(io::Error::last_os_error())
            } else {
                Ok(())
            }
        });
        if let Err(e) = setup {
            // SAFETY: valid process handle; the child never ran, so killing it is harmless.
            let _ = unsafe { TerminateProcess(raw(&process), 1) };
            return Err(e);
        }
        Ok((process, pi.dwProcessId, job))
    }

    /// Shuts the session down, draining and discarding any remaining output. Equivalent to
    /// dropping, but kept explicit for callers that want to time or sequence it.
    pub fn close(mut self) -> io::Result<()> {
        self.shutdown();
        Ok(())
    }

    /// Idempotent teardown used by `close` and `Drop`.
    fn shutdown(&mut self) {
        // 1. Kill the tree so nothing keeps producing output or holding the console.
        if let Some(job) = self.job.take() {
            let _ = job.terminate(KILL_EXIT_CODE);
            drop(job); // kill-on-close as a second line of defense
        }
        // 2. Close the pseudoconsole on a helper thread while this thread drains the channel
        //    (ClosePseudoConsole can block until the output pipe is read).
        if let Some(SendHpc(hpc)) = self.hpc.take() {
            let closer = thread::spawn(move || {
                let hpc = SendHpc(hpc);
                // SAFETY: the handle came from CreatePseudoConsole and is closed exactly once.
                unsafe { ClosePseudoConsole(hpc.0) };
            });
            let deadline = Instant::now() + Duration::from_secs(10);
            let mut done_at: Option<Instant> = None;
            loop {
                // If the consumer took the receiver it keeps draining (or dropped it, which
                // ends the reader); only an untaken receiver is drained here.
                match self.drain_step(Duration::from_millis(5)) {
                    Some(RecvTimeoutError::Disconnected) => break,
                    Some(RecvTimeoutError::Timeout) | None => {}
                }
                if self.reader.as_ref().is_none_or(|r| r.is_finished()) {
                    break; // pipe broken: nothing left to drain
                }
                if closer.is_finished() {
                    let t = *done_at.get_or_insert_with(Instant::now);
                    // After the close returns the pipe must break promptly; otherwise cancel the
                    // blocked read so the join below cannot hang.
                    if t.elapsed() > Duration::from_secs(2) {
                        self.cancel_reader();
                        break;
                    }
                }
                if Instant::now() > deadline {
                    break; // give up rather than deadlock; the closer thread is detached
                }
            }
            if closer.is_finished() {
                let _ = closer.join();
            }
        }
        // 3. Join the reader (keep draining in case it is blocked on a full channel).
        if let Some(reader) = self.reader.take() {
            while !reader.is_finished() {
                self.drain_step(Duration::ZERO);
                thread::sleep(Duration::from_millis(1));
            }
            let _ = reader.join();
        }
        // 4. Remaining handles (input pipe, process) close via OwnedHandle::drop.
        self.input = None;
    }

    /// Discards one chunk of an untaken output receiver, waiting up to `wait`. `None` when a
    /// chunk was discarded or the receiver was taken (then this only sleeps for `wait`).
    fn drain_step(&self, wait: Duration) -> Option<RecvTimeoutError> {
        let guard = self.rx.lock().unwrap();
        match guard.as_ref() {
            Some(rx) => rx.recv_timeout(wait).err(),
            None => {
                drop(guard);
                thread::sleep(wait);
                None
            }
        }
    }

    fn cancel_reader(&self) {
        if let Some(r) = &self.reader {
            // SAFETY: the thread handle is valid while the JoinHandle lives.
            let _ = unsafe { CancelSynchronousIo(HANDLE(r.as_raw_handle())) };
        }
    }
}

/// Used only on the spawn error path, where no `ConPty` exists yet.
fn close_pseudoconsole_draining(hpc: HPCON, out_read: OwnedHandle) {
    let (tx, rx) = sync_channel::<Vec<u8>>(CHANNEL_CHUNKS);
    let reader = thread::spawn(move || read_loop(out_read, tx));
    let hpc = SendHpc(hpc);
    let closer = thread::spawn(move || {
        let hpc = hpc;
        // SAFETY: closed exactly once.
        unsafe { ClosePseudoConsole(hpc.0) };
    });
    while rx.recv().is_ok() {}
    let _ = closer.join();
    let _ = reader.join();
}

impl Drop for ConPty {
    fn drop(&mut self) {
        self.shutdown();
    }
}

impl Pty for ConPty {
    fn take_output(&self) -> Option<Receiver<Vec<u8>>> {
        self.rx.lock().unwrap().take()
    }

    fn write_all(&self, mut data: &[u8]) -> io::Result<()> {
        let input = self
            .input
            .as_ref()
            .ok_or_else(|| io::Error::from(io::ErrorKind::BrokenPipe))?;
        while !data.is_empty() {
            let mut n = 0u32;
            // SAFETY: `data` and `n` are valid for the call; the handle is open while `self` is.
            unsafe { WriteFile(raw(input), Some(data), Some(&mut n), None) }.map_err(win_err)?;
            if n == 0 {
                return Err(io::Error::from(io::ErrorKind::WriteZero));
            }
            data = &data[n as usize..];
        }
        Ok(())
    }

    fn resize(&self, size: PtySize) -> io::Result<()> {
        let hpc = self
            .hpc
            .as_ref()
            .ok_or_else(|| io::Error::from(io::ErrorKind::BrokenPipe))?;
        // SAFETY: the pseudoconsole is open while `self` is.
        unsafe { ResizePseudoConsole(hpc.0, coord(size)) }.map_err(win_err)
    }

    fn child_id(&self) -> u32 {
        self.pid
    }

    fn wait(&self) -> io::Result<u32> {
        // SAFETY: valid process handle.
        let r = unsafe { WaitForSingleObject(raw(&self.process), INFINITE) };
        if r != WAIT_OBJECT_0 {
            return Err(io::Error::last_os_error());
        }
        self.exit_code()
    }

    fn try_wait(&self) -> io::Result<Option<u32>> {
        // SAFETY: valid process handle.
        let r = unsafe { WaitForSingleObject(raw(&self.process), 0) };
        if r == WAIT_TIMEOUT {
            Ok(None)
        } else if r == WAIT_OBJECT_0 {
            self.exit_code().map(Some)
        } else {
            Err(io::Error::last_os_error())
        }
    }

    fn kill(&self) -> io::Result<()> {
        match &self.job {
            Some(job) => job.terminate(KILL_EXIT_CODE),
            None => Ok(()),
        }
    }
}

impl ConPty {
    fn exit_code(&self) -> io::Result<u32> {
        let mut code = 0u32;
        // SAFETY: valid process handle and out-pointer.
        unsafe { GetExitCodeProcess(raw(&self.process), &mut code) }.map_err(win_err)?;
        Ok(code)
    }
}
