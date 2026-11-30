//! Windows sampler: Toolhelp snapshot plus per-process counters.

use crate::classify::ProcInfo;
use crate::csv::Counters;
use ::windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
use ::windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use ::windows::Win32::System::ProcessStatus::{
    K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX,
};
use ::windows::Win32::System::Threading::{
    GetProcessIoCounters, GetProcessTimes, IO_COUNTERS, OpenProcess,
    PROCESS_QUERY_LIMITED_INFORMATION,
};

/// Windows process sampler.
pub struct Sampler;

impl Sampler {
    /// Creates the sampler.
    pub fn new() -> Self {
        Sampler
    }

    /// Snapshots the process table. Returns an empty table if the snapshot fails.
    pub fn table(&mut self) -> Vec<ProcInfo> {
        let mut out = Vec::new();
        // SAFETY: plain Win32 call with valid flags; the returned handle is closed below.
        let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
            return out;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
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
            out.push(ProcInfo {
                pid: entry.th32ProcessID,
                ppid: entry.th32ParentProcessID,
                name: String::from_utf16_lossy(&entry.szExeFile[..len]),
            });
            // SAFETY: same handle and entry as above.
            ok = unsafe { Process32NextW(snap, &mut entry) }.is_ok();
        }
        // SAFETY: `snap` is a handle we own and have not closed yet.
        unsafe {
            let _ = CloseHandle(snap);
        }
        out
    }

    /// Reads the counters for `pid`; every field is `None` if the process cannot be opened.
    pub fn sample(&mut self, pid: u32) -> Counters {
        let mut c = Counters::default();
        // SAFETY: plain Win32 call; the handle is closed before returning.
        let Ok(h) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }) else {
            return c;
        };
        read_counters(h, &mut c);
        // SAFETY: `h` is a handle we own and have not closed yet.
        unsafe {
            let _ = CloseHandle(h);
        }
        c
    }
}

fn ft_100ns(ft: &FILETIME) -> u64 {
    (u64::from(ft.dwHighDateTime) << 32) | u64::from(ft.dwLowDateTime)
}

fn read_counters(h: HANDLE, c: &mut Counters) {
    let (mut create, mut exit, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    // SAFETY: `h` is a valid process handle; all out-pointers reference live locals.
    if unsafe { GetProcessTimes(h, &mut create, &mut exit, &mut kernel, &mut user) }.is_ok() {
        c.cpu_time_ms = Some((ft_100ns(&kernel) + ft_100ns(&user)) / 10_000);
    }

    let mut mem = PROCESS_MEMORY_COUNTERS_EX {
        cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
        ..Default::default()
    };
    // SAFETY: `h` is valid; `mem` is a live PROCESS_MEMORY_COUNTERS_EX whose layout starts with
    // PROCESS_MEMORY_COUNTERS, and `cb` holds its real size.
    let ok = unsafe {
        K32GetProcessMemoryInfo(
            h,
            (&mut mem as *mut PROCESS_MEMORY_COUNTERS_EX).cast(),
            mem.cb,
        )
    };
    if ok.as_bool() {
        c.working_set_bytes = Some(mem.WorkingSetSize as u64);
        c.private_bytes = Some(mem.PrivateUsage as u64);
    }

    let mut io = IO_COUNTERS::default();
    // SAFETY: `h` is valid and `io` is a live IO_COUNTERS.
    if unsafe { GetProcessIoCounters(h, &mut io) }.is_ok() {
        c.io_read_bytes = Some(io.ReadTransferCount);
        c.io_write_bytes = Some(io.WriteTransferCount);
    }
}
