//! Bursty output: groups of lines separated by pauses.

use std::io::{self, Write};
use std::thread;
use std::time::Duration;

use super::super::fixture_line;

/// Writes `bursts` bursts of `burst_lines` plain fixture lines each, with one continuous
/// sequence across bursts. Flushes after each burst and sleeps `pause` between bursts (not
/// after the last). Returns the number of lines written.
pub fn write_bursts<W: Write>(
    out: &mut W,
    bursts: u64,
    burst_lines: u64,
    width: usize,
    pause: Duration,
) -> io::Result<u64> {
    let mut seq = 0u64;
    for b in 0..bursts {
        for _ in 0..burst_lines {
            writeln!(out, "{}", fixture_line(seq, width))?;
            seq += 1;
        }
        out.flush()?;
        if b + 1 < bursts && !pause.is_zero() {
            thread::sleep(pause);
        }
    }
    Ok(seq)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{find_gaps, parse_seq};

    #[test]
    fn sequence_is_contiguous_across_bursts() {
        let mut buf = Vec::new();
        let n = write_bursts(&mut buf, 4, 5, 30, Duration::ZERO).unwrap();
        assert_eq!(n, 20);
        let text = String::from_utf8(buf).unwrap();
        let seqs: Vec<u64> = text.lines().filter_map(parse_seq).collect();
        assert_eq!(seqs.len(), 20);
        assert_eq!(seqs[0], 0);
        assert!(find_gaps(seqs).is_empty());
    }

    #[test]
    fn pause_applies_between_bursts_only() {
        let mut buf = Vec::new();
        let t = std::time::Instant::now();
        write_bursts(&mut buf, 3, 1, 20, Duration::from_millis(30)).unwrap();
        let e = t.elapsed();
        assert!(e >= Duration::from_millis(55) && e < Duration::from_millis(500));
    }
}
