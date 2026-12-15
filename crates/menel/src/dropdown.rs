//! The open list of a select (`docs/product/ui.md`, *select*). Pure state and key handling;
//! `view::ui::dropdown` draws it. The form that owns it knows which select it belongs to: the
//! focused one.

use crate::input::Key;
use crate::view::vm::DropdownView;

/// The options of the open select, the one the keyboard is on and the one chosen when it opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dropdown {
    pub options: Vec<String>,
    pub highlighted: usize,
    pub current: usize,
}

/// What a key did to an open list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// The list stays open; the highlight may have moved.
    Stay,
    /// Choose this option and close.
    Pick(usize),
    /// Close without choosing.
    Close,
}

/// Rows a page key moves.
const PAGE: usize = 8;

impl Dropdown {
    /// `current` is clamped into `options`, which must not be empty.
    pub fn new(options: Vec<String>, current: usize) -> Self {
        let current = current.min(options.len().saturating_sub(1));
        Self {
            options,
            highlighted: current,
            current,
        }
    }

    pub fn view(&self) -> DropdownView {
        DropdownView {
            options: self.options.clone(),
            highlighted: self.highlighted,
            current: self.current,
        }
    }

    /// `↑`/`↓`, `PageUp`/`PageDown`, `Home`/`End` move without wrapping; `Enter` and `Space`
    /// choose; `Esc` and `Tab` close. Other keys are swallowed so they do not reach the form
    /// under the list.
    pub fn key(&mut self, key: &Key) -> Step {
        let last = self.options.len().saturating_sub(1);
        let h = self.highlighted;
        self.highlighted = match key {
            Key::Up => h.saturating_sub(1),
            Key::Down => (h + 1).min(last),
            Key::PageUp => h.saturating_sub(PAGE),
            Key::PageDown => (h + PAGE).min(last),
            Key::Home => 0,
            Key::End => last,
            Key::Enter => return Step::Pick(h),
            Key::Char(s) if s == " " => return Step::Pick(h),
            Key::Escape | Key::Tab => return Step::Close,
            _ => h,
        };
        Step::Stay
    }
}

/// Whether `key` opens a closed select: `Enter`, `Space`, `↓` or `↑`. `←`/`→` still step
/// through the values without opening it.
pub fn opens(key: &Key) -> bool {
    match key {
        Key::Enter | Key::Up | Key::Down => true,
        Key::Char(s) => s == " ",
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(n: usize, current: usize) -> Dropdown {
        Dropdown::new((0..n).map(|i| format!("o{i}")).collect(), current)
    }

    #[test]
    fn it_opens_on_the_current_option() {
        let d = list(4, 2);
        assert_eq!((d.highlighted, d.current), (2, 2));
        assert_eq!(list(3, 9).current, 2);
    }

    #[test]
    fn arrows_move_without_wrapping() {
        let mut d = list(3, 0);
        assert_eq!(d.key(&Key::Up), Step::Stay);
        assert_eq!(d.highlighted, 0);
        d.key(&Key::Down);
        d.key(&Key::Down);
        d.key(&Key::Down);
        assert_eq!(d.highlighted, 2);
        d.key(&Key::Home);
        assert_eq!(d.highlighted, 0);
        d.key(&Key::End);
        assert_eq!(d.highlighted, 2);
        let mut d = list(20, 0);
        d.key(&Key::PageDown);
        assert_eq!(d.highlighted, PAGE);
        d.key(&Key::PageUp);
        assert_eq!(d.highlighted, 0);
    }

    #[test]
    fn enter_and_space_pick_escape_and_tab_close() {
        let mut d = list(3, 1);
        d.key(&Key::Down);
        assert_eq!(d.key(&Key::Enter), Step::Pick(2));
        assert_eq!(d.key(&Key::Char(" ".into())), Step::Pick(2));
        assert_eq!(d.key(&Key::Escape), Step::Close);
        assert_eq!(d.key(&Key::Tab), Step::Close);
        assert_eq!(d.key(&Key::Char("x".into())), Step::Stay);
        assert_eq!(d.highlighted, 2);
    }

    #[test]
    fn enter_space_and_vertical_arrows_open_a_select() {
        assert!(opens(&Key::Enter));
        assert!(opens(&Key::Char(" ".into())));
        assert!(opens(&Key::Down));
        assert!(opens(&Key::Up));
        assert!(!opens(&Key::Left));
        assert!(!opens(&Key::Char("a".into())));
    }
}
