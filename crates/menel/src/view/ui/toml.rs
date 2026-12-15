//! The read-only TOML panel of the Settings tab (ADR-0017 §2): a tokenizer that only has to colour
//! text, and the component that draws it. It never rejects input; broken TOML still gets lines.

use menel_render::{FontWeight, Rect};

use crate::view::canvas::{Canvas, Style, rect};
use crate::view::theme::{
    CYAN, DIM, FAILED, FAILED_FILL, NEBULA, PROJECT_LIME, SILVER, STAR, VOID, radius, size, space,
    text,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TomlTok {
    Comment,
    Table,
    Key,
    Str,
    Punct,
    Other,
}

/// The runs of one source line; their texts joined give the line back, whitespace included.
pub(crate) type TomlLine = Vec<(String, TomlTok)>;

/// Splits `text` into lines of coloured runs. Multi-line strings keep their state between lines.
pub(crate) fn highlight_toml(text: &str) -> Vec<TomlLine> {
    let mut open: Option<&'static str> = None;
    text.lines().map(|l| highlight_line(l, &mut open)).collect()
}

struct Runs(TomlLine);

impl Runs {
    fn push(&mut self, text: &str, tok: TomlTok) {
        if text.is_empty() {
            return;
        }
        self.0.push((text.to_owned(), tok));
    }
}

fn highlight_line(line: &str, open: &mut Option<&'static str>) -> TomlLine {
    let chars: Vec<char> = line.chars().collect();
    let take = |a: usize, b: usize| chars[a..b].iter().collect::<String>();
    let mut out = Runs(Vec::new());
    let mut i = 0;

    if let Some(delim) = *open {
        match find(&chars, i, delim) {
            Some(end) => {
                out.push(&take(0, end + 3), TomlTok::Str);
                i = end + 3;
                *open = None;
            }
            None => {
                out.push(line, TomlTok::Str);
                return out.0;
            }
        }
    } else if let Some(end) = table_end(&chars) {
        let start = chars.iter().position(|c| !c.is_whitespace()).unwrap_or(0);
        out.push(&take(0, start), TomlTok::Other);
        out.push(&take(start, end), TomlTok::Table);
        i = end;
    }

    // Nesting of `{` and `[` in a value: a `,` inside an inline table starts a new key.
    let mut stack: Vec<char> = Vec::new();
    let mut key_next = i == 0;
    while i < chars.len() {
        let ch = chars[i];
        let start = i;
        if ch == '#' {
            out.push(&take(i, chars.len()), TomlTok::Comment);
            break;
        } else if ch.is_whitespace() {
            while i < chars.len() && chars[i].is_whitespace() {
                i += 1;
            }
            out.push(&take(start, i), TomlTok::Other);
        } else if ch == '"' || ch == '\'' {
            let triple = chars[i..].starts_with(&[ch, ch, ch]);
            let tok = if key_next { TomlTok::Key } else { TomlTok::Str };
            if triple {
                let delim = if ch == '"' { "\"\"\"" } else { "'''" };
                match find(&chars, i + 3, delim) {
                    Some(end) => i = end + 3,
                    None => {
                        i = chars.len();
                        *open = Some(delim);
                    }
                }
            } else {
                i += 1;
                while i < chars.len() && chars[i] != ch {
                    i += if ch == '"' && chars[i] == '\\' { 2 } else { 1 };
                }
                i = (i + 1).min(chars.len());
            }
            out.push(&take(start, i), tok);
        } else if punct(ch, key_next) {
            i += 1;
            match ch {
                '=' => key_next = false,
                '{' => {
                    stack.push('{');
                    key_next = true;
                }
                '[' => stack.push('['),
                '}' | ']' => {
                    stack.pop();
                    key_next = false;
                }
                ',' => key_next = stack.last() == Some(&'{'),
                _ => {}
            }
            out.push(&take(start, i), TomlTok::Punct);
        } else {
            while i < chars.len()
                && !chars[i].is_whitespace()
                && !punct(chars[i], key_next)
                && !"#\"'".contains(chars[i])
            {
                i += 1;
            }
            let tok = if key_next {
                TomlTok::Key
            } else {
                TomlTok::Other
            };
            out.push(&take(start, i), tok);
        }
    }
    out.0
}

/// `.` and `:` split dotted keys, but belong to the value in `1.5` or `10:30:00`.
fn punct(ch: char, key_next: bool) -> bool {
    "=,{}[]".contains(ch) || (key_next && ".:".contains(ch))
}

fn find(chars: &[char], from: usize, delim: &str) -> Option<usize> {
    let d: Vec<char> = delim.chars().collect();
    (from..chars.len()).find(|&k| chars[k..].starts_with(&d))
}

/// End (exclusive) of a `[table]` or `[[array]]` header that opens the line, if it is one.
fn table_end(chars: &[char]) -> Option<usize> {
    let start = chars.iter().position(|c| !c.is_whitespace())?;
    if chars[start] != '[' {
        return None;
    }
    let (open, close) = if chars.get(start + 1) == Some(&'[') {
        (2, "]]")
    } else {
        (1, "]")
    };
    find(chars, start + open, close).map(|k| k + close.len())
}

fn token_style(tok: TomlTok) -> Style {
    let base = text::DATA;
    match tok {
        TomlTok::Comment => base.color(DIM),
        TomlTok::Table => Style {
            weight: FontWeight::Semibold,
            ..base.color(STAR)
        },
        TomlTok::Key => base.color(SILVER),
        TomlTok::Str => base.color(PROJECT_LIME),
        TomlTok::Punct => base.color(DIM),
        TomlTok::Other => base,
    }
}

/// A read-only code panel in `r`: VOID with a NEBULA border, the line numbers of `lines` from
/// `scroll` in a DIM gutter, and the runs in `text::DATA`, clipped at the right edge, never
/// wrapped. `mark` (first and last line, inclusive) gets a NEBULA band and a CYAN
/// `size::ACCENT_BAR` edge; `error_line` a FAILED one, which wins over the mark.
pub(crate) fn toml_view(
    c: &mut Canvas<'_>,
    r: Rect,
    lines: &[TomlLine],
    scroll: usize,
    mark: Option<(usize, usize)>,
    error_line: Option<usize>,
) {
    c.fill_bordered(r, VOID, radius::CONTROL, NEBULA);
    let (border, inset) = (c.px(size::BORDER), c.px(space::S));
    let (line_h, gutter) = (c.px(size::FORM_LINE_H), c.px(size::TOML_GUTTER_W));
    let edge = c.px(size::ACCENT_BAR);
    let code_x = r.x + gutter + inset;
    let right = r.x + r.w - inset;
    let visible = ((r.h - 2.0 * inset) / line_h).floor().max(0.0) as usize;

    for (row, (idx, line)) in lines.iter().enumerate().skip(scroll).enumerate() {
        if row >= visible {
            break;
        }
        let y = r.y + inset + row as f32 * line_h;
        let cy = y + line_h / 2.0;
        let band = rect(r.x + border, y, (r.w - 2.0 * border).max(0.0), line_h);
        if error_line == Some(idx) {
            c.fill(band, FAILED_FILL, 0.0);
            c.fill(rect(band.x, y, edge, line_h), FAILED, 0.0);
        } else if mark.is_some_and(|(a, b)| (a..=b).contains(&idx)) {
            c.fill(band, NEBULA, 0.0);
            c.fill(rect(band.x, y, edge, line_h), CYAN, 0.0);
        }
        c.text_right(
            r.x + gutter,
            cy,
            &(idx + 1).to_string(),
            text::DATA.color(DIM),
        );
        let mut x = code_x;
        for (run, tok) in line {
            if x >= right {
                break;
            }
            x += c.text(x, cy, run, token_style(*tok), Some(right - x));
        }
    }
}
