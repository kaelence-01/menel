//! App shortcuts. They are intercepted before a key reaches the terminal. Almost all use
//! Ctrl+Shift, so plain Ctrl combinations keep working inside programs. The exceptions are the
//! zoom keys (Ctrl+= / Ctrl++ / Ctrl+- / Ctrl+0), the same as Windows Terminal and browsers.
//! Ctrl+Shift+- is left alone because it types Ctrl+_ (undo in readline and Emacs). The only `Alt`
//! chords MENEL takes are `Alt+arrow` and `Alt+Shift+arrow`; every other one goes to the program.

use std::time::{Duration, Instant};

use menel_ipc::msg::SessionId;

use crate::input::{Key, Mods};
use crate::layout::Side;

/// How long the second press of the kill shortcut counts as a confirmation.
const KILL_CONFIRM_WINDOW: Duration = Duration::from_secs(3);

/// An action triggered by a shortcut.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shortcut {
    /// Ctrl+Shift+T: new tab in the focused tab's project and folder.
    NewTabHere,
    /// Ctrl+Shift+W: kill the focused session (asks for confirmation).
    KillFocused,
    /// Ctrl+Shift+D: split the focused pane; a picker asks on which side the new tab opens.
    Split,
    /// Ctrl+Shift+G: next layout preset of the shown project.
    CyclePreset,
    /// Ctrl+Shift+B: show or hide the right panel.
    ToggleRightPanel,
    /// Ctrl+Shift+A: open the oldest attention item.
    OpenAttention,
    /// Ctrl+Shift+C or Ctrl+Insert: copy the visible text of the focused session.
    Copy,
    /// Ctrl+Shift+V or Shift+Insert: paste.
    Paste,
    /// Scroll half a screen up (Ctrl+Shift+PageUp, Shift+PageUp).
    ScrollUp,
    /// Scroll half a screen down (Ctrl+Shift+PageDown, Shift+PageDown).
    ScrollDown,
    /// Ctrl+Tab: next session.
    NextSession,
    /// Ctrl+Shift+Tab: previous session.
    PrevSession,
    /// Ctrl+= or Ctrl++: larger terminal font.
    ZoomIn,
    /// Ctrl+-: smaller terminal font.
    ZoomOut,
    /// Ctrl+0: font size from the config.
    ZoomReset,
    /// Ctrl+Shift+P: open or close the command palette.
    Palette,
    /// Ctrl+Shift+F: open or close the scrollback search of the focused session.
    Find,
    /// Ctrl+Shift+R: rename the focused session.
    Rename,
    /// Alt+arrow: focus the neighbouring pane on that side.
    FocusPane(Side),
    /// Alt+Shift+arrow: move the focused pane's divider on that side by one step.
    ResizePane(Side),
}

/// The shortcut for a key press, if any. `Alt` chords belong to the program except `Alt+arrow`
/// and `Alt+Shift+arrow` (without Ctrl).
pub fn shortcut(key: &Key, mods: Mods) -> Option<Shortcut> {
    if mods.alt {
        if mods.ctrl {
            return None;
        }
        let side = match key {
            Key::Left => Side::Left,
            Key::Right => Side::Right,
            Key::Up => Side::Up,
            Key::Down => Side::Down,
            _ => return None,
        };
        return Some(if mods.shift {
            Shortcut::ResizePane(side)
        } else {
            Shortcut::FocusPane(side)
        });
    }
    match (key, mods.ctrl, mods.shift) {
        (Key::Tab, true, false) => Some(Shortcut::NextSession),
        (Key::Tab, true, true) => Some(Shortcut::PrevSession),
        (Key::Insert, true, false) => Some(Shortcut::Copy),
        (Key::Insert, false, true) => Some(Shortcut::Paste),
        (Key::PageUp, _, true) => Some(Shortcut::ScrollUp),
        (Key::PageDown, _, true) => Some(Shortcut::ScrollDown),
        (Key::Char(s), true, _) if s == "=" || s == "+" => Some(Shortcut::ZoomIn),
        (Key::Char(s), true, false) if s == "-" => Some(Shortcut::ZoomOut),
        (Key::Char(s), true, false) if s == "0" => Some(Shortcut::ZoomReset),
        (Key::Char(s), true, true) => match s.to_ascii_lowercase().as_str() {
            "t" => Some(Shortcut::NewTabHere),
            "w" => Some(Shortcut::KillFocused),
            "d" => Some(Shortcut::Split),
            "g" => Some(Shortcut::CyclePreset),
            "b" => Some(Shortcut::ToggleRightPanel),
            "a" => Some(Shortcut::OpenAttention),
            "c" => Some(Shortcut::Copy),
            "v" => Some(Shortcut::Paste),
            "p" => Some(Shortcut::Palette),
            "f" => Some(Shortcut::Find),
            "r" => Some(Shortcut::Rename),
            _ => None,
        },
        _ => None,
    }
}

/// Two-step confirmation for killing a session.
#[derive(Debug, Default)]
pub struct KillConfirm {
    pending: Option<(SessionId, Instant)>,
}

impl KillConfirm {
    /// Registers a press on `id`; true when it confirms a press of less than 3 s ago.
    pub fn press(&mut self, id: SessionId, now: Instant) -> bool {
        match self.pending.take() {
            Some((p, at)) if p == id && now.saturating_duration_since(at) < KILL_CONFIRM_WINDOW => {
                true
            }
            _ => {
                self.pending = Some((id, now));
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CS: Mods = Mods {
        ctrl: true,
        alt: false,
        shift: true,
    };

    fn ch(s: &str) -> Key {
        Key::Char(s.into())
    }

    #[test]
    fn ctrl_shift_letters_map_to_actions() {
        assert_eq!(shortcut(&ch("T"), CS), Some(Shortcut::NewTabHere));
        assert_eq!(shortcut(&ch("w"), CS), Some(Shortcut::KillFocused));
        assert_eq!(shortcut(&ch("G"), CS), Some(Shortcut::CyclePreset));
        assert_eq!(shortcut(&ch("D"), CS), Some(Shortcut::Split));
        assert_eq!(shortcut(&ch("d"), CS), Some(Shortcut::Split));
        assert_eq!(shortcut(&ch("B"), CS), Some(Shortcut::ToggleRightPanel));
        assert_eq!(shortcut(&ch("A"), CS), Some(Shortcut::OpenAttention));
        assert_eq!(shortcut(&ch("C"), CS), Some(Shortcut::Copy));
        assert_eq!(shortcut(&ch("V"), CS), Some(Shortcut::Paste));
        assert_eq!(shortcut(&ch("P"), CS), Some(Shortcut::Palette));
        assert_eq!(shortcut(&ch("X"), CS), None);
    }

    #[test]
    fn insert_chords_copy_and_paste() {
        let ctrl = Mods {
            ctrl: true,
            ..Mods::default()
        };
        let shift = Mods {
            shift: true,
            ..Mods::default()
        };
        assert_eq!(shortcut(&Key::Insert, ctrl), Some(Shortcut::Copy));
        assert_eq!(shortcut(&Key::Insert, shift), Some(Shortcut::Paste));
        assert_eq!(shortcut(&Key::Insert, Mods::default()), None);
        assert_eq!(shortcut(&Key::Insert, CS), None);
    }

    #[test]
    fn find_and_rename_need_shift() {
        for (lower, upper, want) in [("f", "F", Shortcut::Find), ("r", "R", Shortcut::Rename)] {
            assert_eq!(shortcut(&ch(lower), CS), Some(want));
            assert_eq!(shortcut(&ch(upper), CS), Some(want));
            // Plain Ctrl+F / Ctrl+R stay with the shell (readline search).
            let ctrl = Mods {
                ctrl: true,
                ..Mods::default()
            };
            assert_eq!(shortcut(&ch(lower), ctrl), None);
        }
    }

    #[test]
    fn zoom_keys() {
        let ctrl = Mods {
            ctrl: true,
            ..Mods::default()
        };
        assert_eq!(shortcut(&ch("="), ctrl), Some(Shortcut::ZoomIn));
        assert_eq!(shortcut(&ch("+"), ctrl), Some(Shortcut::ZoomIn));
        // US layout: Ctrl+Shift+= arrives as "+" with Shift.
        assert_eq!(shortcut(&ch("+"), CS), Some(Shortcut::ZoomIn));
        assert_eq!(shortcut(&ch("-"), ctrl), Some(Shortcut::ZoomOut));
        assert_eq!(shortcut(&ch("0"), ctrl), Some(Shortcut::ZoomReset));
        assert_eq!(shortcut(&ch("_"), CS), None);
        assert_eq!(shortcut(&ch("-"), Mods::default()), None);
        assert_eq!(shortcut(&ch("0"), Mods::default()), None);
    }

    #[test]
    fn plain_ctrl_letters_reach_the_terminal() {
        let ctrl = Mods {
            ctrl: true,
            alt: false,
            shift: false,
        };
        assert_eq!(shortcut(&ch("c"), ctrl), None);
        assert_eq!(shortcut(&ch("t"), ctrl), None);
    }

    #[test]
    fn tab_and_scroll_shortcuts() {
        let ctrl = Mods {
            ctrl: true,
            ..Mods::default()
        };
        let shift = Mods {
            shift: true,
            ..Mods::default()
        };
        assert_eq!(shortcut(&Key::Tab, ctrl), Some(Shortcut::NextSession));
        assert_eq!(shortcut(&Key::Tab, CS), Some(Shortcut::PrevSession));
        assert_eq!(shortcut(&Key::PageUp, shift), Some(Shortcut::ScrollUp));
        assert_eq!(shortcut(&Key::PageDown, CS), Some(Shortcut::ScrollDown));
        assert_eq!(shortcut(&Key::PageUp, Mods::default()), None);
        assert_eq!(shortcut(&Key::Tab, shift), None);
    }

    #[test]
    fn alt_arrows_focus_and_alt_shift_arrows_resize() {
        let alt = Mods {
            alt: true,
            ..Mods::default()
        };
        let alt_shift = Mods { shift: true, ..alt };
        for (key, side) in [
            (Key::Left, Side::Left),
            (Key::Right, Side::Right),
            (Key::Up, Side::Up),
            (Key::Down, Side::Down),
        ] {
            assert_eq!(shortcut(&key, alt), Some(Shortcut::FocusPane(side)));
            assert_eq!(shortcut(&key, alt_shift), Some(Shortcut::ResizePane(side)));
        }
    }

    #[test]
    fn other_alt_chords_still_reach_the_program() {
        let alt = Mods {
            alt: true,
            ..Mods::default()
        };
        let alt_ctrl = Mods { ctrl: true, ..alt };
        assert_eq!(shortcut(&ch("a"), alt), None);
        assert_eq!(shortcut(&Key::Tab, alt), None);
        assert_eq!(shortcut(&Key::Left, alt_ctrl), None);
        assert_eq!(
            shortcut(
                &Key::Left,
                Mods {
                    shift: true,
                    ..alt_ctrl
                }
            ),
            None
        );
        assert_eq!(
            shortcut(
                &ch("t"),
                Mods {
                    shift: true,
                    ..alt_ctrl
                }
            ),
            None
        );
    }

    #[test]
    fn kill_needs_a_second_press_within_three_seconds() {
        let mut k = KillConfirm::default();
        let t0 = Instant::now();
        let id = SessionId(1);
        assert!(!k.press(id, t0));
        assert!(k.press(id, t0 + Duration::from_secs(2)));
        // Confirmed: the next press starts over.
        assert!(!k.press(id, t0 + Duration::from_secs(2)));
        assert!(!k.press(id, t0 + Duration::from_secs(6)));
        // A different session never confirms.
        assert!(!k.press(SessionId(2), t0 + Duration::from_secs(7)));
    }
}
