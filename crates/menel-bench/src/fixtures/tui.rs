//! TUI-style full-screen redraw frames.

use std::fmt::Write;

/// Enters the alternate screen and hides the cursor.
pub const TUI_ENTER: &str = "\x1b[?1049h\x1b[?25l";
/// Shows the cursor and leaves the alternate screen.
pub const TUI_LEAVE: &str = "\x1b[?25h\x1b[?1049l";

/// Builds one full-screen redraw of `rows` x `cols`.
///
/// Starts with cursor home (`ESC [ H`); each row `r` (1-based) is `ESC [ r;1 H`, `ESC [ 2 K` and
/// exactly `cols` visible characters. Row 1 is the status line `"{frame:010} "` padded or
/// truncated to `cols`; other rows are deterministic letters derived from `(frame, row)` in an
/// SGR color, reset at the end of the row. No trailing newline, so the last row never scrolls.
pub fn tui_frame(frame: u64, rows: u16, cols: u16) -> String {
    let cols = usize::from(cols);
    let mut out = String::with_capacity(usize::from(rows) * (cols + 24) + 8);
    out.push_str("\x1b[H");
    for r in 1..=rows {
        // Writing to a String cannot fail.
        let _ = write!(out, "\x1b[{r};1H\x1b[2K");
        if r == 1 {
            let status = format!("{frame:010} ");
            out.extend(status.chars().chain(std::iter::repeat(' ')).take(cols));
        } else {
            let color = 31 + (frame + u64::from(r)) % 7;
            let _ = write!(out, "\x1b[{color}m");
            let base = frame.wrapping_add(u64::from(r).wrapping_mul(7));
            out.extend(
                (0..cols as u64).map(|i| char::from(b'a' + (base.wrapping_add(i) % 26) as u8)),
            );
            out.push_str("\x1b[0m");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{parse_seq, strip_ansi};

    #[test]
    fn starts_with_home_and_positions_every_row() {
        let f = tui_frame(9, 6, 20);
        assert!(f.starts_with("\x1b[H"));
        for r in 1..=6 {
            assert!(f.contains(&format!("\x1b[{r};1H\x1b[2K")));
        }
    }

    #[test]
    fn rows_have_exact_visible_width() {
        let f = tui_frame(123, 5, 20);
        let visible = strip_ansi(&f);
        assert_eq!(visible.len(), 5 * 20);
        assert_eq!(parse_seq(&visible[..20]), Some(123));
    }

    #[test]
    fn status_truncates_and_is_deterministic() {
        assert_eq!(tui_frame(1, 3, 20), tui_frame(1, 3, 20));
        assert_ne!(tui_frame(1, 3, 20), tui_frame(2, 3, 20));
        assert_eq!(strip_ansi(&tui_frame(1, 1, 4)), "0000");
    }
}
