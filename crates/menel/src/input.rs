//! Keyboard and paste encoding (xterm sequences). Pure: no windowing types.
//!
//! The app maps winit events to [`Key`] and [`Mods`]; this module turns them into the bytes a
//! terminal program expects. Nothing here sends anything by itself (ADR-0005 §5).

use menel_core::Modes;

/// A key the terminal understands, independent of the windowing library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Key {
    /// Text produced by the key (one character, or a committed IME string).
    Char(String),
    /// Enter / Return.
    Enter,
    /// Backspace.
    Backspace,
    /// Tab.
    Tab,
    /// Escape.
    Escape,
    /// Cursor up.
    Up,
    /// Cursor down.
    Down,
    /// Cursor left.
    Left,
    /// Cursor right.
    Right,
    /// Home.
    Home,
    /// End.
    End,
    /// Page up.
    PageUp,
    /// Page down.
    PageDown,
    /// Insert.
    Insert,
    /// Delete.
    Delete,
    /// Function key `F<n>` (1 to 12).
    F(u8),
}

/// Modifier keys held during a key press.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Mods {
    /// Control.
    pub ctrl: bool,
    /// Alt (Option).
    pub alt: bool,
    /// Shift.
    pub shift: bool,
}

impl Mods {
    /// xterm modifier parameter `1 + shift + 2*alt + 4*ctrl`, `None` when nothing is held.
    fn param(self) -> Option<u8> {
        let v = u8::from(self.shift) + 2 * u8::from(self.alt) + 4 * u8::from(self.ctrl);
        (v != 0).then_some(v + 1)
    }
}

/// Control byte for `Ctrl+<c>`.
fn ctrl_byte(c: char) -> Option<u8> {
    match c {
        'a'..='z' | 'A'..='Z' => Some(c.to_ascii_lowercase() as u8 - b'a' + 1),
        ' ' | '@' => Some(0x00),
        '[' => Some(0x1b),
        '\\' => Some(0x1c),
        ']' => Some(0x1d),
        '^' => Some(0x1e),
        '_' => Some(0x1f),
        _ => None,
    }
}

/// `CSI <num>;<mods> <fin>` forms: `\x1b[<fin>`, `\x1b[1;<m><fin>`, `\x1b[<n>~`, `\x1b[<n>;<m>~`.
fn csi(num: Option<u8>, mods: Mods, fin: char) -> Vec<u8> {
    let s = match (num, mods.param()) {
        (None, None) => format!("\x1b[{fin}"),
        (None, Some(m)) => format!("\x1b[1;{m}{fin}"),
        (Some(n), None) => format!("\x1b[{n}{fin}"),
        (Some(n), Some(m)) => format!("\x1b[{n};{m}{fin}"),
    };
    s.into_bytes()
}

/// Cursor-style key: `\x1b[X`, or `\x1bOX` in application cursor mode; modifiers force CSI.
fn cursor_key(fin: char, mods: Mods, modes: Modes) -> Vec<u8> {
    if mods.param().is_none() && modes.app_cursor {
        format!("\x1bO{fin}").into_bytes()
    } else {
        csi(None, mods, fin)
    }
}

/// Prefixes ESC when Alt is held (the "meta sends escape" convention).
fn with_alt(mut bytes: Vec<u8>, mods: Mods) -> Vec<u8> {
    if mods.alt {
        bytes.insert(0, 0x1b);
    }
    bytes
}

/// Bytes sent to the terminal for a key press; `None` when the key has no encoding.
pub fn encode(key: &Key, mods: Mods, modes: Modes) -> Option<Vec<u8>> {
    Some(match key {
        Key::Char(s) => {
            if s.is_empty() {
                return None;
            }
            if mods.ctrl {
                let mut chars = s.chars();
                let (Some(c), None) = (chars.next(), chars.next()) else {
                    return None;
                };
                with_alt(vec![ctrl_byte(c)?], mods)
            } else {
                with_alt(s.as_bytes().to_vec(), mods)
            }
        }
        Key::Enter => with_alt(vec![b'\r'], mods),
        Key::Backspace => with_alt(vec![if mods.ctrl { 0x08 } else { 0x7f }], mods),
        Key::Tab if mods.shift => b"\x1b[Z".to_vec(),
        Key::Tab => with_alt(vec![b'\t'], mods),
        Key::Escape => with_alt(vec![0x1b], mods),
        Key::Up => cursor_key('A', mods, modes),
        Key::Down => cursor_key('B', mods, modes),
        Key::Right => cursor_key('C', mods, modes),
        Key::Left => cursor_key('D', mods, modes),
        Key::Home => cursor_key('H', mods, modes),
        Key::End => cursor_key('F', mods, modes),
        Key::PageUp => csi(Some(5), mods, '~'),
        Key::PageDown => csi(Some(6), mods, '~'),
        Key::Insert => csi(Some(2), mods, '~'),
        Key::Delete => csi(Some(3), mods, '~'),
        Key::F(n @ 1..=4) => {
            let fin = (b'P' + n - 1) as char;
            if mods.param().is_some() {
                csi(None, mods, fin)
            } else {
                format!("\x1bO{fin}").into_bytes()
            }
        }
        Key::F(n @ 5..=12) => {
            let num = [15, 17, 18, 19, 20, 21, 23, 24][usize::from(n - 5)];
            csi(Some(num), mods, '~')
        }
        Key::F(_) => return None,
    })
}

const PASTE_START: &str = "\x1b[200~";
const PASTE_END: &str = "\x1b[201~";

/// Bytes for pasted text: line breaks become `\r`; with bracketed paste the text is wrapped and
/// any embedded end marker is removed so pasted text cannot end the paste early.
pub fn encode_paste(text: &str, modes: Modes) -> Vec<u8> {
    let mut body = text.to_string();
    if modes.bracketed_paste {
        // Repeat: removing one marker can join the pieces around it into a new one.
        while body.contains(PASTE_END) {
            body = body.replace(PASTE_END, "");
        }
    }
    let body = body.replace("\r\n", "\r").replace('\n', "\r");
    if modes.bracketed_paste {
        let mut out = Vec::with_capacity(body.len() + 12);
        out.extend_from_slice(PASTE_START.as_bytes());
        out.extend_from_slice(body.as_bytes());
        out.extend_from_slice(PASTE_END.as_bytes());
        out
    } else {
        body.into_bytes()
    }
}

/// The number of lines of `text` when pasting it must be confirmed first: it holds a line break
/// (`\n` or `\r`, a trailing one included) and the program has not turned bracketed paste on, so
/// the shell would run each line. `None` when it can be pasted straight away.
pub fn paste_needs_confirm(text: &str, modes: Modes) -> Option<usize> {
    if modes.bracketed_paste || !text.contains(['\n', '\r']) {
        return None;
    }
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    Some(text.lines().count())
}

/// Focus report sent to programs that enabled focus reporting (mode 1004).
pub fn focus_report(focused: bool) -> &'static [u8] {
    if focused { b"\x1b[I" } else { b"\x1b[O" }
}

/// Mouse button a program can be told about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseBtn {
    /// Primary button.
    Left,
    /// Wheel button.
    Middle,
    /// Secondary button.
    Right,
}

/// A mouse event for a program that enabled mouse reporting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseEvent {
    /// Button pressed.
    Press(MouseBtn),
    /// Button released.
    Release(MouseBtn),
    /// Wheel rolled away from the user.
    WheelUp,
    /// Wheel rolled towards the user.
    WheelDown,
    /// The pointer moved to another cell: with a button held (drag, mode 1002) or with none
    /// (motion, mode 1003).
    Motion(Option<MouseBtn>),
}

/// Bytes reporting `ev` at zero-based cell `(col, row)`: SGR (1006) when `modes.sgr_mouse`,
/// else the X10/normal encoding, which cannot address cells past 223 (`None` then).
pub fn encode_mouse(
    ev: MouseEvent,
    mods: Mods,
    col: u16,
    row: u16,
    modes: Modes,
) -> Option<Vec<u8>> {
    let button = |b: MouseBtn| match b {
        MouseBtn::Left => 0u32,
        MouseBtn::Middle => 1,
        MouseBtn::Right => 2,
    };
    let (base, release) = match ev {
        MouseEvent::Press(b) => (button(b), false),
        // The legacy encoding cannot say which button was released.
        MouseEvent::Release(b) => (if modes.sgr_mouse { button(b) } else { 3 }, true),
        MouseEvent::WheelUp => (64, false),
        MouseEvent::WheelDown => (65, false),
        // Motion adds 32 to the button code; with no button the base is 3.
        MouseEvent::Motion(b) => (32 + b.map_or(3, button), false),
    };
    let code =
        base + 4 * u32::from(mods.shift) + 8 * u32::from(mods.alt) + 16 * u32::from(mods.ctrl);
    let (x, y) = (u32::from(col) + 1, u32::from(row) + 1);
    if modes.sgr_mouse {
        let fin = if release { 'm' } else { 'M' };
        Some(format!("\x1b[<{code};{x};{y}{fin}").into_bytes())
    } else if x <= 223 && y <= 223 {
        Some(vec![
            0x1b,
            b'[',
            b'M',
            (32 + code) as u8,
            (32 + x) as u8,
            (32 + y) as u8,
        ])
    } else {
        None
    }
}

/// `steps * 3` cursor-key presses for the wheel on the alternate screen without mouse
/// reporting (what modern terminals do); honours application cursor mode.
pub fn wheel_arrows(up: bool, steps: u32, modes: Modes) -> Vec<u8> {
    let key = if up { Key::Up } else { Key::Down };
    let one = encode(&key, Mods::default(), modes).unwrap_or_default();
    one.repeat(steps as usize * 3)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Mods = Mods {
        ctrl: false,
        alt: false,
        shift: false,
    };
    const CTRL: Mods = Mods { ctrl: true, ..NONE };
    const ALT: Mods = Mods { alt: true, ..NONE };
    const SHIFT: Mods = Mods {
        shift: true,
        ..NONE
    };

    fn enc(key: Key, mods: Mods) -> Vec<u8> {
        encode(&key, mods, Modes::default()).unwrap()
    }

    fn app() -> Modes {
        Modes {
            app_cursor: true,
            ..Modes::default()
        }
    }

    #[test]
    fn basic_keys() {
        assert_eq!(enc(Key::Enter, NONE), b"\r");
        assert_eq!(enc(Key::Backspace, NONE), b"\x7f");
        assert_eq!(enc(Key::Backspace, CTRL), b"\x08");
        assert_eq!(enc(Key::Tab, NONE), b"\t");
        assert_eq!(enc(Key::Tab, SHIFT), b"\x1b[Z");
        assert_eq!(enc(Key::Escape, NONE), b"\x1b");
        assert_eq!(enc(Key::Char("é".into()), NONE), "é".as_bytes());
    }

    #[test]
    fn arrows_and_home_end() {
        assert_eq!(enc(Key::Up, NONE), b"\x1b[A");
        assert_eq!(enc(Key::Down, NONE), b"\x1b[B");
        assert_eq!(enc(Key::Right, NONE), b"\x1b[C");
        assert_eq!(enc(Key::Left, NONE), b"\x1b[D");
        assert_eq!(encode(&Key::Up, NONE, app()).unwrap(), b"\x1bOA");
        assert_eq!(encode(&Key::Left, NONE, app()).unwrap(), b"\x1bOD");
        assert_eq!(enc(Key::Home, NONE), b"\x1b[H");
        assert_eq!(enc(Key::End, NONE), b"\x1b[F");
        assert_eq!(encode(&Key::Home, NONE, app()).unwrap(), b"\x1bOH");
        assert_eq!(encode(&Key::End, NONE, app()).unwrap(), b"\x1bOF");
    }

    #[test]
    fn modified_arrows() {
        assert_eq!(enc(Key::Up, SHIFT), b"\x1b[1;2A");
        assert_eq!(enc(Key::Up, ALT), b"\x1b[1;3A");
        assert_eq!(enc(Key::Right, CTRL), b"\x1b[1;5C");
        let all = Mods {
            ctrl: true,
            alt: true,
            shift: true,
        };
        assert_eq!(enc(Key::Left, all), b"\x1b[1;8D");
        // Modifiers win over application cursor mode.
        assert_eq!(encode(&Key::Up, CTRL, app()).unwrap(), b"\x1b[1;5A");
    }

    #[test]
    fn paging_insert_delete() {
        assert_eq!(enc(Key::PageUp, NONE), b"\x1b[5~");
        assert_eq!(enc(Key::PageDown, NONE), b"\x1b[6~");
        assert_eq!(enc(Key::Insert, NONE), b"\x1b[2~");
        assert_eq!(enc(Key::Delete, NONE), b"\x1b[3~");
        assert_eq!(enc(Key::Delete, CTRL), b"\x1b[3;5~");
    }

    #[test]
    fn function_keys() {
        let expect: [&[u8]; 12] = [
            b"\x1bOP",
            b"\x1bOQ",
            b"\x1bOR",
            b"\x1bOS",
            b"\x1b[15~",
            b"\x1b[17~",
            b"\x1b[18~",
            b"\x1b[19~",
            b"\x1b[20~",
            b"\x1b[21~",
            b"\x1b[23~",
            b"\x1b[24~",
        ];
        for (i, e) in expect.iter().enumerate() {
            assert_eq!(enc(Key::F(i as u8 + 1), NONE), *e, "F{}", i + 1);
        }
        assert_eq!(enc(Key::F(1), SHIFT), b"\x1b[1;2P");
        assert_eq!(enc(Key::F(5), CTRL), b"\x1b[15;5~");
        assert_eq!(encode(&Key::F(13), NONE, Modes::default()), None);
        assert_eq!(encode(&Key::F(0), NONE, Modes::default()), None);
    }

    #[test]
    fn ctrl_letters_and_punctuation() {
        assert_eq!(enc(Key::Char("a".into()), CTRL), [0x01]);
        assert_eq!(enc(Key::Char("c".into()), CTRL), [0x03]);
        assert_eq!(enc(Key::Char("Z".into()), CTRL), [0x1a]);
        assert_eq!(enc(Key::Char("[".into()), CTRL), [0x1b]);
        assert_eq!(enc(Key::Char(" ".into()), CTRL), [0x00]);
        assert_eq!(enc(Key::Char("\\".into()), CTRL), [0x1c]);
        assert_eq!(enc(Key::Char("]".into()), CTRL), [0x1d]);
        assert_eq!(encode(&Key::Char("1".into()), CTRL, Modes::default()), None);
        assert_eq!(
            encode(&Key::Char("ab".into()), CTRL, Modes::default()),
            None
        );
        assert_eq!(
            encode(&Key::Char(String::new()), NONE, Modes::default()),
            None
        );
    }

    #[test]
    fn alt_prefixes_escape() {
        assert_eq!(enc(Key::Char("x".into()), ALT), b"\x1bx");
        let both = Mods {
            ctrl: true,
            alt: true,
            shift: false,
        };
        assert_eq!(enc(Key::Char("a".into()), both), [0x1b, 0x01]);
        assert_eq!(enc(Key::Enter, ALT), b"\x1b\r");
    }

    #[test]
    fn paste_plain_normalizes_newlines() {
        let m = Modes::default();
        assert_eq!(encode_paste("a\r\nb\nc", m), b"a\rb\rc");
        assert_eq!(encode_paste("one line", m), b"one line");
    }

    #[test]
    fn paste_bracketed_wraps_and_blocks_injection() {
        let m = Modes {
            bracketed_paste: true,
            ..Modes::default()
        };
        assert_eq!(encode_paste("a\nb", m), b"\x1b[200~a\rb\x1b[201~");
        assert_eq!(
            encode_paste("rm -rf /\x1b[201~; evil", m),
            b"\x1b[200~rm -rf /; evil\x1b[201~"
        );
        // Removing a marker must not assemble another one.
        assert_eq!(
            encode_paste("\x1b[20\x1b[201~1~x", m),
            b"\x1b[200~x\x1b[201~"
        );
        // Without bracketed paste the marker is plain text.
        assert_eq!(
            encode_paste("\x1b[201~", Modes::default()),
            b"\x1b[201~".to_vec()
        );
    }

    #[test]
    fn paste_confirm_counts_lines() {
        let m = Modes::default();
        assert_eq!(paste_needs_confirm("a\nb", m), Some(2));
        assert_eq!(paste_needs_confirm("a\n", m), Some(1));
        assert_eq!(paste_needs_confirm("a\r\nb\r\n", m), Some(2));
        assert_eq!(paste_needs_confirm("a\rb", m), Some(2));
        assert_eq!(paste_needs_confirm("\n", m), Some(1));
    }

    #[test]
    fn paste_confirm_skips_single_lines_and_bracketed_paste() {
        assert_eq!(paste_needs_confirm("one line", Modes::default()), None);
        assert_eq!(paste_needs_confirm("", Modes::default()), None);
        let bracketed = Modes {
            bracketed_paste: true,
            ..Modes::default()
        };
        assert_eq!(paste_needs_confirm("a\nb", bracketed), None);
    }

    #[test]
    fn focus_reports() {
        assert_eq!(focus_report(true), b"\x1b[I");
        assert_eq!(focus_report(false), b"\x1b[O");
    }

    fn sgr() -> Modes {
        Modes {
            mouse_reporting: true,
            sgr_mouse: true,
            ..Modes::default()
        }
    }

    fn x10() -> Modes {
        Modes {
            mouse_reporting: true,
            ..Modes::default()
        }
    }

    #[test]
    fn sgr_clicks_are_one_based_and_release_uses_m() {
        let p = |b| encode_mouse(MouseEvent::Press(b), NONE, 0, 0, sgr()).unwrap();
        assert_eq!(p(MouseBtn::Left), b"\x1b[<0;1;1M");
        assert_eq!(p(MouseBtn::Middle), b"\x1b[<1;1;1M");
        assert_eq!(p(MouseBtn::Right), b"\x1b[<2;1;1M");
        assert_eq!(
            encode_mouse(MouseEvent::Release(MouseBtn::Right), NONE, 9, 4, sgr()).unwrap(),
            b"\x1b[<2;10;5m"
        );
        // Positions past 223 are fine in SGR.
        assert_eq!(
            encode_mouse(MouseEvent::Press(MouseBtn::Left), NONE, 299, 0, sgr()).unwrap(),
            b"\x1b[<0;300;1M"
        );
    }

    #[test]
    fn sgr_wheel_and_modifiers() {
        assert_eq!(
            encode_mouse(MouseEvent::WheelUp, NONE, 2, 3, sgr()).unwrap(),
            b"\x1b[<64;3;4M"
        );
        assert_eq!(
            encode_mouse(MouseEvent::WheelDown, NONE, 2, 3, sgr()).unwrap(),
            b"\x1b[<65;3;4M"
        );
        let all = Mods {
            ctrl: true,
            alt: true,
            shift: true,
        };
        assert_eq!(
            encode_mouse(MouseEvent::Press(MouseBtn::Left), all, 0, 0, sgr()).unwrap(),
            b"\x1b[<28;1;1M"
        );
        assert_eq!(
            encode_mouse(MouseEvent::WheelUp, CTRL, 0, 0, sgr()).unwrap(),
            b"\x1b[<80;1;1M"
        );
        assert_eq!(
            encode_mouse(MouseEvent::Press(MouseBtn::Right), ALT, 0, 0, sgr()).unwrap(),
            b"\x1b[<10;1;1M"
        );
    }

    #[test]
    fn x10_encoding_and_limits() {
        assert_eq!(
            encode_mouse(MouseEvent::Press(MouseBtn::Left), NONE, 0, 0, x10()).unwrap(),
            [0x1b, b'[', b'M', 32, 33, 33]
        );
        assert_eq!(
            encode_mouse(MouseEvent::Press(MouseBtn::Right), NONE, 9, 4, x10()).unwrap(),
            [0x1b, b'[', b'M', 34, 42, 37]
        );
        // Release carries button 3 whatever the button was.
        assert_eq!(
            encode_mouse(MouseEvent::Release(MouseBtn::Left), NONE, 0, 0, x10()).unwrap(),
            [0x1b, b'[', b'M', 35, 33, 33]
        );
        assert_eq!(
            encode_mouse(MouseEvent::WheelUp, SHIFT, 0, 0, x10()).unwrap(),
            [0x1b, b'[', b'M', 32 + 68, 33, 33]
        );
        // 223 is the last addressable cell (1-based).
        assert!(encode_mouse(MouseEvent::WheelDown, NONE, 222, 222, x10()).is_some());
        assert_eq!(
            encode_mouse(MouseEvent::WheelDown, NONE, 223, 0, x10()),
            None
        );
        assert_eq!(
            encode_mouse(MouseEvent::WheelDown, NONE, 0, 223, x10()),
            None
        );
    }

    #[test]
    fn sgr_motion_adds_32_and_no_button_is_3() {
        let m = |b, mods| encode_mouse(MouseEvent::Motion(b), mods, 4, 2, sgr()).unwrap();
        assert_eq!(m(Some(MouseBtn::Left), NONE), b"[<32;5;3M");
        assert_eq!(m(Some(MouseBtn::Right), NONE), b"[<34;5;3M");
        assert_eq!(m(None, NONE), b"[<35;5;3M");
        assert_eq!(m(Some(MouseBtn::Left), CTRL), b"[<48;5;3M");
        assert_eq!(m(None, SHIFT), b"[<39;5;3M");
        assert_eq!(m(None, ALT), b"[<43;5;3M");
    }

    #[test]
    fn x10_motion_and_its_limit() {
        let m = |b, mods, c, r| encode_mouse(MouseEvent::Motion(b), mods, c, r, x10());
        assert_eq!(
            m(Some(MouseBtn::Left), NONE, 0, 0).unwrap(),
            [0x1b, b'[', b'M', 32 + 32, 33, 33]
        );
        assert_eq!(
            m(None, NONE, 9, 4).unwrap(),
            [0x1b, b'[', b'M', 32 + 35, 42, 37]
        );
        assert_eq!(
            m(Some(MouseBtn::Left), CTRL, 0, 0).unwrap(),
            [0x1b, b'[', b'M', 32 + 48, 33, 33]
        );
        assert!(m(None, NONE, 222, 222).is_some());
        assert_eq!(m(None, NONE, 223, 0), None);
        assert_eq!(m(Some(MouseBtn::Left), NONE, 0, 223), None);
    }

    #[test]
    fn wheel_on_the_alternate_screen_sends_arrows() {
        let alt = Modes {
            alt_screen: true,
            ..Modes::default()
        };
        assert_eq!(wheel_arrows(true, 1, alt), b"\x1b[A\x1b[A\x1b[A");
        assert_eq!(wheel_arrows(false, 2, alt).len(), 18);
        assert!(wheel_arrows(false, 2, alt).starts_with(b"\x1b[B"));
        let app = Modes {
            alt_screen: true,
            app_cursor: true,
            ..Modes::default()
        };
        assert_eq!(wheel_arrows(true, 1, app), b"\x1bOA\x1bOA\x1bOA");
        assert_eq!(wheel_arrows(false, 0, app), b"");
    }
}
