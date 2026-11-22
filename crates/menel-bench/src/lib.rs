//! Benchmark fixtures and probes.
//!
//! Responsibility: deterministic output fixtures (M1) and, later, measurement probes. Capture
//! probes (Windows Graphics Capture, performance counters) will be platform modules here.
//!
//! OS-specific code: ALLOWED here (ADR-006), confined to future platform modules. The fixture
//! code below is OS-agnostic.

pub mod agent_sim;
pub mod fixtures;

/// Width of the zero-padded sequence prefix.
const SEQ_DIGITS: usize = 10;

/// Builds a fixture line `"{seq:010} " + filler`, `width` characters long where possible.
///
/// The filler is deterministic (cycling `a..z`) so output can be compared byte for byte. If
/// `width` is smaller than the prefix, the line is just the prefix and a space.
pub fn fixture_line(seq: u64, width: usize) -> String {
    let mut line = format!("{seq:0SEQ_DIGITS$} ");
    let filler = width.saturating_sub(line.len());
    line.extend((0..filler).map(|i| char::from(b'a' + (i % 26) as u8)));
    line
}

/// Extracts the sequence number from a fixture line, if it has the expected prefix.
pub fn parse_seq(line: &str) -> Option<u64> {
    let prefix = line.get(..SEQ_DIGITS)?;
    if !prefix.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if line.len() > SEQ_DIGITS && line.as_bytes()[SEQ_DIGITS] != b' ' {
        return None;
    }
    prefix.parse().ok()
}

/// Finds gaps in a sequence stream. Returns `(expected, got)` for each discontinuity, where
/// `expected` is `previous + 1` and `got` is the sequence number actually seen.
pub fn find_gaps(seqs: impl IntoIterator<Item = u64>) -> Vec<(u64, u64)> {
    let mut gaps = Vec::new();
    let mut prev: Option<u64> = None;
    for s in seqs {
        if let Some(p) = prev {
            let expected = p.wrapping_add(1);
            if s != expected {
                gaps.push((expected, s));
            }
        }
        prev = Some(s);
    }
    gaps
}

/// Removes ANSI escape sequences from `s`.
///
/// Strips CSI sequences (`ESC [` ... final byte in `0x40..=0x7E`) and OSC sequences (`ESC ]` ...
/// terminated by BEL or `ESC \`). A lone `ESC` followed by anything else is dropped on its own.
/// An unterminated sequence swallows the rest of the input.
pub fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\x1b' {
            out.push(c);
            continue;
        }
        match chars.peek() {
            Some('[') => {
                chars.next();
                for n in chars.by_ref() {
                    if ('\x40'..='\x7e').contains(&n) {
                        break;
                    }
                }
            }
            Some(']') => {
                chars.next();
                while let Some(n) = chars.next() {
                    if n == '\x07' {
                        break;
                    }
                    if n == '\x1b' && chars.peek() == Some(&'\\') {
                        chars.next();
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_has_prefix_and_width() {
        let l = fixture_line(42, 40);
        assert!(l.starts_with("0000000042 "));
        assert_eq!(l.len(), 40);
    }

    #[test]
    fn line_is_deterministic() {
        assert_eq!(fixture_line(1, 30), fixture_line(1, 30));
    }

    #[test]
    fn narrow_width_keeps_prefix() {
        assert_eq!(fixture_line(5, 3), "0000000005 ");
    }

    #[test]
    fn parse_roundtrip() {
        assert_eq!(parse_seq(&fixture_line(123456, 80)), Some(123456));
        assert_eq!(parse_seq("0000000007"), Some(7));
    }

    #[test]
    fn parse_rejects_garbage() {
        assert_eq!(parse_seq("short"), None);
        assert_eq!(parse_seq("00000000x7 abc"), None);
        assert_eq!(parse_seq("0000000007x"), None);
        assert_eq!(parse_seq("é000000007"), None);
    }

    #[test]
    fn gaps_detected() {
        assert!(find_gaps([1, 2, 3]).is_empty());
        assert_eq!(find_gaps([1, 2, 5, 6, 6]), [(3, 5), (7, 6)]);
        assert!(find_gaps(std::iter::empty()).is_empty());
    }

    #[test]
    fn strip_removes_csi() {
        assert_eq!(
            strip_ansi("\x1b[1;31mred\x1b[0m plain\x1b[2K\x1b[10;5H!"),
            "red plain!"
        );
        assert_eq!(strip_ansi("no escapes"), "no escapes");
    }

    #[test]
    fn strip_removes_osc() {
        assert_eq!(strip_ansi("a\x1b]0;title\x07b"), "ab");
        assert_eq!(
            strip_ansi("a\x1b]8;;http://x\x1b\\link\x1b]8;;\x1b\\b"),
            "alinkb"
        );
    }
}
