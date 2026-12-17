//! The General form (ADR-0017 §4) in the centre column of the Settings tab: the UI settings of
//! `config.toml` with the status line and Save under them. It draws what
//! `general::GeneralForm::view` describes and registers one hit per control.

use menel_render::Rect;

use super::canvas::{Canvas, rect};
use super::theme::{DIM, FAILED, NEBULA, SILVER, WAITING, size, space, text};
use super::ui::{self, ButtonKind};
use super::vm::{Dot, GeneralField, GeneralView, Hit, SettingsHit, StatusKind};

const RESTART: &str = "Applies after restart";
const TITLE_BAR_HINT: &str = "Applies the next time MENEL starts.";

fn hit(c: &mut Canvas<'_>, r: Rect, f: GeneralField) {
    c.hit(r, Hit::Settings(SettingsHit::General(f)));
}

/// Draws the form card over `area`. Returns where the select is while its list is open,
/// for [`dropdown`].
pub(super) fn draw(c: &mut Canvas<'_>, g: &GeneralView, area: Rect) -> Option<Rect> {
    ui::card(c, area);
    let pad = c.px(space::XL);
    let inner = rect(
        area.x + pad,
        area.y + pad,
        (area.w - 2.0 * pad).max(0.0),
        (area.h - 2.0 * pad).max(0.0),
    );
    let top = header(c, g, inner);
    let footer_top = footer(c, g, inner);
    fields(c, g, inner.x, top, inner.w, footer_top - c.px(space::L))
}

/// The open list of a select, under `anchor` and inside `bounds`.
pub(super) fn dropdown(c: &mut Canvas<'_>, g: &GeneralView, anchor: Rect, bounds: Rect) {
    let Some(d) = &g.dropdown else {
        return;
    };
    for (i, r) in ui::dropdown(c, anchor, d, bounds) {
        c.hit(r, Hit::Settings(SettingsHit::GeneralOption(i)));
    }
}

fn header(c: &mut Canvas<'_>, g: &GeneralView, inner: Rect) -> f32 {
    let (row, line) = (c.px(size::CONTROL_H), c.px(size::FORM_LINE_H));
    c.text(
        inner.x,
        inner.y + row / 2.0,
        "General",
        text::TITLE,
        Some(inner.w),
    );
    let mut y = inner.y + row;
    c.text(
        inner.x,
        y + line / 2.0,
        &g.path,
        text::DATA.color(SILVER),
        Some(inner.w),
    );
    y += line + c.px(space::M);
    let rule = c.px(size::BORDER);
    c.fill(rect(inner.x, y, inner.w, rule), NEBULA, 0.0);
    y + rule + c.px(space::L)
}

/// A label above a field, with "Applies after restart" at its right when `restart`. Returns the
/// box of the field.
fn labelled(c: &mut Canvas<'_>, x: f32, y: f32, w: f32, label: &str, restart: bool) -> Rect {
    ui::field_label(c, x, y, label);
    let line = c.px(size::FORM_LINE_H);
    if restart {
        c.text_right(x + w, y + line / 2.0, RESTART, text::META.color(WAITING));
    }
    rect(x, y + line + c.px(space::XS), w, c.px(size::FIELD_H))
}

fn text_field(c: &mut Canvas<'_>, g: &GeneralView, r: Rect, f: GeneralField, v: &str, ph: &str) {
    let focused = g.focus == f;
    let error = f == GeneralField::FontSize && g.size_error;
    ui::text_field_at(c, r, v, ph, focused, error, focused.then_some(g.caret));
    hit(c, r, f);
}

/// The fields down to `bottom`. Returns the focused select (shell or title bar) while its list is
/// open.
fn fields(
    c: &mut Canvas<'_>,
    g: &GeneralView,
    x: f32,
    y: f32,
    w: f32,
    bottom: f32,
) -> Option<Rect> {
    let line = c.px(size::FORM_LINE_H);
    let cell = line + c.px(space::XS) + c.px(size::FIELD_H);
    let (group, wide) = (c.px(space::L), c.px(space::XL));
    let two = w >= c.px(size::SETTINGS_PAIR_W);
    let col_w = if two { (w - wide) / 2.0 } else { w };
    let step = cell + group;
    let title = ui::group_title(c, x, y, w, "Interface");
    let y0 = title.y + title.h + c.px(space::M);
    let at = |i: usize| -> (f32, f32) {
        if two {
            (
                x + (i % 2) as f32 * (col_w + wide),
                y0 + (i / 2) as f32 * step,
            )
        } else {
            (x, y0 + i as f32 * step)
        }
    };
    let (cx, cy) = at(0);
    let r = labelled(c, cx, cy, col_w, "Font family", g.restart.font_family);
    text_field(c, g, r, GeneralField::FontFamily, &g.font_family, "default");
    let (cx, cy) = at(1);
    let r = labelled(c, cx, cy, col_w, "Font size", g.restart.font_size);
    text_field(c, g, r, GeneralField::FontSize, &g.font_size, "14");
    let (cx, cy) = at(2);
    let r = labelled(c, cx, cy, col_w, "Default shell", g.restart.shell);
    let shell_at = match &g.shell.other {
        None => {
            ui::select(c, r, &g.shell.label, g.focus == GeneralField::Shell, false);
            hit(c, r, GeneralField::Shell);
            r
        }
        Some(typed) => {
            let half = ((r.w - c.px(space::M)) / 2.0).max(0.0);
            let sel = rect(r.x, r.y, half, r.h);
            ui::select(
                c,
                sel,
                &g.shell.label,
                g.focus == GeneralField::Shell,
                false,
            );
            hit(c, sel, GeneralField::Shell);
            let other = rect(r.x + half + c.px(space::M), r.y, half, r.h);
            text_field(c, g, other, GeneralField::ShellOther, typed, "program");
            sel
        }
    };
    let (cx, cy) = at(3);
    let r = labelled(c, cx, cy, col_w, "Title bar", g.restart.title_bar);
    if !g.restart.title_bar {
        let line = c.px(size::FORM_LINE_H);
        c.text_right(
            cx + col_w,
            cy + line / 2.0,
            TITLE_BAR_HINT,
            text::META.color(DIM),
        );
    }
    ui::select(
        c,
        r,
        &g.title_bar.label,
        g.focus == GeneralField::TitleBar,
        false,
    );
    hit(c, r, GeneralField::TitleBar);
    let title_bar_at = r;
    let (cx, cy) = at(4);
    let r = labelled(c, cx, cy, col_w, "Editor command", false);
    text_field(
        c,
        g,
        r,
        GeneralField::EditorCommand,
        &g.editor_command,
        &g.editor_hint,
    );

    let below = y0 + if two { 3.0 } else { 5.0 } * step;
    let title = ui::group_title(c, x, below, w, "Behaviour");
    let mut sy = title.y + title.h + c.px(space::M);
    let row_h = c.px(size::FIELD_H);
    for (label, on, field) in [
        (
            "Warn before pasting several lines",
            g.warn_multiline,
            GeneralField::WarnMultiline,
        ),
        (
            "Copy on select",
            g.copy_on_select,
            GeneralField::CopyOnSelect,
        ),
        (
            "Check for updates",
            g.check_updates,
            GeneralField::CheckUpdates,
        ),
    ] {
        if sy + row_h > bottom {
            break;
        }
        let cy = sy + row_h / 2.0;
        let sw = ui::switch(c, x + c.px(space::XS), cy, on, g.focus == field);
        let lx = sw.x + sw.w + c.px(space::M) + c.px(space::XS);
        let tw = c.text(lx, cy, label, text::BODY, Some((x + w - lx).max(0.0)));
        hit(c, rect(x, sy, (lx + tw - x).max(sw.w), row_h), field);
        sy += row_h + c.px(space::XS);
    }
    let open_at = if g.focus == GeneralField::TitleBar {
        title_bar_at
    } else {
        shell_at
    };
    g.dropdown.is_some().then_some(open_at)
}

/// The status line and the buttons. Returns the top of the footer.
fn footer(c: &mut Canvas<'_>, g: &GeneralView, inner: Rect) -> f32 {
    let control = c.px(size::CONTROL_H);
    let top = inner.y + inner.h - control - c.px(space::L);
    let rule = c.px(size::BORDER);
    c.fill(rect(inner.x, top, inner.w, rule), NEBULA, 0.0);
    let row_top = top + rule + c.px(space::S);
    let cy = row_top + control / 2.0;

    let save = ui::button(c, inner.x + inner.w, row_top, "Save", ButtonKind::Primary);
    c.hit(save, Hit::Settings(SettingsHit::GeneralSave));
    let right = save.x - c.px(space::XL);

    let (dot, ink, style) = match g.status.kind {
        StatusKind::Error => (Dot::Failed, FAILED, text::BODY),
        StatusKind::Warning => (Dot::Waiting, WAITING, text::META),
        StatusKind::Saved => (Dot::Done, SILVER, text::META),
        StatusKind::Unsaved => (Dot::Idle, DIM, text::META),
        StatusKind::Busy => (Dot::Working, SILVER, text::META),
    };
    let mark = c.px(size::STATUS_MARK);
    ui::status_mark(c, inner.x + mark / 2.0, cy, dot);
    let text_x = inner.x + mark + c.px(space::S);
    let mut room = (right - text_x).max(0.0);
    if g.conflict {
        let gap = c.px(space::M);
        let widths: f32 = ["Reload", "Overwrite"]
            .iter()
            .map(|b| c.width(b, text::LABEL) + 2.0 * gap + c.px(space::S))
            .sum();
        room = (room - widths).max(0.0);
        let shown = c.text(text_x, cy, &g.status.text, style.color(ink), Some(room));
        let mut bx = text_x + shown + c.px(space::L);
        for (label, field) in [
            ("Reload", GeneralField::Reload),
            ("Overwrite", GeneralField::Overwrite),
        ] {
            let r = ui::text_button(c, bx, cy, label, true, g.focus == field);
            hit(c, r, field);
            bx = r.x + r.w + c.px(space::S);
        }
    } else {
        c.text(text_x, cy, &g.status.text, style.color(ink), Some(room));
    }
    top
}

#[cfg(test)]
mod tests {
    use menel_render::{FontRole, FontWeight};

    use super::*;
    use crate::view::theme::VOID;
    use crate::view::vm::{ChoiceView, RestartFields, StatusLine, TomlPanel};

    fn measure(t: &str, s: f32, _: FontRole, _: FontWeight, _: f32) -> f32 {
        t.chars().count() as f32 * s * 0.6
    }

    pub(crate) fn sample() -> GeneralView {
        GeneralView {
            path: "/home/u/.config/menel/config.toml".into(),
            focus: GeneralField::FontFamily,
            caret: 0,
            font_family: "Cascadia Mono".into(),
            font_size: "15".into(),
            size_error: false,
            shell: ChoiceView {
                label: "Default".into(),
                other: None,
                error: false,
            },
            warn_multiline: true,
            copy_on_select: false,
            check_updates: true,
            editor_command: String::new(),
            editor_hint: "nano".into(),
            title_bar: ChoiceView {
                label: "Integrated".into(),
                other: None,
                error: false,
            },
            restart: RestartFields {
                font_family: true,
                font_size: false,
                shell: false,
                title_bar: false,
            },
            status: StatusLine {
                text: "Not saved".into(),
                kind: StatusKind::Unsaved,
            },
            conflict: false,
            toml: TomlPanel {
                file: "config.toml".into(),
                text: String::new(),
                scroll: 0,
                mark: None,
                error_line: None,
                stale: false,
            },
            dropdown: None,
        }
    }

    struct Drawn {
        hits: Vec<SettingsHit>,
        texts: Vec<String>,
    }

    fn drawn(g: &GeneralView, w: f32, h: f32) -> Drawn {
        let mut m = measure;
        let mut c = Canvas::new(1.0, VOID, &mut m);
        draw(&mut c, g, rect(0.0, 0.0, w, h));
        Drawn {
            hits: c
                .hits
                .into_iter()
                .filter_map(|h| match h.hit {
                    Hit::Settings(h) => Some(h),
                    _ => None,
                })
                .collect(),
            texts: c.frame.texts.into_iter().map(|t| t.text).collect(),
        }
    }

    #[test]
    fn every_control_has_a_hit_and_the_restart_note_marks_its_field() {
        let d = drawn(&sample(), 560.0, 700.0);
        for f in [
            GeneralField::FontFamily,
            GeneralField::FontSize,
            GeneralField::Shell,
            GeneralField::TitleBar,
            GeneralField::EditorCommand,
            GeneralField::WarnMultiline,
            GeneralField::CopyOnSelect,
            GeneralField::CheckUpdates,
        ] {
            assert!(d.hits.contains(&SettingsHit::General(f)), "{f:?}");
        }
        assert!(d.hits.contains(&SettingsHit::GeneralSave));
        assert_eq!(d.texts.iter().filter(|t| *t == RESTART).count(), 1);
        assert!(d.texts.iter().any(|t| t == TITLE_BAR_HINT));
        assert!(d.texts.iter().any(|t| t == "nano"), "the placeholder");
        assert!(d.texts.iter().any(|t| t == "Not saved"));
    }

    #[test]
    fn a_conflict_offers_reload_and_overwrite_and_other_adds_a_field() {
        let mut g = sample();
        g.conflict = true;
        g.shell.other = Some("nu".into());
        g.shell.label = "Other…".into();
        let d = drawn(&g, 560.0, 700.0);
        for f in [
            GeneralField::Reload,
            GeneralField::Overwrite,
            GeneralField::ShellOther,
        ] {
            assert!(d.hits.contains(&SettingsHit::General(f)), "{f:?}");
        }
    }

    #[test]
    fn a_narrow_form_stacks_its_fields() {
        let first = |w: f32, f: GeneralField| {
            let mut m = measure;
            let mut c = Canvas::new(1.0, VOID, &mut m);
            draw(&mut c, &sample(), rect(0.0, 0.0, w, 900.0));
            c.hits
                .into_iter()
                .find(|h| h.hit == Hit::Settings(SettingsHit::General(f)))
                .map(|h| (h.rect.x, h.rect.y))
                .unwrap()
        };
        let (a, b) = (
            first(800.0, GeneralField::FontFamily),
            first(800.0, GeneralField::FontSize),
        );
        assert_eq!(a.1, b.1, "side by side");
        let (a, b) = (
            first(420.0, GeneralField::FontFamily),
            first(420.0, GeneralField::FontSize),
        );
        assert_eq!(a.0, b.0, "one column");
        assert!(b.1 > a.1);
    }
}
