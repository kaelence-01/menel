use crate::{EngineEvent, TerminalEngine};

/// Trivial test double: treats input as UTF-8 text split on `\n`, with no VT parsing.
#[derive(Debug, Default)]
pub struct NullEngine {
    lines: Vec<String>,
    size: (u16, u16),
}

impl NullEngine {
    /// Creates an empty engine.
    pub fn new() -> Self {
        Self::default()
    }
}

impl TerminalEngine for NullEngine {
    fn feed(&mut self, bytes: &[u8]) {
        let text = String::from_utf8_lossy(bytes);
        for (i, part) in text.split('\n').enumerate() {
            if i == 0 {
                match self.lines.last_mut() {
                    Some(last) => last.push_str(part),
                    None => self.lines.push(part.to_string()),
                }
            } else {
                self.lines.push(part.to_string());
            }
        }
    }

    fn resize(&mut self, cols: u16, rows: u16) {
        self.size = (cols, rows);
    }

    fn size(&self) -> (u16, u16) {
        self.size
    }

    fn snapshot_text(&self) -> Vec<String> {
        self.lines.clone()
    }

    /// The lines joined with CRLF, no attributes.
    fn snapshot_vt(&self) -> Vec<u8> {
        self.lines.join("\r\n").into_bytes()
    }

    fn title(&self) -> Option<String> {
        None
    }

    fn alt_screen(&self) -> bool {
        false
    }

    fn cursor(&self) -> (u16, u16) {
        let row = self.lines.len().saturating_sub(1);
        let col = self.lines.last().map_or(0, |l| l.chars().count());
        (col as u16, row as u16)
    }

    fn drain_events(&mut self) -> Vec<EngineEvent> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stores_fed_lines() {
        let mut e = NullEngine::new();
        e.feed(b"hello\nworld");
        assert_eq!(e.snapshot_text(), ["hello", "world"]);
        assert_eq!(e.cursor(), (5, 1));
    }

    #[test]
    fn continues_partial_line_across_feeds() {
        let mut e = NullEngine::new();
        e.feed(b"foo");
        e.feed(b"bar\nbaz");
        assert_eq!(e.snapshot_text(), ["foobar", "baz"]);
        assert_eq!(e.snapshot_vt(), b"foobar\r\nbaz");
    }

    #[test]
    fn records_resize() {
        let mut e = NullEngine::new();
        e.resize(120, 30);
        assert_eq!(e.size(), (120, 30));
        assert!(e.drain_events().is_empty());
        assert!(!e.alt_screen());
        assert_eq!(e.title(), None);
    }
}
