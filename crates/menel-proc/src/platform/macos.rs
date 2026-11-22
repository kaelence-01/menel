//! macOS: process groups + libproc. Inspection is not implemented yet.

use std::io;

use crate::{ProcEntry, ProcSample};

pub(super) const MECHANISM: &str = "process-groups+libproc";

pub(super) fn snapshot() -> io::Result<Vec<ProcEntry>> {
    Err(super::unsupported())
}

pub(super) fn sample(_pid: u32) -> io::Result<ProcSample> {
    Err(super::unsupported())
}
