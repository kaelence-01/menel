//! Windows: Job Objects.
//!
//! A [`JobObject`] groups a session's processes so the whole tree can be terminated at once.
//! With the kill-on-close limit, dropping the job (or the owning process dying) kills every
//! member, including descendants created after the assignment.

use std::io;
use std::mem::size_of;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

use ::windows::Win32::Foundation::HANDLE;
use ::windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject,
};

pub(super) const MECHANISM: &str = "job-objects";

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn job_can_be_created_and_terminated_empty() {
        let job = JobObject::kill_on_close().unwrap();
        job.terminate(1).unwrap();
    }
}
