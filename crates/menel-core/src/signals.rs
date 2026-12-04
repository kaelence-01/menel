//! Streaming scanner for terminal signals that `alacritty_terminal` does not surface: BEL and the
//! desktop-notification sequences OSC 9 and OSC 777, and the working-directory reports OSC 7 and
//! OSC 9;9.
//!
//! The scanner only observes bytes; it never alters or drops them. It is pure and bounded: each
//! OSC string is capped at [`MAX_SEQUENCE_LEN`] bytes, longer ones are discarded without a signal.

/// Maximum number of payload bytes kept for one OSC sequence.
pub const MAX_SEQUENCE_LEN: usize = 4096;

const ESC: u8 = 0x1b;
const BEL: u8 = 0x07;
const CAN: u8 = 0x18;
const SUB: u8 = 0x1a;

/// A signal detected in the output stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Signal {
    /// BEL (0x07) outside of an OSC/DCS/APC/PM/SOS string.
    Bell,
    /// A desktop notification (OSC 9 or OSC 777 `notify`).
    Notify {
        /// Notification title; `None` for OSC 9, which carries only a body.
        title: Option<String>,
        /// Notification body.
        body: String,
    },
    /// The shell's working directory: OSC 7 (`file://host/path`, percent-decoded, host ignored)
    /// or ConEmu's OSC 9;9 (`9;9;"C:\path"`, quotes optional).
    WorkingDir(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum State {
    #[default]
    Ground,
    /// After ESC.
    Esc,
    /// Inside an OSC string.
    Osc,
    /// ESC seen inside an OSC string (possible ST).
    OscEsc,
    /// Inside DCS/APC/PM/SOS: ignored until ST.
    Str,
    /// ESC seen inside such a string (possible ST).
    StrEsc,
}

/// Streaming scanner. Feed it every chunk of PTY output, in order, with [`Scanner::push`].
///
/// Sequences may be split across chunks at any byte. Recognised terminators are BEL and `ESC \`
/// (ST); CAN and SUB abort a sequence.
///
/// - OSC 9 is `ESC ] 9 ; text ST`. ConEmu/Windows Terminal reuse OSC 9 for non-notification
///   subcommands (`9;4;` progress and others numbered 1 to 12); these are ignored so they do not
///   show up as notifications, except `9;9;` (working directory, see below).
/// - OSC 777 is `ESC ] 777 ; notify ; title ; body ST`; the body may contain `;`. Other OSC 777
///   extensions are ignored.
/// - OSC 7 is `ESC ] 7 ; file://host/path ST`; OSC 9;9 is `ESC ] 9 ; 9 ; path ST`. Both yield
///   [`Signal::WorkingDir`].
#[derive(Debug, Default)]
pub struct Scanner {
    state: State,
    buf: Vec<u8>,
    overflow: bool,
}

impl Scanner {
    /// Creates a scanner in the ground state.
    pub fn new() -> Self {
        Self::default()
    }

    /// Scans `bytes` and returns the signals completed within them, in order.
    pub fn push(&mut self, bytes: &[u8]) -> Vec<Signal> {
        let mut out = Vec::new();
        for &b in bytes {
            self.step(b, &mut out);
        }
        out
    }

    fn step(&mut self, b: u8, out: &mut Vec<Signal>) {
        match self.state {
            State::Ground => match b {
                BEL => out.push(Signal::Bell),
                ESC => self.state = State::Esc,
                _ => {}
            },
            State::Esc => self.after_esc(b, out),
            State::Osc => match b {
                BEL => self.finish_osc(out),
                ESC => self.state = State::OscEsc,
                CAN | SUB => self.reset(),
                _ => {
                    if self.buf.len() < MAX_SEQUENCE_LEN {
                        self.buf.push(b);
                    } else {
                        self.overflow = true;
                    }
                }
            },
            State::OscEsc => {
                if b == b'\\' {
                    self.finish_osc(out);
                } else {
                    // The OSC was aborted by a new escape sequence.
                    self.reset();
                    self.after_esc(b, out);
                }
            }
            State::Str => match b {
                ESC => self.state = State::StrEsc,
                CAN | SUB => self.reset(),
                _ => {}
            },
            State::StrEsc => {
                if b == b'\\' {
                    self.reset();
                } else {
                    self.reset();
                    self.after_esc(b, out);
                }
            }
        }
    }

    fn after_esc(&mut self, b: u8, out: &mut Vec<Signal>) {
        match b {
            b']' => {
                self.buf.clear();
                self.overflow = false;
                self.state = State::Osc;
            }
            b'P' | b'_' | b'^' | b'X' => self.state = State::Str,
            ESC => self.state = State::Esc,
            BEL => {
                self.state = State::Ground;
                out.push(Signal::Bell);
            }
            _ => self.state = State::Ground,
        }
    }

    fn reset(&mut self) {
        self.state = State::Ground;
        self.buf.clear();
        self.overflow = false;
    }

    fn finish_osc(&mut self, out: &mut Vec<Signal>) {
        if !self.overflow
            && let Some(signal) = parse_osc(&self.buf)
        {
            out.push(signal);
        }
        self.reset();
    }
}

fn parse_osc(payload: &[u8]) -> Option<Signal> {
    if let Some(rest) = payload.strip_prefix(b"9;") {
        return parse_osc9(rest);
    }
    if let Some(rest) = payload.strip_prefix(b"7;file://") {
        return parse_osc7(rest);
    }
    let rest = payload.strip_prefix(b"777;notify;")?;
    let text = String::from_utf8_lossy(rest);
    let (title, body) = match text.split_once(';') {
        Some((title, body)) => (Some(title).filter(|t| !t.is_empty()), body),
        None => (None, &*text),
    };
    Some(Signal::Notify {
        title: title.map(str::to_owned),
        body: body.to_owned(),
    })
}

/// `rest` is what follows `7;file://`: `<host>/<path>` with an optional (ignored) host.
fn parse_osc7(rest: &[u8]) -> Option<Signal> {
    let path = &rest[rest.iter().position(|&b| b == b'/')?..];
    let decoded = percent_decode(path);
    let mut path = String::from_utf8_lossy(&decoded).into_owned();
    // `file:///C:/Users/x` carries the drive after the URL's root slash.
    let b = path.as_bytes();
    if b.len() >= 3
        && b[0] == b'/'
        && b[1].is_ascii_alphabetic()
        && b[2] == b':'
        && b.get(3).is_none_or(|&c| c == b'/')
    {
        path.remove(0);
        // A bare `C:` means the drive's current folder on Windows, not its root.
        if path.len() == 2 {
            path.push('/');
        }
    }
    (!path.is_empty()).then_some(Signal::WorkingDir(path))
}

/// Decodes `%XX` escapes; a malformed escape is kept literally.
fn percent_decode(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len());
    let mut i = 0;
    while i < input.len() {
        let escaped = (input[i] == b'%')
            .then(|| input.get(i + 1..i + 3))
            .flatten()
            .and_then(|h| Some(hex_digit(h[0])? << 4 | hex_digit(h[1])?));
        match escaped {
            Some(byte) => {
                out.push(byte);
                i += 3;
            }
            None => {
                out.push(input[i]);
                i += 1;
            }
        }
    }
    out
}

fn hex_digit(b: u8) -> Option<u8> {
    char::from(b).to_digit(16).map(|d| d as u8)
}

/// `rest` is what follows `9;9;`; ConEmu may wrap the path in double quotes.
fn parse_conemu_cwd(rest: &[u8]) -> Option<Signal> {
    let path = String::from_utf8_lossy(rest);
    let path = path
        .strip_prefix('"')
        .and_then(|p| p.strip_suffix('"'))
        .unwrap_or(&path);
    (!path.is_empty()).then(|| Signal::WorkingDir(path.to_owned()))
}

fn parse_osc9(rest: &[u8]) -> Option<Signal> {
    if let Some(path) = rest.strip_prefix(b"9;") {
        return parse_conemu_cwd(path);
    }
    // ConEmu subcommands: a number 1..=12 followed by `;` or the end of the payload.
    let digits = rest.iter().take_while(|b| b.is_ascii_digit()).count();
    if (1..=2).contains(&digits)
        && matches!(rest.get(digits), None | Some(b';'))
        && std::str::from_utf8(&rest[..digits])
            .ok()
            .and_then(|n| n.parse::<u8>().ok())
            .is_some_and(|n| (1..=12).contains(&n))
    {
        return None;
    }
    if rest.is_empty() {
        return None;
    }
    Some(Signal::Notify {
        title: None,
        body: String::from_utf8_lossy(rest).into_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scan(bytes: &[u8]) -> Vec<Signal> {
        Scanner::new().push(bytes)
    }

    fn notify(title: Option<&str>, body: &str) -> Signal {
        Signal::Notify {
            title: title.map(str::to_owned),
            body: body.to_owned(),
        }
    }

    #[test]
    fn bell_in_text() {
        assert_eq!(scan(b"a\x07b\x07"), [Signal::Bell, Signal::Bell]);
    }

    #[test]
    fn bell_terminating_osc_is_not_a_bell() {
        assert_eq!(scan(b"\x1b]0;title\x07"), []);
        assert_eq!(scan(b"\x1b]0;title\x1b\\"), []);
    }

    #[test]
    fn bell_inside_dcs_is_ignored() {
        assert_eq!(scan(b"\x1bPq\x07data\x1b\\\x07"), [Signal::Bell]);
    }

    #[test]
    fn osc9_with_both_terminators() {
        assert_eq!(scan(b"\x1b]9;done\x07"), [notify(None, "done")]);
        assert_eq!(scan(b"\x1b]9;done\x1b\\"), [notify(None, "done")]);
    }

    #[test]
    fn osc9_progress_and_conemu_subcommands_are_ignored() {
        assert_eq!(scan(b"\x1b]9;4;1;50\x07"), []);
        assert_eq!(scan(b"\x1b]9;4\x07"), []);
        assert_eq!(
            scan(b"\x1b]9;9;C:\\work\x1b\\"),
            [Signal::WorkingDir("C:\\work".into())]
        );
        // Not a subcommand: text that merely starts with digits.
        assert_eq!(scan(b"\x1b]9;42 files\x07"), [notify(None, "42 files")]);
        assert_eq!(scan(b"\x1b]9;\x07"), []);
    }

    fn cwd(path: &str) -> Signal {
        Signal::WorkingDir(path.to_owned())
    }

    #[test]
    fn osc7_with_both_terminators_and_empty_host() {
        assert_eq!(scan(b"\x1b]7;file://host/home/u\x07"), [cwd("/home/u")]);
        assert_eq!(scan(b"\x1b]7;file://host/home/u\x1b\\"), [cwd("/home/u")]);
        assert_eq!(scan(b"\x1b]7;file:///tmp\x07"), [cwd("/tmp")]);
    }

    #[test]
    fn osc7_percent_decoding() {
        assert_eq!(scan(b"\x1b]7;file:///a%20b\x07"), [cwd("/a b")]);
        assert_eq!(scan(b"\x1b]7;file:///a/%C3%B1\x07"), [cwd("/a/\u{f1}")]);
        assert_eq!(scan(b"\x1b]7;file:///a%zz%4\x07"), [cwd("/a%zz%4")]);
    }

    #[test]
    fn osc7_windows_drive_loses_the_leading_slash() {
        assert_eq!(scan(b"\x1b]7;file:///C:/Users/a\x07"), [cwd("C:/Users/a")]);
        assert_eq!(scan(b"\x1b]7;file:///C:\x07"), [cwd("C:/")]);
        assert_eq!(scan(b"\x1b]7;file:///Cx/a\x07"), [cwd("/Cx/a")]);
    }

    #[test]
    fn osc7_ignores_other_schemes_and_empty_paths() {
        assert_eq!(scan(b"\x1b]7;kitty-shell-cwd://host/tmp\x07"), []);
        assert_eq!(scan(b"\x1b]7;file://host\x07"), []);
        assert_eq!(scan(b"\x1b]7;file://\x07"), []);
        assert_eq!(scan(b"\x1b]7;\x07"), []);
    }

    #[test]
    fn osc9_9_quoted_and_unquoted() {
        assert_eq!(scan(b"\x1b]9;9;\"C:\\work\"\x07"), [cwd("C:\\work")]);
        assert_eq!(scan(b"\x1b]9;9;/home/u\x07"), [cwd("/home/u")]);
        assert_eq!(scan(b"\x1b]9;9;\"C:\\half\x07"), [cwd("\"C:\\half")]);
        assert_eq!(scan(b"\x1b]9;9;\x07"), []);
        assert_eq!(scan(b"\x1b]9;9\x07"), []);
    }

    #[test]
    fn osc777_notify() {
        assert_eq!(
            scan(b"\x1b]777;notify;Build;all; green\x07"),
            [notify(Some("Build"), "all; green")]
        );
        assert_eq!(scan(b"\x1b]777;notify;;hi\x07"), [notify(None, "hi")]);
        assert_eq!(scan(b"\x1b]777;preexec\x07"), []);
    }

    #[test]
    fn split_at_every_position() {
        let input = b"x\x07\x1b]777;notify;T;B\x1b\\y\x1b]9;hello\x07\x1b]9;4;3\x07\x1b]7;file://h/a%20b\x1b\\\x07";
        let expected = [
            Signal::Bell,
            notify(Some("T"), "B"),
            notify(None, "hello"),
            cwd("/a b"),
            Signal::Bell,
        ];
        assert_eq!(scan(input), expected);
        for cut in 0..=input.len() {
            let mut s = Scanner::new();
            let mut got = s.push(&input[..cut]);
            got.extend(s.push(&input[cut..]));
            assert_eq!(got, expected, "split at {cut}");
        }
        let mut s = Scanner::new();
        let got: Vec<_> = input.iter().flat_map(|b| s.push(&[*b])).collect();
        assert_eq!(got, expected);
    }

    #[test]
    fn oversized_sequence_is_dropped_and_scanner_recovers() {
        let mut input = b"\x1b]9;".to_vec();
        input.extend(std::iter::repeat_n(b'a', MAX_SEQUENCE_LEN * 3));
        input.push(BEL);
        input.extend_from_slice(b"\x1b]9;ok\x07");
        let mut s = Scanner::new();
        assert_eq!(s.push(&input), [notify(None, "ok")]);
        assert!(s.buf.len() <= MAX_SEQUENCE_LEN);
    }

    #[test]
    fn aborted_osc_does_not_leak_into_the_next() {
        assert_eq!(
            scan(b"\x1b]9;lost\x1b[1m\x1b]9;kept\x07"),
            [notify(None, "kept")]
        );
        assert_eq!(scan(b"\x1b]9;lost\x18\x07"), [Signal::Bell]);
    }

    #[test]
    fn invalid_utf8_is_lossy() {
        assert_eq!(scan(b"\x1b]9;a\xffb\x07"), [notify(None, "a\u{fffd}b")]);
    }
}
