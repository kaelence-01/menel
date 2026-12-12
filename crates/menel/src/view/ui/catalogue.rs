//! The component sheet of the UI gallery. Laid out in two columns of cards; every length is a
//! logical size scaled through the canvas, and nothing assumes the area is large enough.

use menel_ipc::msg::ProjectColor;
use menel_render::{Icon, Rect, Rgba};

use super::{
    ButtonKind, badge, button, card, direction_picker, drop_preview, error_block, field_error,
    field_hint, field_label, git_chip, icon_button, kbd, key_value_row, list_row, lockup, meter,
    monogram, section_heading, segmented, select, sparkline, status_chip, status_mark, swatches,
    tab, text_field,
};
use crate::view::canvas::{Canvas, Style, rect};
use crate::view::theme::{
    self, CYAN, DIM, DONE, FAILED, IDLE, NEBULA, NEBULA_2, OBSIDIAN, PROJECT_LILAC, PROJECT_LIME,
    PROJECT_ORCHID, PROJECT_PERIWINKLE, PROJECT_VIOLET, SCRIM, SILVER, STAR, VOID, WAITING,
    WORKING, radius, size, space, text,
};
use crate::view::vm::{Dot, GitChip};

const ROW: f32 = 28.0;
const SWATCH_W: f32 = 84.0;
const SWATCH_H: f32 = 22.0;
const SYMBOL_SMALL: f32 = 16.0;
const SYMBOL_LARGE: f32 = 32.0;

const DOTS: [Dot; 8] = [
    Dot::Starting,
    Dot::Working,
    Dot::Waiting,
    Dot::Idle,
    Dot::Done,
    Dot::Failed,
    Dot::Shell,
    Dot::Ended,
];

const COLOURS: [(&str, Rgba); 19] = [
    ("VOID", VOID),
    ("OBSIDIAN", OBSIDIAN),
    ("NEBULA", NEBULA),
    ("NEBULA_2", NEBULA_2),
    ("STAR", STAR),
    ("SILVER", SILVER),
    ("DIM", DIM),
    ("CYAN", CYAN),
    ("WORKING", WORKING),
    ("WAITING", WAITING),
    ("DONE", DONE),
    ("FAILED", FAILED),
    ("IDLE", IDLE),
    ("SCRIM", SCRIM),
    ("PERIWINKLE", PROJECT_PERIWINKLE),
    ("LILAC", PROJECT_LILAC),
    ("VIOLET", PROJECT_VIOLET),
    ("ORCHID", PROJECT_ORCHID),
    ("LIME", PROJECT_LIME),
];

fn dot_name(dot: Dot) -> &'static str {
    match dot {
        Dot::Starting => "Starting",
        Dot::Working => "Working",
        Dot::Waiting => "Waiting",
        Dot::Idle => "Idle",
        Dot::Done => "Done",
        Dot::Failed => "Failed",
        Dot::Shell => "Shell",
        Dot::Ended => "Ended",
    }
}

/// Draws a card with `rows` body rows of `ROW` logical px; returns the card and its body.
fn framed(c: &mut Canvas<'_>, x: f32, y: f32, w: f32, rows: f32, title: &str) -> (Rect, Rect) {
    let h = c.px(size::SECTION_H + rows * ROW + space::XL);
    let r = rect(x, y, w, h);
    card(c, r);
    section_heading(c, r, title);
    let pad = c.px(space::L);
    let top = r.y + c.px(size::SECTION_H);
    let body = rect(
        r.x + pad,
        top,
        (r.w - 2.0 * pad).max(0.0),
        (r.y + r.h - top).max(0.0),
    );
    (r, body)
}

fn row_cy(c: &Canvas<'_>, body: Rect, i: usize) -> f32 {
    body.y + c.px(ROW) * (i as f32 + 0.5)
}

pub(crate) fn catalogue(c: &mut Canvas<'_>, area: Rect) {
    let margin = c.px(space::XL);
    let gap = c.px(size::GAP);
    let col_w = ((area.w - 2.0 * margin - gap) / 2.0).max(0.0);
    let (lx, rx) = (area.x + margin, area.x + margin + col_w + gap);
    let (mut ly, mut ry) = (area.y + margin, area.y + margin);

    ly = colours(c, lx, ly, col_w) + gap;
    ly = statuses(c, lx, ly, col_w) + gap;
    ly = meters(c, lx, ly, col_w) + gap;
    ly = docking(c, lx, ly, col_w) + gap;
    form(c, lx, ly, col_w);

    ry = text_roles(c, rx, ry, col_w) + gap;
    ry = controls(c, rx, ry, col_w) + gap;
    ry = tabs(c, rx, ry, col_w) + gap;
    ry = rows_and_brand(c, rx, ry, col_w) + gap;
    errors(c, rx, ry, col_w);
}

fn colours(c: &mut Canvas<'_>, x: f32, y: f32, w: f32) -> f32 {
    let pitch = c.px(SWATCH_W + space::M);
    let inner = (w - 2.0 * c.px(space::L)).max(0.0);
    let cols = ((inner / pitch).floor() as usize).max(1);
    let rows = COLOURS.len().div_ceil(cols);
    let (r, body) = framed(c, x, y, w, rows as f32 * 2.0, "Colour tokens");
    let (sw, sh) = (c.px(SWATCH_W), c.px(SWATCH_H));
    let row_h = c.px(ROW * 2.0);
    for (i, (name, colour)) in COLOURS.iter().enumerate() {
        let sx = body.x + pitch * (i % cols) as f32;
        let sy = body.y + row_h * (i / cols) as f32;
        c.fill_bordered(rect(sx, sy, sw, sh), *colour, radius::CONTROL, NEBULA_2);
        c.text(sx, sy + sh + c.px(space::S), name, text::META, Some(sw));
    }
    r.y + r.h
}

fn statuses(c: &mut Canvas<'_>, x: f32, y: f32, w: f32) -> f32 {
    let (r, body) = framed(c, x, y, w, DOTS.len() as f32, "Status");
    let mark_x = body.x + body.w * 0.55;
    for (i, dot) in DOTS.iter().enumerate() {
        let cy = row_cy(c, body, i);
        status_chip(c, body.x, cy, *dot, dot_name(*dot));
        status_mark(c, mark_x, cy, *dot);
        let shape = format!("{:?}", theme::status_icon(*dot));
        c.text(
            mark_x + c.px(space::XL),
            cy,
            &shape,
            text::DATA.color(SILVER),
            None,
        );
    }
    r.y + r.h
}

fn meters(c: &mut Canvas<'_>, x: f32, y: f32, w: f32) -> f32 {
    let (r, body) = framed(c, x, y, w, 4.0, "Meters");
    let label_w = c.px(SWATCH_W / 2.0);
    for (i, f) in [0.4_f32, 0.85, 1.1].into_iter().enumerate() {
        let cy = row_cy(c, body, i);
        c.text(body.x, cy, &format!("{f:.2}"), text::DATA, None);
        let bar = rect(
            body.x + label_w,
            cy - c.px(ROW) / 2.0,
            (body.w - label_w).max(0.0),
            c.px(ROW),
        );
        meter(c, bar, f);
    }
    let cy = row_cy(c, body, 3);
    c.text(body.x, cy, "cpu", text::DATA, None);
    let (sw, sh) = (c.px(size::SPARK_W), c.px(size::SPARK_H));
    let samples = [0.2, 0.5, 0.3, 0.9, 0.6, 0.1, 0.0, 0.7, 0.4, 1.0, 0.8, 0.5];
    sparkline(
        c,
        rect(body.x + label_w, cy - sh / 2.0, sw, sh),
        &samples,
        WORKING,
    );
    r.y + r.h
}

/// Two mock panes: the drop preview on the left half of one, the split picker over the other. Both
/// are drawn in the popup layer, over the card.
fn docking(c: &mut Canvas<'_>, x: f32, y: f32, w: f32) -> f32 {
    let (r, body) = framed(c, x, y, w, 5.5, "Docking");
    let gap = c.px(space::XL);
    let pane_w = ((body.w - gap) / 2.0).max(0.0);
    let pane_h = c.px(ROW * 5.0);
    let left = rect(body.x, body.y, pane_w, pane_h);
    let right = rect(body.x + pane_w + gap, body.y, pane_w, pane_h);
    for pane in [left, right] {
        c.fill_bordered(pane, VOID, radius::CARD, NEBULA);
    }
    c.set_popup(true);
    drop_preview(c, rect(left.x, left.y, left.w / 2.0, left.h));
    direction_picker(c, right);
    c.set_popup(false);
    r.y + r.h
}

fn text_roles(c: &mut Canvas<'_>, x: f32, y: f32, w: f32) -> f32 {
    let roles: [(&str, Style); 7] = [
        ("BRAND", text::BRAND),
        ("TITLE", text::TITLE),
        ("BODY", text::BODY),
        ("LABEL", text::LABEL),
        ("META", text::META),
        ("SECTION", text::SECTION),
        ("DATA", text::DATA),
    ];
    let (r, body) = framed(c, x, y, w, roles.len() as f32, "Text roles");
    let name_w = c.px(SWATCH_W);
    for (i, (name, st)) in roles.iter().enumerate() {
        let cy = row_cy(c, body, i);
        c.text(body.x, cy, name, text::DATA.color(SILVER), Some(name_w));
        c.text(
            body.x + name_w,
            cy,
            "Sessions 12.3% 145 MB",
            *st,
            Some((body.w - name_w).max(0.0)),
        );
    }
    r.y + r.h
}

fn controls(c: &mut Canvas<'_>, x: f32, y: f32, w: f32) -> f32 {
    let (r, body) = framed(c, x, y, w, 5.0, "Controls");
    let h = c.px(size::CONTROL_H);
    let right = body.x + body.w;
    let top = row_cy(c, body, 0) - h / 2.0;
    let secondary = button(c, right, top, "Dismiss", ButtonKind::Secondary);
    button(
        c,
        secondary.x - c.px(space::M),
        top,
        "Open",
        ButtonKind::Primary,
    );

    let cy = row_cy(c, body, 1);
    let pill = badge(c, body.x + c.px(space::XXL), cy, 3, CYAN);
    badge(c, pill.x + pill.w + c.px(space::XXL), cy, 12, WAITING);
    kbd(c, body.x + body.w / 2.0, cy, "Ctrl+K");

    let cy = row_cy(c, body, 2);
    kbd(c, body.x, cy, "Ctrl+Shift+P");

    let gap = c.px(space::XL);
    let chip = |label: &str, changed, ahead, behind| GitChip {
        label: label.into(),
        changed,
        ahead,
        behind,
    };
    let cy = row_cy(c, body, 3);
    let first = git_chip(c, body.x, cy, &chip("develop", 3, 1, 0));
    git_chip(
        c,
        first.x + first.w + gap,
        cy,
        &chip("feature/api", 0, 0, 2),
    );
    let cy = row_cy(c, body, 4);
    let first = git_chip(c, body.x, cy, &chip("a1b2c3d", 0, 0, 0));
    git_chip(
        c,
        first.x + first.w + gap,
        cy,
        &chip("feature/a-very-long-branch-name-that-is-cut", 12, 0, 0),
    );
    r.y + r.h
}

fn tabs(c: &mut Canvas<'_>, x: f32, y: f32, w: f32) -> f32 {
    let (r, body) = framed(c, x, y, w, 3.0, "Tabs");
    let gap = c.px(space::XS);
    let samples = [
        ("main", Dot::Working, 0, false, true),
        ("notes", Dot::Shell, 0, false, false),
        ("sub-api", Dot::Waiting, 1, false, false),
        ("release", Dot::Done, 0, true, false),
    ];
    let cy = row_cy(c, body, 0);
    let mut tx = body.x;
    for (label, dot, depth, hidden, focused) in &samples[..2] {
        let r = tab(c, tx, cy, label, *dot, *depth, *hidden, *focused);
        tx = r.x + r.w + gap;
    }
    let cy = row_cy(c, body, 1);
    let mut tx = body.x;
    for (label, dot, depth, hidden, focused) in &samples[2..] {
        let r = tab(c, tx, cy, label, *dot, *depth, *hidden, *focused);
        tx = r.x + r.w + gap;
    }
    let cy = row_cy(c, body, 2);
    segmented(
        c,
        body.x + body.w,
        cy,
        &["Focus", "Main + stack", "Columns", "Grid"],
        Some(3),
    );
    r.y + r.h
}

fn rows_and_brand(c: &mut Canvas<'_>, x: f32, y: f32, w: f32) -> f32 {
    let (r, body) = framed(c, x, y, w, 5.5, "Rows and brand");
    let h = c.px(ROW);
    let pad = c.px(space::L);
    for (i, selected) in [true, false].into_iter().enumerate() {
        let cy = row_cy(c, body, i);
        list_row(c, rect(body.x, cy - h / 2.0, body.w, h), selected);
        let name = if selected {
            "selected row"
        } else {
            "plain row"
        };
        c.text(
            body.x + pad,
            cy,
            name,
            text::LABEL,
            Some((body.w - 2.0 * pad).max(0.0)),
        );
    }
    let cy = row_cy(c, body, 2);
    lockup(c, body.x, cy);
    let cy = row_cy(c, body, 3);
    let mut mx = body.x;
    for (letters, color) in [
        ("AF", Some(PROJECT_PERIWINKLE)),
        ("ME", Some(PROJECT_LIME)),
        ("SE", None),
    ] {
        mx += monogram(c, mx, cy, size::SYMBOL, letters, color).w + c.px(space::M);
    }
    monogram(c, mx, cy, size::BADGE, "AF", Some(PROJECT_PERIWINKLE));
    icon_button(c, body.x + body.w, cy, "+");
    let cy = row_cy(c, body, 4);
    let mut sx = body.x + body.w / 2.0;
    for side in [SYMBOL_SMALL, SYMBOL_LARGE] {
        let s = c.px(side);
        c.icon(rect(sx, cy - s / 2.0, s, s), Icon::Symbol, CYAN);
        sx += s + c.px(space::XL);
    }
    r.y + r.h
}

/// The refusal of a branch switch: the error block, and the action it offers as a selected row.
fn errors(c: &mut Canvas<'_>, x: f32, y: f32, w: f32) -> f32 {
    let (r, body) = framed(c, x, y, w, 3.0, "Error block");
    let block = error_block(
        c,
        body.x,
        body.y,
        body.w,
        "3 uncommitted changes in this folder. MENEL does not stash them.",
    );
    let h = c.px(ROW);
    let row = rect(body.x, block.y + block.h + c.px(space::M), body.w, h);
    list_row(c, row, true);
    c.text(
        row.x + c.px(space::L),
        row.y + h / 2.0,
        "Open feature/api as worktree tab",
        text::BODY,
        Some((row.w - 2.0 * c.px(space::L)).max(0.0)),
    );
    r.y + r.h
}

/// Logical px of the Form card's body: one group per component, see [`form`].
const FORM_BODY: f32 = 410.0;

/// The form components, one group each: a label, the component and, where it has one, its hint.
fn form(c: &mut Canvas<'_>, x: f32, y: f32, w: f32) -> f32 {
    let (r, body) = framed(c, x, y, w, FORM_BODY / ROW, "Form");
    let (field_h, line) = (c.px(size::FIELD_H), c.px(size::FORM_LINE_H));
    let (tight, group) = (c.px(space::XS), c.px(space::L));
    let field_w = body.w.min(c.px(size::PALETTE_W / 2.0));
    let mut top = body.y;
    let label = |c: &mut Canvas<'_>, top: f32, text: &str| {
        field_label(c, body.x, top, text);
        top + line + tight
    };

    let at = label(c, top, "Name");
    text_field(
        c,
        rect(body.x, at, field_w, field_h),
        "",
        "my-project",
        false,
        false,
    );
    top = at + field_h + group;

    let at = label(c, top, "Root folder");
    text_field(
        c,
        rect(body.x, at, field_w, field_h),
        "C:\\work\\api",
        "",
        true,
        false,
    );
    top = at + field_h + group;

    let at = label(c, top, "Session name");
    let f = text_field(
        c,
        rect(body.x, at, field_w, field_h),
        "Main Session",
        "",
        false,
        true,
    );
    let hint = field_error(
        c,
        f.x,
        f.y + f.h + tight,
        field_w,
        "Use lowercase letters, digits, dot, dash or underscore, up to 32 characters.",
    );
    top = hint.y + hint.h + group;

    let at = label(c, top, "Shell");
    select(
        c,
        rect(body.x, at, field_w, field_h),
        "wsl:Ubuntu-22.04",
        false,
    );
    let hint = field_hint(
        c,
        body.x + field_w + c.px(space::XL),
        at,
        (body.w - field_w - c.px(space::XL)).max(0.0),
        "The distros come from wsl.exe.",
    );
    top = (at + field_h).max(hint.y + hint.h) + group;

    let at = label(c, top, "Colour");
    let cy = at + c.px(size::SWATCH) / 2.0;
    swatches(c, body.x, cy, Some(ProjectColor::Violet));
    top = at + c.px(size::SWATCH) + group;

    let at = label(c, top, "Environment");
    let gap = c.px(space::M);
    for (i, (key, value, cell)) in [
        ("RUST_LOG", "debug", None),
        ("API_URL", "http://localhost:8080", Some(1)),
    ]
    .into_iter()
    .enumerate()
    {
        let row = rect(body.x, at + i as f32 * (field_h + gap), body.w, field_h);
        key_value_row(c, row, key, value, cell);
    }
    r.y + r.h
}
