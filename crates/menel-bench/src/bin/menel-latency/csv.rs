//! CSV output formatting.

/// Column header line (without trailing newline).
pub const HEADER: &str = "iteration,latency_ms,status";

/// Outcome of one iteration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Echo detected and the baseline was restored.
    Ok,
    /// No echo within the timeout.
    Timeout,
    /// Echo detected but the region never returned to the baseline.
    RestoreFail,
    /// Region changed by itself before the key was sent; iteration skipped.
    Unstable,
}

impl Status {
    /// Name used in the CSV.
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Ok => "ok",
            Status::Timeout => "timeout",
            Status::RestoreFail => "restore_fail",
            Status::Unstable => "unstable",
        }
    }
}

/// Run metadata written as leading comment lines.
#[derive(Debug, Clone)]
pub struct Meta {
    /// Refresh rate of the monitor holding the target window.
    pub monitor_hz: u32,
    /// Target window title.
    pub window_title: String,
    /// Target window class name.
    pub window_class: String,
    /// Measurement region `x,y,w,h` in screen pixels.
    pub region: (i32, i32, usize, usize),
    /// Requested iteration count.
    pub iterations: usize,
}

/// Replaces line breaks so a value cannot break the comment line.
fn one_line(s: &str) -> String {
    s.replace(['\r', '\n'], " ")
}

/// Comment lines plus the column header, each terminated by a newline.
pub fn preamble(m: &Meta) -> String {
    let (x, y, w, h) = m.region;
    format!(
        "# tool=menel-latency\n# method=sendinput+gdi-bitblt+qpc\n# monitor_hz={}\n# window_title={}\n# window_class={}\n# region={x},{y},{w},{h}\n# iterations={}\n{HEADER}\n",
        m.monitor_hz,
        one_line(&m.window_title),
        one_line(&m.window_class),
        m.iterations
    )
}

/// One data row (without trailing newline); latency has 3 decimals, empty when `None`.
pub fn row(iteration: usize, latency_ms: Option<f64>, status: Status) -> String {
    let lat = latency_ms.map(|v| format!("{v:.3}")).unwrap_or_default();
    format!("{iteration},{lat},{}", status.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows() {
        assert_eq!(row(1, Some(12.3456), Status::Ok), "1,12.346,ok");
        assert_eq!(row(2, None, Status::Timeout), "2,,timeout");
        assert_eq!(
            row(3, Some(1.0), Status::RestoreFail),
            "3,1.000,restore_fail"
        );
    }

    #[test]
    fn preamble_layout() {
        let m = Meta {
            monitor_hz: 144,
            window_title: "a\nb".into(),
            window_class: "Cls".into(),
            region: (10, -20, 30, 40),
            iterations: 60,
        };
        let p = preamble(&m);
        let lines: Vec<&str> = p.lines().collect();
        assert_eq!(lines[0], "# tool=menel-latency");
        assert_eq!(lines[1], "# method=sendinput+gdi-bitblt+qpc");
        assert_eq!(lines[2], "# monitor_hz=144");
        assert_eq!(lines[3], "# window_title=a b");
        assert_eq!(lines[4], "# window_class=Cls");
        assert_eq!(lines[5], "# region=10,-20,30,40");
        assert_eq!(lines[6], "# iterations=60");
        assert_eq!(lines[7], HEADER);
        assert_eq!(lines.len(), 8);
    }
}
