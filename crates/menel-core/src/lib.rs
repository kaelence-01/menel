//! Terminal engine boundary.
//!
//! Responsibility: the [`TerminalEngine`] trait, the seam that will wrap `alacritty_terminal`
//! (ADR-003) in M3 so the rest of MENEL never depends on the VT parser directly.
//!
//! OS-specific code: NOT allowed (ADR-006). This crate is OS-agnostic.
#![forbid(unsafe_code)]

/// A terminal emulation engine: consumes PTY output and exposes the resulting screen.
// DRAFT(M3): snapshot will grow cells, attributes, cursor and scrollback.
pub trait TerminalEngine {
    /// Feeds raw bytes produced by the child process.
    fn feed(&mut self, bytes: &[u8]);

    /// Resizes the screen to `cols` x `rows`.
    fn resize(&mut self, cols: u16, rows: u16);

    /// Snapshot of the visible text, one string per line.
    fn visible_lines(&self) -> Vec<String>;
}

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

    /// Current `(cols, rows)` as last set by [`TerminalEngine::resize`].
    pub fn size(&self) -> (u16, u16) {
        self.size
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

    fn visible_lines(&self) -> Vec<String> {
        self.lines.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stores_fed_lines() {
        let mut e = NullEngine::new();
        e.feed(b"hello\nworld");
        assert_eq!(e.visible_lines(), ["hello", "world"]);
    }

    #[test]
    fn continues_partial_line_across_feeds() {
        let mut e = NullEngine::new();
        e.feed(b"foo");
        e.feed(b"bar\nbaz");
        assert_eq!(e.visible_lines(), ["foobar", "baz"]);
    }

    #[test]
    fn records_resize() {
        let mut e = NullEngine::new();
        e.resize(120, 30);
        assert_eq!(e.size(), (120, 30));
    }
}
