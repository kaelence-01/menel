//! CSV output: header and row formatting (RFC 4180 escaping).

use crate::classify::Category;

/// Exact CSV header line (without trailing newline).
pub const HEADER: &str = "t_ms,pid,ppid,name,category,cpu_time_ms,working_set_bytes,private_bytes,io_read_bytes,io_write_bytes";

/// Raw cumulative counters for one process; `None` when unavailable.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counters {
    /// Cumulative user+kernel CPU time in milliseconds.
    pub cpu_time_ms: Option<u64>,
    /// Working set (resident) bytes.
    pub working_set_bytes: Option<u64>,
    /// Private bytes (commit on Windows, private pages on Linux).
    pub private_bytes: Option<u64>,
    /// Cumulative bytes read.
    pub io_read_bytes: Option<u64>,
    /// Cumulative bytes written.
    pub io_write_bytes: Option<u64>,
}

/// Quotes a field if it contains a comma, quote or line break.
pub fn escape(field: &str) -> String {
    if field.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", field.replace('"', "\"\""))
    } else {
        field.to_string()
    }
}

fn opt(v: Option<u64>) -> String {
    v.map(|n| n.to_string()).unwrap_or_default()
}

/// Formats one data row (without trailing newline).
pub fn row(t_ms: u64, pid: u32, ppid: u32, name: &str, cat: Category, c: &Counters) -> String {
    format!(
        "{t_ms},{pid},{ppid},{},{},{},{},{},{},{}",
        escape(name),
        cat.as_str(),
        opt(c.cpu_time_ms),
        opt(c.working_set_bytes),
        opt(c.private_bytes),
        opt(c.io_read_bytes),
        opt(c.io_write_bytes),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_is_exact() {
        assert_eq!(
            HEADER,
            "t_ms,pid,ppid,name,category,cpu_time_ms,working_set_bytes,private_bytes,io_read_bytes,io_write_bytes"
        );
    }

    #[test]
    fn row_with_missing_values() {
        let c = Counters {
            cpu_time_ms: Some(15),
            working_set_bytes: Some(2048),
            ..Counters::default()
        };
        assert_eq!(
            row(500, 7, 1, "a.exe", Category::Shell, &c),
            "500,7,1,a.exe,shell,15,2048,,,"
        );
    }

    #[test]
    fn row_all_empty() {
        assert_eq!(
            row(0, 7, 1, "x", Category::Agent, &Counters::default()),
            "0,7,1,x,agent,,,,,"
        );
    }

    #[test]
    fn escapes_commas_and_quotes() {
        assert_eq!(escape("plain"), "plain");
        assert_eq!(escape("a,b"), "\"a,b\"");
        assert_eq!(escape("say \"hi\""), "\"say \"\"hi\"\"\"");
        assert_eq!(
            row(1, 2, 3, "a,b", Category::Terminal, &Counters::default()),
            "1,2,3,\"a,b\",terminal,,,,,"
        );
    }
}
