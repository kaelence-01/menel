//! ANSI-styled fixture lines.

use super::super::fixture_line;

/// Visible characters per styled segment.
const SEGMENT: usize = 8;
/// Visible width of the unstyled sequence prefix (`"{seq:010} "`).
const PREFIX: usize = 11;

/// SGR foreground code for segment `k`, cycling 30-37 then 90-97.
fn foreground(k: usize) -> usize {
    let i = k % 16;
    if i < 8 { 30 + i } else { 90 + (i - 8) }
}

/// Builds an ANSI-styled fixture line whose visible text equals `fixture_line(seq, width)`.
///
/// The 11-character `"{seq:010} "` prefix is unstyled; the rest is split into segments of 8
/// visible characters (the last may be shorter), each wrapped in SGR styles that cycle through
/// foreground colors (30-37, 90-97), a background (40-47, every third segment), bold, italic and
/// underline, and closed with `ESC [ 0 m`. Deterministic.
pub fn ansi_line(seq: u64, width: usize) -> String {
    let plain = fixture_line(seq, width);
    let (prefix, filler) = plain.split_at(PREFIX.min(plain.len()));
    let mut out = String::with_capacity(plain.len() * 3);
    out.push_str(prefix);
    for (k, chunk) in filler.as_bytes().chunks(SEGMENT).enumerate() {
        let mut sgr = format!("{}", foreground(k));
        if k % 3 == 0 {
            sgr.push_str(&format!(";{}", 40 + (k / 3) % 8));
        }
        if k % 4 == 1 {
            sgr.push_str(";1");
        }
        if k % 5 == 2 {
            sgr.push_str(";3");
        }
        if k % 7 == 3 {
            sgr.push_str(";4");
        }
        out.push_str("\x1b[");
        out.push_str(&sgr);
        out.push('m');
        // The filler is pure ASCII, so byte chunks are valid UTF-8.
        out.push_str(std::str::from_utf8(chunk).unwrap_or_default());
        out.push_str("\x1b[0m");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{parse_seq, strip_ansi};

    #[test]
    fn visible_matches_plain_fixture() {
        for w in [11, 12, 19, 20, 40, 80, 133] {
            let stripped = strip_ansi(&ansi_line(7, w));
            assert_eq!(stripped.len(), fixture_line(7, w).len());
            assert_eq!(stripped, fixture_line(7, w));
            assert_eq!(parse_seq(&stripped), Some(7));
        }
    }

    #[test]
    fn deterministic_and_styled() {
        assert_eq!(ansi_line(3, 60), ansi_line(3, 60));
        let l = ansi_line(3, 60);
        assert!(l.starts_with("0000000003 \x1b["));
        assert!(l.ends_with("\x1b[0m"));
        assert!(l.contains("\x1b[30;40m"));
        assert!(l.contains(";1m") || l.contains(";1;"));
    }

    #[test]
    fn narrow_width_is_prefix_only() {
        assert_eq!(ansi_line(5, 3), "0000000005 ");
    }
}
