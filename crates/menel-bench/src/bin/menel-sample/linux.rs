//! Linux sampler: reads `/proc`.

use crate::classify::ProcInfo;
use crate::csv::Counters;
use std::fs;
use std::process::Command;

/// Linux process sampler.
pub struct Sampler {
    clk_tck: u64,
}

/// Clock ticks per second, from `getconf CLK_TCK`; falls back to 100 (the value on every
/// mainstream Linux configuration) if the command is missing or its output is unusable.
fn clk_tck() -> u64 {
    Command::new("getconf")
        .arg("CLK_TCK")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .and_then(|s| s.trim().parse::<u64>().ok())
        .filter(|&v| v > 0)
        .unwrap_or(100)
}

/// Splits `/proc/<pid>/stat` into (comm, fields after comm). The comm sits between the first
/// `(` and the LAST `)` because it may itself contain spaces and parentheses.
fn split_stat(stat: &str) -> Option<(&str, Vec<&str>)> {
    let open = stat.find('(')?;
    let close = stat.rfind(')')?;
    if close < open {
        return None;
    }
    let comm = &stat[open + 1..close];
    let rest = stat[close + 1..].split_whitespace().collect();
    Some((comm, rest))
}

/// Parses a stat line into (comm, ppid, utime+stime ticks).
fn parse_stat(stat: &str) -> Option<(String, u32, u64)> {
    let (comm, rest) = split_stat(stat)?;
    // rest[0] = state, rest[1] = ppid, ..., rest[11] = utime, rest[12] = stime
    let ppid = rest.get(1)?.parse().ok()?;
    let utime: u64 = rest.get(11)?.parse().ok()?;
    let stime: u64 = rest.get(12)?.parse().ok()?;
    Some((comm.to_string(), ppid, utime + stime))
}

/// Finds `key:` in a `/proc` key-value text and returns the leading number.
fn field_num(text: &str, key: &str) -> Option<u64> {
    text.lines()
        .find_map(|l| l.strip_prefix(key)?.strip_prefix(':'))
        .and_then(|v| v.split_whitespace().next()?.parse().ok())
}

impl Sampler {
    /// Creates the sampler, resolving CLK_TCK once.
    pub fn new() -> Self {
        Sampler { clk_tck: clk_tck() }
    }

    /// Reads the process table from `/proc`.
    pub fn table(&mut self) -> Vec<ProcInfo> {
        let Ok(dir) = fs::read_dir("/proc") else {
            return Vec::new();
        };
        dir.flatten()
            .filter_map(|e| {
                let pid: u32 = e.file_name().to_str()?.parse().ok()?;
                let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
                let (name, ppid, _) = parse_stat(&stat)?;
                Some(ProcInfo { pid, ppid, name })
            })
            .collect()
    }

    /// Reads the counters for `pid`; unreadable values stay `None`.
    pub fn sample(&mut self, pid: u32) -> Counters {
        let mut c = Counters::default();
        if let Ok(stat) = fs::read_to_string(format!("/proc/{pid}/stat"))
            && let Some((_, _, ticks)) = parse_stat(&stat)
        {
            c.cpu_time_ms = Some(ticks * 1000 / self.clk_tck);
        }
        if let Ok(s) = fs::read_to_string(format!("/proc/{pid}/status")) {
            c.working_set_bytes = field_num(&s, "VmRSS").map(|kb| kb * 1024);
        }
        if let Ok(s) = fs::read_to_string(format!("/proc/{pid}/smaps_rollup")) {
            let clean = field_num(&s, "Private_Clean");
            let dirty = field_num(&s, "Private_Dirty");
            if let (Some(a), Some(b)) = (clean, dirty) {
                c.private_bytes = Some((a + b) * 1024);
            }
        }
        if let Ok(s) = fs::read_to_string(format!("/proc/{pid}/io")) {
            c.io_read_bytes = field_num(&s, "read_bytes");
            c.io_write_bytes = field_num(&s, "write_bytes");
        }
        c
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_comm_with_spaces_and_parens() {
        let line =
            "42 (we (ird) name) S 7 42 42 0 -1 4194560 1 0 0 0 30 12 0 0 20 0 1 0 100 1000 50";
        let (comm, ppid, ticks) = parse_stat(line).unwrap();
        assert_eq!(comm, "we (ird) name");
        assert_eq!(ppid, 7);
        assert_eq!(ticks, 42);
    }

    #[test]
    fn parses_kb_fields() {
        assert_eq!(field_num("VmRSS:\t  1234 kB\n", "VmRSS"), Some(1234));
        assert_eq!(field_num("read_bytes: 99\n", "read_bytes"), Some(99));
        assert_eq!(field_num("x: 1\n", "VmRSS"), None);
    }
}
