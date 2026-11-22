//! Text helpers for consumers of PTY output.

/// Incremental UTF-8 decoder: multi-byte sequences split across reads are carried over to the
/// next [`push`](Utf8Decoder::push); invalid bytes become U+FFFD.
#[derive(Debug, Default)]
pub struct Utf8Decoder {
    pending: Vec<u8>,
}

impl Utf8Decoder {
    /// Creates an empty decoder.
    pub fn new() -> Self {
        Self::default()
    }

    /// Decodes `bytes` (after any carried-over prefix) and returns the completed text.
    pub fn push(&mut self, bytes: &[u8]) -> String {
        self.pending.extend_from_slice(bytes);
        let mut out = String::new();
        let mut rest: &[u8] = &self.pending;
        loop {
            match std::str::from_utf8(rest) {
                Ok(s) => {
                    out.push_str(s);
                    rest = &[];
                    break;
                }
                Err(e) => {
                    let (valid, after) = rest.split_at(e.valid_up_to());
                    out.push_str(std::str::from_utf8(valid).unwrap_or_default());
                    match e.error_len() {
                        Some(n) => {
                            out.push('\u{FFFD}');
                            rest = &after[n..];
                        }
                        None => {
                            rest = after;
                            break;
                        }
                    }
                }
            }
        }
        self.pending = rest.to_vec();
        out
    }

    /// Flushes a trailing incomplete sequence (if any) as U+FFFD.
    pub fn finish(&mut self) -> String {
        if self.pending.is_empty() {
            String::new()
        } else {
            self.pending.clear();
            "\u{FFFD}".to_string()
        }
    }
}

/// Removes CSI, OSC and other ESC sequences from `text`. A diagnostic helper (spikes, tests): it
/// is not a terminal emulator and does not interpret what the sequences mean.
pub fn strip_vt(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut it = text.chars().peekable();
    while let Some(c) = it.next() {
        if c != '\x1b' {
            out.push(c);
            continue;
        }
        match it.next() {
            // CSI: parameters/intermediates then a final byte in 0x40..=0x7E.
            Some('[') => {
                for n in it.by_ref() {
                    if ('\x40'..='\x7e').contains(&n) {
                        break;
                    }
                }
            }
            // OSC / DCS / APC / PM / SOS: until BEL or ST (ESC \).
            Some(']' | 'P' | '_' | '^' | 'X') => {
                while let Some(n) = it.next() {
                    if n == '\x07' {
                        break;
                    }
                    if n == '\x1b' {
                        it.next();
                        break;
                    }
                }
            }
            // Two-character sequences, or ESC followed by intermediates and a final byte.
            Some(i) if ('\x20'..='\x2f').contains(&i) => {
                for n in it.by_ref() {
                    if ('\x30'..='\x7e').contains(&n) {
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
    fn decodes_split_multibyte_sequences() {
        let bytes = "ñandú 日本語 🦀".as_bytes();
        for split in 0..=bytes.len() {
            let mut d = Utf8Decoder::new();
            let mut s = d.push(&bytes[..split]);
            s.push_str(&d.push(&bytes[split..]));
            s.push_str(&d.finish());
            assert_eq!(s, "ñandú 日本語 🦀", "split at {split}");
        }
    }

    #[test]
    fn decodes_byte_at_a_time() {
        let mut d = Utf8Decoder::new();
        let mut s = String::new();
        for b in "a🦀é".as_bytes() {
            s.push_str(&d.push(&[*b]));
        }
        assert_eq!(s, "a🦀é");
    }

    #[test]
    fn invalid_bytes_become_replacement() {
        let mut d = Utf8Decoder::new();
        assert_eq!(d.push(b"a\xffb"), "a\u{FFFD}b");
        assert_eq!(d.push(b"\xf0\x9f"), "");
        assert_eq!(d.finish(), "\u{FFFD}");
        assert_eq!(d.finish(), "");
    }

    #[test]
    fn invalid_continuation_after_lead_is_replaced() {
        let mut d = Utf8Decoder::new();
        assert_eq!(d.push(b"\xe6\x97"), "");
        assert_eq!(d.push(b"x"), "\u{FFFD}x");
    }

    #[test]
    fn strips_csi_osc_and_charset_sequences() {
        let t = "\x1b[?25l\x1b[2J\x1b[Hhello\x1b]0;title\x07 wo\x1b]8;;u\x1b\\rld\x1b(B\x1b[38;5;1mX\x1b[m";
        assert_eq!(strip_vt(t), "hello world".to_string() + "X");
    }
}
