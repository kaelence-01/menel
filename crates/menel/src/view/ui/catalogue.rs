//! The component sheet of the UI gallery. Laid out in two columns of cards; every length is a
//! logical size scaled through the canvas, and nothing assumes the area is large enough.

use menel_ipc::msg::ProjectColor;
use menel_render::{Icon, Rect, Rgba};

use super::{
    ButtonKind, ChipKind, Glyph, TreeDrop, badge, button, card, chip_button, direction_picker,
    drop_mark, drop_preview, error_block, field_error, field_hint, field_label, git_chip,
    glyph_button, grip, highlight_toml, icon_button, kbd, key_value_row, list_row, lockup, meter,
    monogram, popover, popover_bordered, section_heading, segmented, segmented_icons, select,
    sparkline, status_chip, status_mark, swatches, switch, tab, text_field, toml_view,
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
    let col_w = ((area.w - 2.0 * margin - 2.0 * gap) / 3.0).max(0.0);
    let xs = [0.0, 1.0, 2.0].map(|i| area.x + margin + i * (col_w + gap));
    let top = area.y + margin;
    let (mut ay, mut by, mut cy) = (top, top, top);

    ay = colours(c, xs[0], ay, col_w) + gap;
    ay = statuses(c, xs[0], ay, col_w) + gap;
    ay = meters(c, xs[0], ay, col_w) + gap;
    ay = docking(c, xs[0], ay, col_w) + gap;
    drag(c, xs[0], ay, col_w);

    by = text_roles(c, xs[1], by, col_w) + gap;
    by = controls(c, xs[1], by, col_w) + gap;
    by = tabs(c, xs[1], by, col_w) + gap;
    by = rows_and_brand(c, xs[1], by, col_w) + gap;
    by = errors(c, xs[1], by, col_w) + gap;
    popovers(c, xs[1], by, col_w);

    cy = form(c, xs[2], cy, col_w) + gap;
    cy = toml_panel(c, xs[2], cy, col_w) + gap;
    settings_controls(c, xs[2], cy, col_w);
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
    let primary = button(
        c,
        secondary.x - c.px(space::M),
        top,
        "Open",
        ButtonKind::Primary,
    );
    button(
        c,
        primary.x - c.px(space::M),
        top,
        "Locked",
        ButtonKind::Disabled,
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
    let (r, body) = framed(c, x, y, w, 4.0, "Tabs");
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
    let cy = row_cy(c, body, 3);
    let left = segmented_icons(c, body.x + body.w, cy, &Glyph::PRESETS, Some(1))[0].x;
    let panel = glyph_button(c, left - c.px(space::M), cy, Glyph::PanelRight, true);
    glyph_button(c, panel.x - c.px(space::M), cy, Glyph::Folder, false);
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

/// Rows with their drag handle, and the preview of each place a dragged one can drop.
fn drag(c: &mut Canvas<'_>, x: f32, y: f32, w: f32) -> f32 {
    let rows = [
        ("selected", true, TreeDrop::None),
        ("drop into", false, TreeDrop::Into),
        ("drop before", false, TreeDrop::Before),
        ("drop after", false, TreeDrop::After),
    ];
    let (r, body) = framed(c, x, y, w, rows.len() as f32, "Drag and drop");
    let (h, handle) = (c.px(ROW), c.px(size::TREE_HANDLE_W));
    for (i, (label, selected, drop)) in rows.into_iter().enumerate() {
        let row = rect(body.x, body.y + h * i as f32, body.w, h);
        list_row(c, row, selected);
        grip(c, rect(row.x, row.y, handle, h), DIM);
        c.text(row.x + handle, row.y + h / 2.0, label, text::BODY, None);
        drop_mark(c, row, row.x + handle, drop);
    }
    r.y + r.h
}

/// The command-line chips, the switch in its states and a select in error.
fn settings_controls(c: &mut Canvas<'_>, x: f32, y: f32, w: f32) -> f32 {
    let (r, body) = framed(c, x, y, w, 4.5, "Chips, switch and select");
    let gap = c.px(space::M);
    let kinds = [
        ("v0.2.2 ready", ChipKind::Accent),
        ("v0.3.0 · restarts", ChipKind::Warning),
        ("↓ 61%", ChipKind::Progress),
        ("✓ v0.2.2", ChipKind::Done),
        ("Update failed", ChipKind::Failed),
    ];
    let mut right = body.x + body.w;
    for (i, (label, kind)) in kinds.into_iter().enumerate() {
        let cy = row_cy(c, body, usize::from(i >= 3));
        if i == 3 {
            right = body.x + body.w;
        }
        right = chip_button(c, right, cy, label, kind).x - gap;
    }
    let cy = row_cy(c, body, 2);
    let mut sx = body.x;
    for (label, on, focused) in [
        ("on", true, false),
        ("off", false, false),
        ("focus", false, true),
    ] {
        let track = switch(c, sx + c.px(space::XS), cy, on, focused);
        let tx = track.x + track.w + c.px(space::M);
        sx = tx + c.text(tx, cy, label, text::META, None) + c.px(space::XXL);
    }
    let cy = row_cy(c, body, 3);
    select(
        c,
        rect(
            body.x,
            cy - c.px(size::FIELD_H) / 2.0,
            body.w.min(c.px(size::PALETTE_W / 2.0)),
            c.px(size::FIELD_H),
        ),
        "ghost",
        false,
        true,
    );
    r.y + r.h
}

/// Two popovers over their chips: the default border and a WAITING one.
fn popovers(c: &mut Canvas<'_>, x: f32, y: f32, w: f32) -> f32 {
    let (r, body) = framed(c, x, y, w, 5.0, "Popover");
    let gap = c.px(space::XL);
    let half = ((body.w - gap) / 2.0).max(0.0);
    let cy = body.y + body.h - c.px(size::CHIP_H) / 2.0 - c.px(space::M);
    for (i, (label, kind, title, border)) in [
        ("v0.2.2 ready", ChipKind::Accent, "Update to v0.2.2", None),
        (
            "v0.3.0 · restarts",
            ChipKind::Warning,
            "Update to v0.3.0",
            Some(WAITING),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let col = rect(body.x + i as f32 * (half + gap), body.y, half, body.h);
        let anchor = chip_button(c, col.x + col.w, cy, label, kind);
        let (pw, ph) = (c.px(size::POPOVER_W).min(col.w), c.px(ROW * 3.0));
        let content = match border {
            None => popover(c, anchor, pw, ph, col),
            Some(b) => popover_bordered(c, anchor, pw, ph, col, b),
        };
        c.set_popup(true);
        c.text(
            content.x,
            content.y + c.px(space::M),
            title,
            text::TITLE,
            Some(content.w),
        );
        c.text(
            content.x,
            content.y + c.px(space::XXL) + c.px(space::XS),
            "Your 3 sessions keep running",
            text::META,
            Some(content.w),
        );
        c.set_popup(false);
    }
    r.y + r.h
}

const SAMPLE_TOML: &str = "# Workspace of the echo project
[workspace]
name = \"echo\"
color = \"lilac\"

[[session]]
name = \"api\"       # runs on start
parent = \"echo\"
shell = 'wsl:Ubuntu'
env = { RUST_LOG = \"debug\", PORT = 8080 }
notes = \"\"\"
two lines
\"\"\"
autostart = true
";

/// A realistic workspace file with the `[[session]]` block marked and one line in error.
fn toml_panel(c: &mut Canvas<'_>, x: f32, y: f32, w: f32) -> f32 {
    let lines = highlight_toml(SAMPLE_TOML);
    let (r, body) = framed(c, x, y, w, 9.0, "TOML panel");
    let h = c.px(size::FORM_LINE_H * 15.0 + 2.0 * space::S);
    toml_view(
        c,
        rect(body.x, body.y, body.w, h),
        &lines,
        0,
        Some((5, 11)),
        Some(7),
    );
    r.y + r.h
}
