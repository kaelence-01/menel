//! The update chip of the command line and its popover (ADR-0017 §5).
//!
//! The chip is the only part of the window that talks about updates on its own; a click opens the
//! popover above it. `plan` decides what each state shows, `popover` draws it.

use super::canvas::{Canvas, Style, rect};
use super::theme::{CYAN, FAILED, NEBULA_2, WAITING, format_mem, size, space, text};
use super::ui::{self, ButtonKind, ChipKind};
use super::vm::{Hit, UpdateState, UpdateView};
use menel_render::{Rect, Rgba};

/// Most session names the restart warning lists before "and N more".
const NAMES_SHOWN: usize = 4;
/// Most wrapped lines of the release summary the popover shows.
const SUMMARY_LINES: usize = 8;
/// Most wrapped lines of a failure message the popover shows.
const MESSAGE_LINES: usize = 3;

/// The chip's kind and label, or `None` when nothing is to be said.
pub(crate) fn chip_of(u: &UpdateView) -> Option<(ChipKind, String)> {
    Some(match &u.state {
        UpdateState::Idle => (ChipKind::Done, format!("✓ v{}", u.installed.as_ref()?)),
        UpdateState::Available {
            version,
            restarts_host: false,
        } => (ChipKind::Accent, format!("v{version} ready")),
        UpdateState::Available {
            version,
            restarts_host: true,
        } => (ChipKind::Warning, format!("v{version} · restarts")),
        UpdateState::Downloading { fraction, .. } => {
            let pct = (fraction.clamp(0.0, 1.0) * 100.0).round() as u32;
            (ChipKind::Progress, format!("↓ {pct}%"))
        }
        UpdateState::Installing { .. } => (ChipKind::Progress, "Installing…".to_owned()),
        UpdateState::Failed { .. } => (ChipKind::Failed, "Update failed".to_owned()),
    })
}

/// "Your N sessions keep running." in the singular when it is one.
pub(crate) fn keep_running(n: usize) -> String {
    match n {
        0 => "No sessions are running.".to_owned(),
        1 => "Your 1 session keeps running.".to_owned(),
        n => format!("Your {n} sessions keep running."),
    }
}

/// Draws the chip with its right edge at `right`, centred on `cy`, and registers its click.
pub(super) fn chip(c: &mut Canvas<'_>, u: &UpdateView, right: f32, cy: f32) -> Option<Rect> {
    let (kind, label) = chip_of(u)?;
    let r = ui::chip_button(c, right, cy, &label, kind);
    c.hit(r, Hit::UpdateChip);
    Some(r)
}

/// One line of the popover.
enum Row {
    Title(String),
    Line(String, Style),
    Link(String, Hit),
    Meter(f32),
    Gap,
    Buttons(Vec<(&'static str, ButtonKind, Hit)>),
}

fn row_height(c: &Canvas<'_>, row: &Row) -> f32 {
    let line = c.px(size::FORM_LINE_H);
    match row {
        Row::Title(_) => line + c.px(space::XS),
        Row::Line(..) | Row::Link(..) => line,
        Row::Meter(_) => c.px(space::XL),
        Row::Gap => c.px(space::M),
        Row::Buttons(_) => c.px(size::CONTROL_H),
    }
}

/// Wraps `lines` to `w` and keeps at most `max` rows.
fn wrapped(c: &mut Canvas<'_>, lines: &[String], st: Style, w: f32, max: usize) -> Vec<Row> {
    let mut rows: Vec<Row> = lines
        .iter()
        .flat_map(|l| ui::wrap_lines(c, l, st, w))
        .map(|l| Row::Line(l, st))
        .collect();
    if rows.len() > max {
        rows.truncate(max);
        if let Some(Row::Line(last, _)) = rows.last_mut() {
            last.push('…');
        }
    }
    rows
}

fn plan(c: &mut Canvas<'_>, u: &UpdateView, w: f32) -> (Vec<Row>, Rgba) {
    let meta = text::META;
    let mut rows = Vec::new();
    let mut border = NEBULA_2;
    match &u.state {
        UpdateState::Idle => {
            let version = u.installed.as_deref().unwrap_or(&u.current);
            rows.push(Row::Title(format!("MENEL updated to v{version}")));
            rows.push(Row::Line("You are on the latest version.".into(), meta));
            rows.push(Row::Gap);
            rows.push(Row::Buttons(vec![(
                "What's new",
                ButtonKind::Primary,
                Hit::UpdateDetails,
            )]));
        }
        UpdateState::Available {
            version,
            restarts_host: false,
        } => {
            rows.push(Row::Title(format!("Update to v{version}")));
            summary_rows(c, u, w, &mut rows);
            rows.push(Row::Gap);
            rows.push(Row::Line(keep_running(u.sessions.len()), meta));
            rows.push(Row::Gap);
            rows.push(Row::Buttons(vec![
                ("Update", ButtonKind::Primary, Hit::UpdateConfirm),
                ("Later", ButtonKind::Secondary, Hit::UpdateLater),
                ("Details", ButtonKind::Secondary, Hit::UpdateDetails),
            ]));
        }
        UpdateState::Available {
            version,
            restarts_host: true,
        } => {
            border = WAITING;
            rows.push(Row::Title(format!("v{version} restarts the session host")));
            if u.sessions.is_empty() {
                rows.push(Row::Line("No sessions are running.".into(), meta));
            } else {
                rows.push(Row::Line("These sessions will end:".into(), meta));
                for name in u.sessions.iter().take(NAMES_SHOWN) {
                    let line = format!("· {name}");
                    rows.extend(wrapped(c, &[line], text::BODY, w, 1));
                }
                if u.sessions.len() > NAMES_SHOWN {
                    let more = format!("and {} more", u.sessions.len() - NAMES_SHOWN);
                    rows.push(Row::Line(more, meta));
                }
            }
            rows.push(Row::Gap);
            if u.on_close {
                rows.push(Row::Line("It installs when you close MENEL.".into(), meta));
                rows.push(Row::Gap);
            }
            rows.push(Row::Buttons(vec![
                ("Update now", ButtonKind::Primary, Hit::UpdateConfirm),
                ("On close", ButtonKind::Secondary, Hit::UpdateOnClose),
                ("Details", ButtonKind::Secondary, Hit::UpdateDetails),
            ]));
        }
        UpdateState::Downloading { version, fraction } => {
            rows.push(Row::Title(format!("Downloading v{version}")));
            rows.push(Row::Meter(*fraction));
            let pct = (fraction.clamp(0.0, 1.0) * 100.0).round() as u32;
            let line = match &u.release {
                Some(r) if r.size > 0 => format!("{pct}% of {}", format_mem(r.size)),
                _ => format!("{pct}%"),
            };
            rows.push(Row::Line(line, meta));
        }
        UpdateState::Installing { version } => {
            rows.push(Row::Title(format!("Installing v{version}")));
            rows.push(Row::Meter(1.0));
            rows.push(Row::Line("MENEL restarts when it is done.".into(), meta));
        }
        UpdateState::Failed { version, message } => {
            border = FAILED;
            rows.push(Row::Title(format!("Update to v{version} failed")));
            rows.extend(wrapped(
                c,
                std::slice::from_ref(message),
                meta.color(FAILED),
                w,
                MESSAGE_LINES,
            ));
            rows.push(Row::Gap);
            rows.push(Row::Buttons(vec![
                ("Retry", ButtonKind::Primary, Hit::UpdateConfirm),
                ("Details", ButtonKind::Secondary, Hit::UpdateDetails),
            ]));
        }
    }
    (rows, border)
}

/// The summary lines, or the link to the release notes when the manifest has none.
fn summary_rows(c: &mut Canvas<'_>, u: &UpdateView, w: f32, rows: &mut Vec<Row>) {
    match u.release.as_ref().filter(|r| !r.summary.is_empty()) {
        Some(r) => rows.extend(wrapped(c, &r.summary, text::BODY, w, SUMMARY_LINES)),
        None => rows.push(Row::Link("See release notes".into(), Hit::UpdateNotes)),
    }
}

/// Draws the popover above `anchor` inside `bounds`, on the popup layer, when it is open.
pub(super) fn popover(c: &mut Canvas<'_>, u: &UpdateView, anchor: Rect, bounds: Rect) {
    if !u.popover {
        return;
    }
    let pad = c.px(space::XL);
    let w = c.px(size::POPOVER_W).min(bounds.w);
    let (rows, border) = plan(c, u, (w - 2.0 * pad).max(0.0));
    let h = 2.0 * pad + rows.iter().map(|r| row_height(c, r)).sum::<f32>();
    let content = ui::popover_bordered(c, anchor, w, h, bounds, border);
    c.set_popup(true);
    let card = rect(
        content.x - pad,
        content.y - pad,
        content.w + 2.0 * pad,
        content.h + 2.0 * pad,
    );
    c.hit(card, Hit::UpdatePopover);
    let mut y = content.y;
    for row in &rows {
        let rh = row_height(c, row);
        let cy = y + rh / 2.0;
        match row {
            Row::Title(t) => {
                let line = c.px(size::FORM_LINE_H);
                c.text(content.x, y + line / 2.0, t, text::TITLE, Some(content.w));
            }
            Row::Line(t, st) => {
                c.text(content.x, cy, t, *st, Some(content.w));
            }
            Row::Link(t, hit) => {
                let w = c.text(content.x, cy, t, text::META.color(CYAN), Some(content.w));
                c.hit(rect(content.x, y, w, rh), hit.clone());
            }
            Row::Meter(f) => ui::meter(c, rect(content.x, y, content.w, rh), *f),
            Row::Gap => {}
            Row::Buttons(items) => {
                let mut x = content.x;
                for (label, kind, hit) in items {
                    let bw = c.width(label, text::LABEL) + 2.0 * pad;
                    let r = ui::button(c, x + bw, y, label, *kind);
                    c.hit(r, hit.clone());
                    x = r.x + r.w + c.px(space::M);
                }
            }
        }
        y += rh;
    }
    c.set_popup(false);
}
