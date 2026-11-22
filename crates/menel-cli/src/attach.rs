//! Interactive `attach`: raw-mode terminal bridge plus the pure key/chord/resize mapping.
//!
//! Detach chord: **Ctrl+]** then **d**. Ctrl+] twice sends one literal Ctrl+] (0x1d) to the
//! session. Ctrl+] followed by any other key sends Ctrl+] and that key.

use std::io::{IsTerminal, Write};
use std::sync::mpsc::channel;
use std::thread;

use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crossterm::terminal;
use menel_ipc::SeqTracker;
use menel_ipc::msg::{ClientMsg, HostMsg, SeqCheck, SessionId, SessionState, Size};

use crate::client::{CliError, Client, Stamped, host_error};
use crate::format::state_str;

/// Byte sent to the session for a literal Ctrl+].
const CTRL_RBRACKET: u8 = 0x1d;

/// Control byte for `Ctrl+<c>`, accepting the aliases terminals report for punctuation keys.
fn ctrl_byte(c: char) -> Option<u8> {
    match c {
        'a'..='z' | 'A'..='Z' => Some(c as u8 & 0x1f),
        ' ' | '@' | '2' => Some(0),
        '[' | '3' => Some(0x1b),
        '\\' | '4' => Some(0x1c),
        ']' | '5' => Some(CTRL_RBRACKET),
        '^' | '6' => Some(0x1e),
        '_' | '7' | '/' => Some(0x1f),
        '8' | '?' => Some(0x7f),
        c if (c as u32) < 0x20 => Some(c as u8),
        _ => None,
    }
}

/// xterm modifier parameter (`1 + shift + 2*alt + 4*ctrl`), `None` when no modifier is held.
fn modifier_param(m: KeyModifiers) -> Option<u8> {
    let v = u8::from(m.contains(KeyModifiers::SHIFT))
        + 2 * u8::from(m.contains(KeyModifiers::ALT))
        + 4 * u8::from(m.contains(KeyModifiers::CONTROL));
    (v != 0).then_some(v + 1)
}

fn csi(m: KeyModifiers, num: Option<u8>, fin: char) -> Vec<u8> {
    let s = match (num, modifier_param(m)) {
        (None, None) => format!("\x1b[{fin}"),
        (None, Some(p)) => format!("\x1b[1;{p}{fin}"),
        (Some(n), None) => format!("\x1b[{n}{fin}"),
        (Some(n), Some(p)) => format!("\x1b[{n};{p}{fin}"),
    };
    s.into_bytes()
}

/// Bytes a key press sends to the session; `None` for releases and unmapped keys.
pub fn key_bytes(k: &KeyEvent) -> Option<Vec<u8>> {
    if k.kind == KeyEventKind::Release {
        return None;
    }
    let m = k.modifiers;
    let ctrl = m.contains(KeyModifiers::CONTROL);
    let alt = m.contains(KeyModifiers::ALT);
    let mut out = match k.code {
        KeyCode::Char(c) if ctrl => vec![ctrl_byte(c)?],
        KeyCode::Char(c) => c.to_string().into_bytes(),
        KeyCode::Enter => b"\r".to_vec(),
        KeyCode::Tab => b"\t".to_vec(),
        KeyCode::BackTab => b"\x1b[Z".to_vec(),
        KeyCode::Backspace => vec![0x7f],
        KeyCode::Esc => vec![0x1b],
        KeyCode::Up => csi(m, None, 'A'),
        KeyCode::Down => csi(m, None, 'B'),
        KeyCode::Right => csi(m, None, 'C'),
        KeyCode::Left => csi(m, None, 'D'),
        KeyCode::Home => csi(m, None, 'H'),
        KeyCode::End => csi(m, None, 'F'),
        KeyCode::Insert => csi(m, Some(2), '~'),
        KeyCode::Delete => csi(m, Some(3), '~'),
        KeyCode::PageUp => csi(m, Some(5), '~'),
        KeyCode::PageDown => csi(m, Some(6), '~'),
        KeyCode::F(n @ 1..=4) => {
            if modifier_param(m).is_some() {
                csi(m, None, (b'P' + n - 1) as char)
            } else {
                vec![0x1b, b'O', b'P' + n - 1]
            }
        }
        KeyCode::F(n @ 5..=12) => {
            let num = [15, 17, 18, 19, 20, 21, 23, 24][usize::from(n - 5)];
            csi(m, Some(num), '~')
        }
        _ => return None,
    };
    // Alt on a plain character is "ESC prefix"; other keys carry it in the CSI parameter.
    if alt && matches!(k.code, KeyCode::Char(_)) {
        out.insert(0, 0x1b);
    }
    Some(out)
}

/// True for the Ctrl+] key as different terminals report it.
pub fn is_chord_key(k: &KeyEvent) -> bool {
    k.modifiers.contains(KeyModifiers::CONTROL)
        && matches!(k.code, KeyCode::Char(']' | '5' | '\u{1d}'))
        || (k.code == KeyCode::Char('\u{1d}') && k.modifiers.is_empty())
}

/// What the chord parser wants done with a key press.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyAction {
    /// Nothing to send (a release, an unmapped key, or the first half of the chord).
    Nothing,
    /// Send these bytes to the session.
    Send(Vec<u8>),
    /// Leave the session.
    Detach,
}

/// State machine for the detach chord (Ctrl+] then d).
#[derive(Debug, Default)]
pub struct Chord {
    pending: bool,
}

impl Chord {
    /// Feeds one key event.
    pub fn key(&mut self, k: &KeyEvent) -> KeyAction {
        if k.kind == KeyEventKind::Release {
            return KeyAction::Nothing;
        }
        if !self.pending {
            if is_chord_key(k) {
                self.pending = true;
                return KeyAction::Nothing;
            }
            return key_bytes(k).map_or(KeyAction::Nothing, KeyAction::Send);
        }
        self.pending = false;
        if is_chord_key(k) {
            return KeyAction::Send(vec![CTRL_RBRACKET]);
        }
        let plain = !k
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        if plain && matches!(k.code, KeyCode::Char('d' | 'D')) {
            return KeyAction::Detach;
        }
        let mut v = vec![CTRL_RBRACKET];
        v.extend(key_bytes(k).unwrap_or_default());
        KeyAction::Send(v)
    }
}

/// Result of mapping one terminal event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TermAction {
    /// Nothing to do.
    Nothing,
    /// Send this message to the host.
    Msg(ClientMsg),
    /// Detach from the session.
    Detach,
}

/// Maps a terminal event to an action for `session`.
pub fn term_action(ev: &Event, chord: &mut Chord, session: SessionId) -> TermAction {
    match ev {
        Event::Key(k) => match chord.key(k) {
            KeyAction::Nothing => TermAction::Nothing,
            KeyAction::Send(bytes) => TermAction::Msg(ClientMsg::Input { session, bytes }),
            KeyAction::Detach => TermAction::Detach,
        },
        Event::Paste(s) => TermAction::Msg(ClientMsg::Input {
            session,
            bytes: s.clone().into_bytes(),
        }),
        Event::Resize(cols, rows) if *cols > 0 && *rows > 0 => TermAction::Msg(ClientMsg::Resize {
            session,
            size: Size {
                cols: *cols,
                rows: *rows,
            },
        }),
        _ => TermAction::Nothing,
    }
}

/// Disables raw mode when dropped.
struct RawGuard;

impl RawGuard {
    fn enter() -> Result<RawGuard, CliError> {
        terminal::enable_raw_mode()
            .map_err(|e| CliError::error(format!("cannot enter raw mode: {e}")))?;
        Ok(RawGuard)
    }
}

impl Drop for RawGuard {
    fn drop(&mut self) {
        let _ = terminal::disable_raw_mode();
    }
}

enum Ev {
    Host(Stamped),
    HostClosed,
    Term(Event),
    TermClosed,
}

enum Outcome {
    Detached,
    SessionEnded(String),
    HostGone,
    Failed(CliError),
}

/// Interactive attach to `session` on `host`. Needs a terminal on stdin and stdout.
pub fn attach(host: &str, session: SessionId, err: &mut dyn Write) -> Result<(), CliError> {
    if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
        return Err(CliError::error(
            "attach needs an interactive terminal; use `dump` and `send` in scripts",
        ));
    }
    let mut client = Client::connect(host, "tty:menel-cli")?;
    // Resize first so the snapshot is rendered at our size.
    if let Ok((cols, rows)) = terminal::size()
        && cols > 0
        && rows > 0
    {
        client.send(ClientMsg::Resize {
            session,
            size: Size { cols, rows },
        })?;
    }
    client.send(ClientMsg::Attach {
        session,
        from_seq: None,
    })?;

    let (tx, rx) = channel();
    let host_rx = std::mem::replace(&mut client.rx, channel().1);
    let txh = tx.clone();
    thread::spawn(move || {
        for m in host_rx {
            if txh.send(Ev::Host(m)).is_err() {
                return;
            }
        }
        let _ = txh.send(Ev::HostClosed);
    });
    thread::spawn(move || {
        while let Ok(ev) = event::read() {
            if tx.send(Ev::Term(ev)).is_err() {
                return;
            }
        }
        let _ = tx.send(Ev::TermClosed);
    });

    let guard = RawGuard::enter()?;
    let outcome = bridge(&mut client, &rx, session);
    drop(guard);
    let _ = client.send(ClientMsg::Detach { session });

    match outcome {
        Outcome::Detached => {
            let _ = writeln!(err, "\r\nmenel-cli: detached from session {}", session.0);
            Ok(())
        }
        Outcome::SessionEnded(s) => {
            let _ = writeln!(err, "\r\nmenel-cli: session {} {s}", session.0);
            Ok(())
        }
        Outcome::HostGone => Err(CliError::error("host closed the connection")),
        Outcome::Failed(e) => Err(e),
    }
}

fn bridge(client: &mut Client, rx: &std::sync::mpsc::Receiver<Ev>, session: SessionId) -> Outcome {
    let mut stdout = std::io::stdout();
    let mut chord = Chord::default();
    let mut seq = SeqTracker::new();
    let mut resync = true;
    while let Ok(ev) = rx.recv() {
        match ev {
            Ev::Term(t) => match term_action(&t, &mut chord, session) {
                TermAction::Nothing => {}
                TermAction::Detach => return Outcome::Detached,
                TermAction::Msg(m) => {
                    if let Err(e) = client.send(m) {
                        return Outcome::Failed(e.into());
                    }
                }
            },
            Ev::TermClosed => return Outcome::Detached,
            Ev::HostClosed => return Outcome::HostGone,
            Ev::Host((_, msg)) => match msg {
                HostMsg::Snapshot {
                    session: s,
                    seq: n,
                    vt,
                    ..
                } if s == session => {
                    seq = SeqTracker::starting_after(n);
                    resync = false;
                    if stdout.write_all(&vt).and_then(|()| stdout.flush()).is_err() {
                        return Outcome::Detached;
                    }
                }
                HostMsg::Output {
                    session: s,
                    seq: n,
                    bytes,
                } if s == session && !resync => match seq.observe(n) {
                    SeqCheck::Duplicate => {}
                    check => {
                        if stdout
                            .write_all(&bytes)
                            .and_then(|()| stdout.flush())
                            .is_err()
                        {
                            return Outcome::Detached;
                        }
                        if matches!(check, SeqCheck::Gap { .. }) {
                            // Chunks were lost: ask for a fresh snapshot, ignore output until it.
                            resync = true;
                            let m = ClientMsg::Attach {
                                session,
                                from_seq: None,
                            };
                            if let Err(e) = client.send(m) {
                                return Outcome::Failed(e.into());
                            }
                        }
                    }
                },
                HostMsg::SessionState { session: s, state } if s == session => {
                    if !matches!(state, SessionState::Booting | SessionState::Running) {
                        return Outcome::SessionEnded(state_str(&state));
                    }
                }
                HostMsg::Error { code, message } => {
                    return Outcome::Failed(host_error(code, &message));
                }
                _ => {}
            },
        }
    }
    Outcome::HostGone
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode, m: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, m)
    }
    fn ctrl(c: char) -> KeyEvent {
        key(KeyCode::Char(c), KeyModifiers::CONTROL)
    }
    fn ch(c: char) -> KeyEvent {
        key(KeyCode::Char(c), KeyModifiers::NONE)
    }

    #[test]
    fn plain_keys() {
        assert_eq!(key_bytes(&ch('a')).unwrap(), b"a");
        assert_eq!(key_bytes(&ch('é')).unwrap(), "é".as_bytes());
        assert_eq!(key_bytes(&ctrl('c')).unwrap(), vec![3]);
        assert_eq!(key_bytes(&ctrl('C')).unwrap(), vec![3]);
        assert_eq!(
            key_bytes(&key(KeyCode::Enter, KeyModifiers::NONE)).unwrap(),
            b"\r"
        );
        assert_eq!(
            key_bytes(&key(KeyCode::Up, KeyModifiers::NONE)).unwrap(),
            b"\x1b[A"
        );
        assert_eq!(
            key_bytes(&key(KeyCode::Up, KeyModifiers::CONTROL)).unwrap(),
            b"\x1b[1;5A"
        );
        assert_eq!(
            key_bytes(&key(KeyCode::Delete, KeyModifiers::NONE)).unwrap(),
            b"\x1b[3~"
        );
        assert_eq!(
            key_bytes(&key(KeyCode::F(1), KeyModifiers::NONE)).unwrap(),
            b"\x1bOP"
        );
        assert_eq!(
            key_bytes(&key(KeyCode::F(5), KeyModifiers::NONE)).unwrap(),
            b"\x1b[15~"
        );
        assert_eq!(
            key_bytes(&key(KeyCode::Char('x'), KeyModifiers::ALT)).unwrap(),
            b"\x1bx"
        );
        assert_eq!(
            key_bytes(&key(KeyCode::Backspace, KeyModifiers::NONE)).unwrap(),
            vec![0x7f]
        );
        let mut rel = ch('a');
        rel.kind = KeyEventKind::Release;
        assert!(key_bytes(&rel).is_none());
    }

    #[test]
    fn chord_detaches() {
        let mut c = Chord::default();
        assert_eq!(c.key(&ctrl(']')), KeyAction::Nothing);
        assert_eq!(c.key(&ch('d')), KeyAction::Detach);
        // Unix reports Ctrl+] as Ctrl+5.
        assert_eq!(c.key(&ctrl('5')), KeyAction::Nothing);
        assert_eq!(c.key(&ch('d')), KeyAction::Detach);
    }

    #[test]
    fn chord_twice_sends_literal() {
        let mut c = Chord::default();
        assert_eq!(c.key(&ctrl(']')), KeyAction::Nothing);
        assert_eq!(c.key(&ctrl(']')), KeyAction::Send(vec![0x1d]));
        // The chord is over: a plain d is forwarded.
        assert_eq!(c.key(&ch('d')), KeyAction::Send(b"d".to_vec()));
    }

    #[test]
    fn chord_other_key_forwards_both() {
        let mut c = Chord::default();
        assert_eq!(c.key(&ctrl(']')), KeyAction::Nothing);
        assert_eq!(c.key(&ch('x')), KeyAction::Send(vec![0x1d, b'x']));
    }

    #[test]
    fn events_map_to_messages() {
        let s = SessionId(7);
        let mut c = Chord::default();
        assert_eq!(
            term_action(&Event::Resize(100, 40), &mut c, s),
            TermAction::Msg(ClientMsg::Resize {
                session: s,
                size: Size {
                    cols: 100,
                    rows: 40
                }
            })
        );
        assert_eq!(
            term_action(&Event::Resize(0, 40), &mut c, s),
            TermAction::Nothing
        );
        assert_eq!(
            term_action(&Event::Key(ch('y')), &mut c, s),
            TermAction::Msg(ClientMsg::Input {
                session: s,
                bytes: b"y".to_vec()
            })
        );
        assert_eq!(
            term_action(&Event::Paste("hi".into()), &mut c, s),
            TermAction::Msg(ClientMsg::Input {
                session: s,
                bytes: b"hi".to_vec()
            })
        );
        assert_eq!(
            term_action(&Event::FocusGained, &mut c, s),
            TermAction::Nothing
        );
    }
}
