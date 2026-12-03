//! Windows: Job Objects.
//!
//! A [`JobObject`] groups a session's processes so the whole tree can be terminated at once.
//! With the kill-on-close limit, dropping the job (or the owning process dying) kills every
//! member, including descendants created after the assignment.

use std::io;
use std::mem::size_of;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

use crate::{ProcEntry, ProcSample};

use ::windows::Wdk::System::Threading::{NtQueryInformationProcess, PROCESSINFOCLASS};
use ::windows::Win32::Foundation::{
    CloseHandle, FILETIME, GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE,
    UNICODE_STRING,
};
use ::windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use ::windows::Win32::System::Console::{
    ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE,
    SetStdHandle,
};
use ::windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use ::windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject,
};
use ::windows::Win32::System::ProcessStatus::{
    K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX,
};
use ::windows::Win32::System::Threading::{
    GetProcessIoCounters, GetProcessTimes, IO_COUNTERS, OpenProcess,
    PROCESS_QUERY_LIMITED_INFORMATION,
};

pub(super) const MECHANISM: &str = "job-objects";

/// True when `h` is a usable standard handle (neither null nor `INVALID_HANDLE_VALUE`).
fn is_valid_std(h: ::windows::core::Result<HANDLE>) -> bool {
    matches!(h, Ok(h) if !h.is_invalid() && !h.0.is_null())
}

/// See [`crate::attach_parent_console`].
pub(super) fn attach_parent_console() -> bool {
    // SAFETY: `GetStdHandle` only reads the process's standard-handle table.
    if is_valid_std(unsafe { GetStdHandle(STD_OUTPUT_HANDLE) }) {
        return true;
    }
    // SAFETY: no pointers are involved; it fails when the parent has no console.
    if unsafe { AttachConsole(ATTACH_PARENT_PROCESS) }.is_err() {
        return false;
    }
    let name: Vec<u16> = "CONOUT$\0".encode_utf16().collect();
    // SAFETY: `name` is a NUL-terminated UTF-16 string that outlives the call; the security
    // attributes and template handle are optional and passed as `None`.
    let conout = unsafe {
        CreateFileW(
            ::windows::core::PCWSTR(name.as_ptr()),
            GENERIC_READ.0 | GENERIC_WRITE.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        )
    };
    let Ok(conout) = conout else {
        return true;
    };
    if conout == INVALID_HANDLE_VALUE {
        return true;
    }
    // The handle stays open for the life of the process: it becomes a standard handle.
    // SAFETY: `conout` is a valid console output handle just opened above.
    let _ = unsafe { SetStdHandle(STD_OUTPUT_HANDLE, conout) };
    // SAFETY: as above, read-only query of the standard-handle table.
    if !is_valid_std(unsafe { GetStdHandle(STD_ERROR_HANDLE) }) {
        // SAFETY: `conout` is still valid and is shared by both standard handles.
        let _ = unsafe { SetStdHandle(STD_ERROR_HANDLE, conout) };
    }
    true
}

fn win_err(e: ::windows::core::Error) -> io::Error {
    io::Error::from_raw_os_error(e.code().0 & 0xFFFF)
}

/// RAII wrapper over a Win32 Job Object. Dropping it closes the handle, which kills the tree
/// when the job was created with [`JobObject::kill_on_close`].
#[derive(Debug)]
pub struct JobObject {
    handle: OwnedHandle,
}

impl JobObject {
    /// Creates an unnamed job whose member processes are killed when the job handle closes.
    pub fn kill_on_close() -> io::Result<Self> {
        // SAFETY: null attributes and name are valid; the returned handle is owned by us.
        let raw = unsafe { CreateJobObjectW(None, None) }.map_err(win_err)?;
        // SAFETY: `raw` is a freshly created, valid handle that nothing else owns.
        let handle = unsafe { OwnedHandle::from_raw_handle(raw.0) };

        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: `info` is a live, correctly sized JOBOBJECT_EXTENDED_LIMIT_INFORMATION and
        // the handle is a valid job handle.
        unsafe {
            SetInformationJobObject(
                HANDLE(handle.as_raw_handle()),
                JobObjectExtendedLimitInformation,
                std::ptr::from_ref(&info).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        }
        .map_err(win_err)?;
        Ok(Self { handle })
    }

    /// Assigns a process (handle needs `PROCESS_SET_QUOTA | PROCESS_TERMINATE`) to the job.
    /// Descendants it creates afterwards join the job automatically.
    pub fn assign(&self, process: HANDLE) -> io::Result<()> {
        // SAFETY: both handles are valid for the duration of the call.
        unsafe { AssignProcessToJobObject(HANDLE(self.handle.as_raw_handle()), process) }
            .map_err(win_err)
    }

    /// Terminates every process in the job with `exit_code`.
    pub fn terminate(&self, exit_code: u32) -> io::Result<()> {
        // SAFETY: the job handle is valid while `self` lives.
        unsafe { TerminateJobObject(HANDLE(self.handle.as_raw_handle()), exit_code) }
            .map_err(win_err)
    }
}

/// Owned process handle opened with `PROCESS_QUERY_LIMITED_INFORMATION`.
struct Process(HANDLE);

impl Process {
    fn open(pid: u32) -> io::Result<Self> {
        // SAFETY: plain Win32 call; the returned handle is owned by `Process`.
        unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }
            .map(Self)
            .map_err(win_err)
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: the handle is owned and closed exactly once.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

fn ft_100ns(ft: &FILETIME) -> u64 {
    (u64::from(ft.dwHighDateTime) << 32) | u64::from(ft.dwLowDateTime)
}

/// `(creation time in 100 ns FILETIME units, kernel + user time in 100 ns units)`.
fn process_times(h: HANDLE) -> io::Result<(u64, u64)> {
    let (mut create, mut exit, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    // SAFETY: `h` is a valid process handle; all out-pointers reference live locals.
    unsafe { GetProcessTimes(h, &mut create, &mut exit, &mut kernel, &mut user) }
        .map_err(win_err)?;
    Ok((ft_100ns(&create), ft_100ns(&kernel) + ft_100ns(&user)))
}

/// `ProcessCommandLineInformation` (Windows 8.1+), readable with limited query rights.
const PROCESS_COMMAND_LINE_INFORMATION: PROCESSINFOCLASS = PROCESSINFOCLASS(60);

/// Reads the full command line of a process, if the caller may query it.
fn command_line(h: HANDLE) -> Option<String> {
    // Buffer of u64 for the 8-byte alignment of the leading UNICODE_STRING.
    let mut buf = vec![0u64; 256];
    for _ in 0..2 {
        let mut needed = 0u32;
        // SAFETY: `buf` is valid for `len` bytes and `needed` is a live out-pointer.
        let status = unsafe {
            NtQueryInformationProcess(
                h,
                PROCESS_COMMAND_LINE_INFORMATION,
                buf.as_mut_ptr().cast(),
                (buf.len() * 8) as u32,
                &mut needed,
            )
        };
        if status.is_ok() {
            // SAFETY: on success the buffer starts with a UNICODE_STRING whose Buffer points
            // into the same allocation, `Length` bytes long (UTF-16, no terminator needed).
            let us = unsafe { &*buf.as_ptr().cast::<UNICODE_STRING>() };
            let units = usize::from(us.Length) / 2;
            if us.Buffer.is_null() {
                return None;
            }
            // SAFETY: see above; alignment of the UTF-16 data is 2 or better.
            let wide = unsafe { std::slice::from_raw_parts(us.Buffer.0, units) };
            return Some(String::from_utf16_lossy(wide));
        }
        // Too small: grow to the size the kernel asked for and retry once.
        if needed as usize > buf.len() * 8 {
            buf = vec![0u64; (needed as usize).div_ceil(8)];
        } else {
            return None;
        }
    }
    None
}

pub(super) fn snapshot() -> io::Result<Vec<ProcEntry>> {
    // SAFETY: plain Win32 call with valid flags; the handle is closed below.
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }.map_err(win_err)?;
    let mut out = Vec::new();
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    // SAFETY: `snap` is a valid snapshot handle and `entry.dwSize` is initialised.
    let mut ok = unsafe { Process32FirstW(snap, &mut entry) }.is_ok();
    while ok {
        let len = entry
            .szExeFile
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(entry.szExeFile.len());
        let pid = entry.th32ProcessID;
        // Start time and argv need a handle; protected processes and other users' processes
        // may refuse, in which case the entry degrades to start_time 0 / argv None.
        let (start_time, argv) = match Process::open(pid) {
            Ok(p) => (
                process_times(p.0).map_or(0, |(c, _)| c),
                command_line(p.0).map(|c| super::winargs::parse(&c)),
            ),
            Err(_) => (0, None),
        };
        out.push(ProcEntry {
            pid,
            ppid: entry.th32ParentProcessID,
            name: String::from_utf16_lossy(&entry.szExeFile[..len]),
            argv,
            start_time,
        });
        // SAFETY: same handle and entry as above.
        ok = unsafe { Process32NextW(snap, &mut entry) }.is_ok();
    }
    // SAFETY: `snap` is owned and not closed yet.
    unsafe {
        let _ = CloseHandle(snap);
    }
    Ok(out)
}

pub(super) fn sample(pid: u32) -> io::Result<ProcSample> {
    let p = Process::open(pid)?;
    let (_, cpu_100ns) = process_times(p.0)?;

    let mut mem = PROCESS_MEMORY_COUNTERS_EX {
        cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
        ..Default::default()
    };
    // SAFETY: `mem` is a live PROCESS_MEMORY_COUNTERS_EX whose layout starts with
    // PROCESS_MEMORY_COUNTERS, and `cb` holds its real size.
    let ok = unsafe { K32GetProcessMemoryInfo(p.0, std::ptr::from_mut(&mut mem).cast(), mem.cb) };
    if !ok.as_bool() {
        return Err(io::Error::last_os_error());
    }

    let mut io = IO_COUNTERS::default();
    // SAFETY: `p.0` is valid and `io` is a live IO_COUNTERS.
    let io_ok = unsafe { GetProcessIoCounters(p.0, &mut io) }.is_ok();
    Ok(ProcSample {
        cpu_ms: cpu_100ns / 10_000,
        rss_bytes: mem.WorkingSetSize as u64,
        private_bytes: Some(mem.PrivateUsage as u64),
        io_read_bytes: io_ok.then_some(io.ReadTransferCount),
        io_write_bytes: io_ok.then_some(io.WriteTransferCount),
    })
}

/// `ShellExecuteW` reports success with a value above 32; anything lower is an error code.
const SHELL_EXECUTE_MAX_ERROR: isize = 32;

pub(super) fn open_url(url: &str) -> io::Result<()> {
    use ::windows::Win32::UI::Shell::ShellExecuteW;
    use ::windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use ::windows::core::{PCWSTR, w};

    let wide: Vec<u16> = url.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: `wide` is NUL-terminated and outlives the call; the verb is a static wide string
    // and the remaining string arguments are null, which the API accepts.
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(wide.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    let code = result.0 as isize;
    if code <= SHELL_EXECUTE_MAX_ERROR {
        return Err(io::Error::other(format!(
            "ShellExecuteW failed with code {code}"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_has_self_with_argv_and_sample_works() {
        let me = std::process::id();
        let snap = snapshot().unwrap();
        let e = snap.iter().find(|e| e.pid == me).expect("self in snapshot");
        assert!(e.start_time > 0);
        assert!(
            e.argv.as_ref().is_some_and(|a| !a.is_empty()),
            "argv: {:?}",
            e.argv
        );
        let s = sample(me).unwrap();
        assert!(s.rss_bytes > 0);
        assert!(s.private_bytes.is_some());
    }

    #[test]
    fn job_can_be_created_and_terminated_empty() {
        let job = JobObject::kill_on_close().unwrap();
        job.terminate(1).unwrap();
    }
}
