//! Update dialog: dims the window and draws a small card with Update / Later (ADR-0010).

use super::canvas::{Canvas, rect};
use super::theme::{CYAN, NEBULA_2, OBSIDIAN, SCRIM, WAITING, radius, size, space, text};
use super::ui::{self, ButtonKind};
use super::vm::{Hit, UpdateState, UpdateView};

/// One line of the card: its text and style.
struct Line {
    text: String,
    style: super::canvas::Style,
}

pub(super) fn draw(c: &mut Canvas<'_>, u: &UpdateView, width: f32, height: f32) {
    c.fill(rect(0.0, 0.0, width, height), SCRIM, 0.0);

    let meta = |t: &str| Line {
        text: t.to_string(),
        style: text::META,
    };
    let (title, lines, notes, confirm, dismiss) = match &u.state {
        UpdateState::Available {
            version,
            restarts_host,
        } => {
            let mut lines = vec![meta(&format!("You have v{}.", u.current))];
            if *restarts_host {
                lines.push(Line {
                    text: "This update restarts the session host: running sessions will end."
                        .into(),
                    style: text::META.color(WAITING),
                });
                lines.push(meta("MENEL restarts once the update is installed."));
            } else {
                lines.push(meta(
                    "Your sessions stay open; MENEL restarts once the update is installed.",
                ));
                lines.push(meta(
                    "The session host moves to the new version the next time it starts.",
                ));
            }
            (
                format!("MENEL v{version} is available"),
                lines,
                true,
                "Update",
                "Later",
            )
        }
        UpdateState::Failed { version, message } => (
            format!("The update to v{version} failed"),
            vec![
                meta(message),
                meta("Your installed version was left as it was."),
            ],
            false,
            "Retry",
            "Close",
        ),
        _ => return,
    };

    let pad = c.px(space::XL);
    let (title_h, line_h) = (c.px(size::SECTION_H), c.px(space::XXL));
    let button_h = c.px(size::CONTROL_H);
    let before_buttons = c.px(space::L);
    let rows = lines.len() + usize::from(notes);
    let card_h = pad + title_h + rows as f32 * line_h + before_buttons + button_h + pad;

    let margin = c.px(space::XXL);
    let card_w = c.px(size::DIALOG_W).min(width - 2.0 * margin).max(0.0);
    let (x, y) = ((width - card_w) / 2.0, c.px(size::PALETTE_TOP));
    let area = rect(x, y, card_w, card_h);

    // Four strips around the card, as in the palette: a click between two lines must not close it.
    let (right, bottom) = (x + card_w, y + card_h);
    let strips = [
        rect(0.0, 0.0, width, y),
        rect(0.0, bottom, width, height - bottom),
        rect(0.0, y, x, card_h),
        rect(right, y, width - right, card_h),
    ];
    for s in strips {
        if s.w > 0.0 && s.h > 0.0 {
            c.hit(s, Hit::UpdateLater);
        }
    }
    c.fill_bordered(area, OBSIDIAN, radius::CARD, NEBULA_2);

    let inner = (card_w - 2.0 * pad).max(0.0);
    let tx = x + pad;
    let mut top = y + pad;
    c.text(tx, top + title_h / 2.0, &title, text::TITLE, Some(inner));
    top += title_h;
    for line in &lines {
        c.text(tx, top + line_h / 2.0, &line.text, line.style, Some(inner));
        top += line_h;
    }
    if notes {
        let st = text::META.color(CYAN);
        let w = c.text(tx, top + line_h / 2.0, "Release notes", st, Some(inner));
        c.hit(rect(tx, top, w, line_h), Hit::UpdateNotes);
        top += line_h;
    }

    let top = top + before_buttons;
    let ok = ui::button(c, right - pad, top, confirm, ButtonKind::Primary);
    c.hit(ok, Hit::UpdateConfirm);
    let later = ui::button(
        c,
        ok.x - c.px(space::M),
        top,
        dismiss,
        ButtonKind::Secondary,
    );
    c.hit(later, Hit::UpdateLater);
}
