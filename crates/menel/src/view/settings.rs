//! The Settings tab (ADR-0017) in the centre area: a tree of workspaces and a segmented control in
//! the left column, then, for Workspaces, the form and the live TOML. It draws what
//! `settings::Settings::view` describes and registers the hits.

use menel_render::Rect;

use super::canvas::{Canvas, Style, rect};
use super::editor;
use super::general;
use super::geometry::px;
use super::theme::{
    CYAN, DIM, DONE, NEBULA, SCRIM, SILVER, STAR, format_mem, project_color, radius, size, space,
    text,
};
use super::ui::{self, ButtonKind, TomlLine, TreeDrop, highlight_toml};
use super::vm::{
    DeleteSwitch, DeleteView, Dot, EditorField, EditorHit, GeneralState, Hit, SessionItem,
    SettingsHit, SettingsSection, SettingsView, TomlPanel, TreeDrag, TreeZone, UpdateState,
    UpdatesFocus, UpdatesView, WorkspaceRow, WorkspacesView,
};

const OPEN_IN_PANE: &str = "Open in pane ↗";

/// Where the columns go inside the centre area.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Columns {
    pub tree: Rect,
    pub form: Rect,
    /// `None` when the area is too narrow for it: the form keeps its width first.
    pub toml: Option<Rect>,
}

/// The columns of `area`; `scale` turns the tokens into physical px.
pub(crate) fn columns(area: Rect, scale: f32) -> Columns {
    let gap = px(size::GAP, scale);
    let tree_w = px(size::SETTINGS_TREE_W, scale).min(area.w);
    let rest = (area.w - tree_w - gap).max(0.0);
    let (form_min, toml_min) = (
        px(size::SETTINGS_FORM_MIN_W, scale),
        px(size::SETTINGS_TOML_MIN_W, scale),
    );
    let tree = rect(area.x, area.y, tree_w, area.h);
    let x = area.x + tree_w + gap;
    if rest < form_min + gap + toml_min {
        return Columns {
            tree,
            form: rect(x, area.y, rest, area.h),
            toml: None,
        };
    }
    let toml_w = (rest - gap - px(size::SETTINGS_FORM_PREF_W, scale))
        .clamp(toml_min, px(size::SETTINGS_TOML_W, scale));
    let form_w = rest - gap - toml_w;
    Columns {
        tree,
        form: rect(x, area.y, form_w, area.h),
        toml: Some(rect(x + form_w + gap, area.y, toml_w, area.h)),
    }
}

/// The code area of the TOML column, under its header line, and how many lines it shows.
pub(crate) fn toml_body(column: Rect, scale: f32) -> (Rect, usize) {
    let head = px(size::CONTROL_H, scale) + px(space::S, scale);
    let body = rect(column.x, column.y + head, column.w, column.h - head);
    let inset = px(space::S, scale);
    let line = px(size::FORM_LINE_H, scale);
    let visible = ((body.h - 2.0 * inset) / line).floor().max(0.0) as usize;
    (body, visible)
}

/// Draws the tab over `area`.
pub(super) fn draw(c: &mut Canvas<'_>, s: &SettingsView, area: Rect) {
    let cols = columns(area, c.scale);
    tree_column(c, s, cols.tree);
    if s.section == SettingsSection::Updates {
        let rest = rect(
            cols.form.x,
            area.y,
            (area.x + area.w - cols.form.x).max(0.0),
            area.h,
        );
        ui::card(c, rest);
        updates_main(c, &s.updates, rest);
        return finish(c, s, area);
    }
    let (form, toml) = centre(c, s, &cols);
    // A select's open list is drawn last, so its rows are over the TOML panel and their hit
    // regions are found before the controls under them.
    match s.section {
        SettingsSection::Workspaces => {
            let w = &s.workspaces;
            let mut open = None;
            if let Some(r) = form {
                match &w.editor {
                    Some(e) => open = editor::draw(c, e, r).map(|a| (e, a)),
                    None => empty_form(c, w, r),
                }
            }
            if let Some(t) = toml {
                toml_column(c, &w.toml, t);
            }
            if let Some((e, anchor)) = open {
                editor::dropdown(c, e, anchor, area);
            }
        }
        _ => match &s.general {
            GeneralState::Ready(g) => {
                let open = form.and_then(|r| general::draw(c, g, r));
                if let Some(t) = toml {
                    toml_column(c, &g.toml, t);
                }
                if let Some(anchor) = open {
                    general::dropdown(c, g, anchor, area);
                }
            }
            GeneralState::Failed(message) => {
                if let Some(r) = form {
                    general_failed(c, message, r);
                }
            }
        },
    }
    finish(c, s, area);
}

/// Where the form and the TOML go: side by side when the window is wide enough. Otherwise the
/// centre column shows one of them under a Form | TOML switch.
fn centre(c: &mut Canvas<'_>, s: &SettingsView, cols: &Columns) -> (Option<Rect>, Option<Rect>) {
    if cols.toml.is_some() {
        return (Some(cols.form), cols.toml);
    }
    let head = c.px(size::SEGMENT_H);
    let r = cols.form;
    let cy = r.y + head / 2.0;
    let rects = ui::segmented(
        c,
        r.x + r.w,
        cy,
        &["Form", "TOML"],
        Some(usize::from(s.centre_toml)),
    );
    for (rc, toml) in rects.iter().zip([false, true]) {
        c.hit(*rc, Hit::Settings(SettingsHit::ShowToml(toml)));
    }
    let below = rect(
        r.x,
        r.y + head + c.px(space::M),
        r.w,
        (r.h - head - c.px(space::M)).max(0.0),
    );
    if s.centre_toml {
        (None, Some(below))
    } else {
        (Some(below), None)
    }
}

/// The General form could not open: the message, and the way to fix the file.
fn general_failed(c: &mut Canvas<'_>, message: &str, r: Rect) {
    ui::card(c, r);
    let pad = c.px(space::XL);
    let w = (r.w - 2.0 * pad).max(0.0);
    c.text(
        r.x + pad,
        r.y + pad + c.px(size::CONTROL_H) / 2.0,
        "General",
        text::TITLE,
        Some(w),
    );
    let y = r.y + pad + c.px(size::CONTROL_H) + c.px(space::L);
    let shown = ui::error_block(c, r.x + pad, y, w, message);
    let btn_y = shown.y + shown.h + c.px(space::L) + c.px(size::SEGMENT_H) / 2.0;
    let b = ui::text_button(c, r.x + pad, btn_y, OPEN_IN_PANE, true, false);
    c.hit(b, Hit::Settings(SettingsHit::OpenInPane));
}

/// The question over everything, when it is open.
fn finish(c: &mut Canvas<'_>, s: &SettingsView, area: Rect) {
    if s.discard {
        c.set_popup(true);
        discard(c, area);
        c.set_popup(false);
    } else if let Some(d) = &s.delete {
        c.set_popup(true);
        delete(c, d, area);
        c.set_popup(false);
    }
}

fn empty_form(c: &mut Canvas<'_>, w: &WorkspacesView, r: Rect) {
    ui::card(c, r);
    let msg = if w.rows.is_empty() {
        "No workspaces yet. Create one from the left column."
    } else {
        "Select a workspace to edit it."
    };
    c.text_centred(r.x, r.w, r.y + r.h / 2.0, msg, text::META);
}

// ----- tree -----------------------------------------------------------------------------------

/// One row of the tree, in reading order.
enum Item<'a> {
    Workspace(usize, &'a WorkspaceRow),
    Session(usize, &'a SessionItem),
    Add,
}

fn tree_column(c: &mut Canvas<'_>, s: &SettingsView, r: Rect) {
    ui::card(c, r);
    let pad = c.px(space::L);
    let (x, w) = (r.x + pad, (r.w - 2.0 * pad).max(0.0));
    let seg_h = c.px(size::SEGMENT_H);
    let cy = r.y + pad + seg_h / 2.0;
    let labels: Vec<&str> = SettingsSection::ALL.iter().map(|s| s.label()).collect();
    let selected = SettingsSection::ALL.iter().position(|x| *x == s.section);
    let rects = ui::segmented(c, x + w, cy, &labels, selected);
    for (rc, section) in rects.iter().zip(SettingsSection::ALL) {
        c.hit(*rc, Hit::Settings(SettingsHit::Section(section)));
        if section == SettingsSection::Updates && s.update_available {
            let d = c.px(size::STATUS_MARK);
            c.fill(rect(rc.x + rc.w - d, rc.y - d / 2.0, d, d), CYAN, d / 2.0);
        }
    }
    if s.section == SettingsSection::Updates {
        let y = r.y + pad + seg_h + c.px(space::L);
        return updates_left(c, &s.updates, x, y, w);
    }
    if s.section != SettingsSection::Workspaces {
        return;
    }
    let y = r.y + pad + seg_h + c.px(space::L);
    let buttons_h = 2.0 * seg_h + c.px(space::S);
    let bottom = r.y + r.h - pad - buttons_h - c.px(space::M);
    workspace_list(c, &s.workspaces, s.drag, x, y, w, bottom);

    let mut by = r.y + r.h - pad - buttons_h;
    for (label, hit) in [
        ("+ New workspace", SettingsHit::NewWorkspace),
        ("Save open tabs as workspace", SettingsHit::SaveOpenTabs),
    ] {
        let b = ui::text_button(c, x, by + seg_h / 2.0, label, true, false);
        c.hit(b, Hit::Settings(hit));
        by += seg_h + c.px(space::S);
    }
}

fn workspace_list(
    c: &mut Canvas<'_>,
    w: &WorkspacesView,
    drag: Option<TreeDrag>,
    x: f32,
    y: f32,
    width: f32,
    bottom: f32,
) {
    let title = ui::group_title(c, x, y, width, "Workspaces");
    let top = title.y + title.h + c.px(space::S);
    if w.rows.is_empty() {
        c.text(
            x,
            top + c.px(size::FORM_LINE_H) / 2.0,
            "None yet",
            text::META,
            Some(width),
        );
        return;
    }
    let mut items: Vec<Item<'_>> = Vec::new();
    let mut selected = 0;
    for (i, row) in w.rows.iter().enumerate() {
        if w.open == Some(i) && w.editor.as_ref().is_some_and(|e| e.header) {
            selected = items.len();
        }
        items.push(Item::Workspace(i, row));
        if w.open != Some(i) {
            continue;
        }
        if let Some(e) = &w.editor {
            for (n, sess) in e.sessions.iter().enumerate() {
                if e.selected == Some(n) {
                    selected = items.len();
                }
                items.push(Item::Session(n, sess));
            }
            items.push(Item::Add);
        }
    }
    let row_h = c.px(size::FIELD_H);
    let fit = (((bottom - top) / row_h).floor() as usize).max(1);
    let first = (selected + 1).saturating_sub(fit);
    let tree_focus = w
        .editor
        .as_ref()
        .is_some_and(|e| e.focus == EditorField::SessionList);
    for (slot, item) in items.iter().enumerate().skip(first).take(fit).enumerate() {
        let row = rect(x, top + slot as f32 * row_h, width, row_h);
        match item.1 {
            Item::Workspace(i, ws) => {
                let open = w.open == Some(*i);
                let sel = open && w.editor.as_ref().is_some_and(|e| e.header);
                workspace_row(c, row, ws, open, sel, sel && tree_focus);
                if open {
                    c.hit(row, Hit::Editor(EditorHit::Header));
                } else {
                    c.hit(row, Hit::Settings(SettingsHit::Workspace(*i)));
                }
            }
            Item::Session(n, sess) => {
                let sel = w.editor.as_ref().is_some_and(|e| e.selected == Some(*n));
                let dot = if sess.running { Dot::Shell } else { Dot::Ended };
                let drop = match drag.and_then(|d| d.target) {
                    Some((to, TreeZone::Into)) if to == *n => TreeDrop::Into,
                    Some((to, TreeZone::Before)) if to == *n => TreeDrop::Before,
                    Some((to, TreeZone::After)) if to == *n => TreeDrop::After,
                    _ => TreeDrop::None,
                };
                let parts = ui::tree_row(
                    c,
                    row,
                    &sess.name,
                    sess.depth,
                    Some(dot),
                    sel || drag.is_some_and(|d| d.session == *n),
                    sel && tree_focus,
                    drop,
                );
                c.hit(parts.row, Hit::Editor(EditorHit::Session(*n)));
                c.hit(parts.handle, Hit::Settings(SettingsHit::TreeHandle(*n)));
            }
            Item::Add => {
                let focused = w
                    .editor
                    .as_ref()
                    .is_some_and(|e| e.focus == EditorField::AddSession);
                let indent = c.px(size::TREE_HANDLE_W);
                let b = ui::text_button(
                    c,
                    row.x + indent,
                    row.y + row.h / 2.0,
                    "+ Add session",
                    true,
                    focused,
                );
                c.hit(b, Hit::Editor(EditorHit::Field(EditorField::AddSession)));
            }
        }
    }
}

/// A workspace: its colour, name and whether sessions of it run.
fn workspace_row(
    c: &mut Canvas<'_>,
    r: Rect,
    w: &WorkspaceRow,
    open: bool,
    selected: bool,
    focused: bool,
) {
    ui::list_row(c, r, selected);
    if selected && focused {
        c.ring(r, CYAN, radius::CONTROL, size::BORDER);
    }
    let (pad, gap, side) = (c.px(space::L), c.px(space::S), c.px(size::BADGE));
    let cy = r.y + r.h / 2.0;
    c.fill(
        rect(r.x + pad, cy - side / 2.0, side, side),
        project_color(w.color),
        radius::CONTROL,
    );
    let (state, ink) = if w.running == 0 {
        ("stopped".to_owned(), DIM)
    } else {
        (format!("{} running", w.running), DONE)
    };
    let left = c.text_right(r.x + r.w - pad, cy, &state, text::META.color(ink));
    let x = r.x + pad + side + gap;
    let name_ink = if open { STAR } else { SILVER };
    c.text(
        x,
        cy,
        &w.name,
        text::BODY.color(name_ink),
        Some((left - gap - x).max(0.0)),
    );
}

// ----- updates --------------------------------------------------------------------------------

const RELEASES_PAGE: &str = "All release notes ↗";

/// A CYAN ring around `r`, clear of it, for a keyboard focus on a control that has a CYAN fill.
fn focus_ring(c: &mut Canvas<'_>, r: Rect) {
    let ring = c.px(size::FOCUS_RING);
    let outer = rect(
        r.x - 2.0 * ring,
        r.y - 2.0 * ring,
        r.w + 4.0 * ring,
        r.h + 4.0 * ring,
    );
    c.ring(outer, CYAN, radius::CONTROL + 2.0 * ring, ring);
}

/// "checked 3 min ago", for the left column.
fn checked_label(minutes: Option<u64>) -> String {
    match minutes {
        None => "not checked yet".to_owned(),
        Some(0) => "checked just now".to_owned(),
        Some(m) if m < 60 => format!("checked {m} min ago"),
        Some(m) => format!("checked {} h ago", m / 60),
    }
}

/// The left column of the section: the installed version, Check now and the automatic-check
/// switch.
fn updates_left(c: &mut Canvas<'_>, u: &UpdatesView, x: f32, y: f32, w: f32) {
    let line = c.px(size::FORM_LINE_H);
    let title = ui::group_title(c, x, y, w, "Installed");
    let mut y = title.y + title.h + c.px(space::M);
    c.text(
        x,
        y + line / 2.0,
        &format!("v{}", u.update.current),
        text::TITLE,
        Some(w),
    );
    y += line + c.px(space::XS);
    c.text(
        x,
        y + line / 2.0,
        &checked_label(u.checked_minutes),
        text::META,
        Some(w),
    );
    y += line + c.px(space::M);
    let seg = c.px(size::SEGMENT_H);
    let b = ui::text_button(
        c,
        x,
        y + seg / 2.0,
        "Check now",
        true,
        u.focus == Some(UpdatesFocus::CheckNow),
    );
    c.hit(b, Hit::Settings(SettingsHit::CheckNow));
    y += seg + c.px(space::XL);

    let title = ui::group_title(c, x, y, w, "Automatic checks");
    y = title.y + title.h + c.px(space::L);
    let row_h = c.px(size::FIELD_H);
    let cy = y + row_h / 2.0;
    let sw = ui::switch(
        c,
        x + c.px(space::XS),
        cy,
        u.check_enabled,
        u.focus == Some(UpdatesFocus::Switch),
    );
    let gap = c.px(space::M);
    let label_x = sw.x + sw.w + gap + c.px(space::XS);
    let tw = c.text(
        label_x,
        cy,
        "Check for updates",
        text::BODY,
        Some((x + w - label_x).max(0.0)),
    );
    c.hit(
        rect(x, y, (label_x + tw - x).max(sw.w), row_h),
        Hit::Settings(SettingsHit::ToggleCheck),
    );
    y += row_h + c.px(space::S);
    if let Some(e) = &u.error {
        ui::error_block(c, x, y, w, e);
    }
}

/// The main area: the release on offer, what it does to the sessions, and the way to the notes.
fn updates_main(c: &mut Canvas<'_>, u: &UpdatesView, card: Rect) {
    let band = ui::section_heading(c, card, "Updates");
    let (pad, line) = (c.px(space::XL), c.px(size::FORM_LINE_H));
    let (x, w) = (card.x + pad, (card.w - 2.0 * pad).max(0.0));
    let mut y = band.y + band.h + pad;
    let up = &u.update;
    let version = match &up.state {
        UpdateState::Idle => None,
        UpdateState::Available { version, .. }
        | UpdateState::Downloading { version, .. }
        | UpdateState::Installing { version }
        | UpdateState::Failed { version, .. } => Some(version.as_str()),
    };
    match version {
        None => {
            c.text(
                x,
                y + line / 2.0,
                &format!("MENEL v{} is up to date.", up.current),
                text::BODY,
                Some(w),
            );
            y += line + pad;
        }
        Some(version) => {
            y = release_block(c, u, version, x, y, w);
        }
    }
    let rule = c.px(size::BORDER);
    c.fill(rect(x, y, w, rule), NEBULA, 0.0);
    y += rule + pad;
    c.text(
        x,
        y + line / 2.0,
        &format!("Installed v{}", up.current),
        text::BODY,
        Some(w),
    );
    y += line + c.px(space::M);
    let seg = c.px(size::SEGMENT_H);
    let b = ui::text_button(
        c,
        x,
        y + seg / 2.0,
        RELEASES_PAGE,
        true,
        u.focus == Some(UpdatesFocus::Notes),
    );
    c.hit(b, Hit::Settings(SettingsHit::AllNotes));
}

/// The release: version and impact badge, summary, size and the action or progress. Returns the
/// y where the next block starts.
fn release_block(
    c: &mut Canvas<'_>,
    u: &UpdatesView,
    version: &str,
    x: f32,
    top: f32,
    w: f32,
) -> f32 {
    let (pad, line, gap) = (c.px(space::XL), c.px(size::FORM_LINE_H), c.px(space::M));
    let up = &u.update;
    let mut y = top;
    let tw = c.text(
        x,
        y + line / 2.0,
        &format!("v{version}"),
        text::TITLE,
        Some(w),
    );
    let impact = match &up.state {
        UpdateState::Available {
            restarts_host: true,
            ..
        } => Some((Dot::Waiting, "restarts the host".to_owned())),
        _ => Some((Dot::Done, keep_running_badge(up.sessions.len()))),
    };
    if let Some((dot, label)) = impact {
        ui::status_chip(c, x + tw + gap, y + line / 2.0, dot, &label);
    }
    y += line + gap;
    let summary = up.release.as_ref().map(|r| r.summary.as_slice());
    match summary {
        Some(lines) if !lines.is_empty() => {
            for l in lines {
                for wrapped in ui::wrap_lines(c, l, text::BODY, w) {
                    c.text(x, y + line / 2.0, &wrapped, text::BODY, Some(w));
                    y += line;
                }
            }
        }
        _ => {
            c.text(
                x,
                y + line / 2.0,
                "See release notes",
                text::META.color(CYAN),
                Some(w),
            );
            y += line;
        }
    }
    if let Some(r) = up.release.as_ref().filter(|r| r.size > 0) {
        y += c.px(space::XS);
        let label = format!("Download size {}", format_mem(r.size));
        c.text(x, y + line / 2.0, &label, text::META, Some(w));
        y += line;
    }
    y += gap;
    match &up.state {
        UpdateState::Available { restarts_host, .. } => {
            let label = if *restarts_host {
                "Update now"
            } else {
                "Update"
            };
            y = update_button(c, u, label, x, y);
        }
        UpdateState::Failed { message, .. } => {
            let block = ui::error_block(c, x, y, w, message);
            y = block.y + block.h + gap;
            y = update_button(c, u, "Retry", x, y);
        }
        UpdateState::Downloading { fraction, .. } => {
            ui::meter(c, rect(x, y, w, c.px(space::XL)), *fraction);
            y += c.px(space::XL);
            let pct = (fraction.clamp(0.0, 1.0) * 100.0).round() as u32;
            c.text(
                x,
                y + line / 2.0,
                &format!("Downloading… {pct}%"),
                text::META,
                Some(w),
            );
            y += line;
        }
        UpdateState::Installing { .. } => {
            ui::meter(c, rect(x, y, w, c.px(space::XL)), 1.0);
            y += c.px(space::XL);
            c.text(x, y + line / 2.0, "Installing…", text::META, Some(w));
            y += line;
        }
        UpdateState::Idle => {}
    }
    y + pad
}

fn keep_running_badge(n: usize) -> String {
    match n {
        0 => "no sessions running".to_owned(),
        1 => "1 session keeps running".to_owned(),
        n => format!("{n} sessions keep running"),
    }
}

/// A Primary button from `x` that starts the update; returns the y under it.
fn update_button(c: &mut Canvas<'_>, u: &UpdatesView, label: &str, x: f32, y: f32) -> f32 {
    let w = c.width(label, text::LABEL) + 2.0 * c.px(space::XL);
    let r = ui::button(c, x + w, y, label, ButtonKind::Primary);
    if u.focus == Some(UpdatesFocus::UpdateNow) {
        focus_ring(c, r);
    }
    c.hit(r, Hit::UpdateConfirm);
    r.y + r.h + c.px(space::XL)
}

// ----- TOML -----------------------------------------------------------------------------------

fn toml_column(c: &mut Canvas<'_>, t: &TomlPanel, column: Rect) {
    let scale = c.scale;
    let head_h = c.px(size::CONTROL_H);
    let cy = column.y + head_h / 2.0;
    let gap = c.px(space::M);
    let right = column.x + column.w;
    let label = Style {
        size: text::META.size,
        ..text::LABEL
    };
    let btn_w = c.width(OPEN_IN_PANE, label) + 2.0 * gap;
    let btn = ui::text_button(c, right - btn_w, cy, OPEN_IN_PANE, true, false);
    c.hit(btn, Hit::Settings(SettingsHit::OpenInPane));
    let mut x = column.x;
    let room = (btn.x - gap - column.x).max(0.0);
    x += c.text(x, cy, &t.file, text::DATA, Some(room * 0.6)) + gap;
    // While the form does not render, the text is the last valid one and must not read as live.
    let (dot, state) = if t.stale {
        (Dot::Waiting, "last valid version")
    } else {
        (Dot::Done, "live")
    };
    ui::status_mark(c, x + c.px(size::STATUS_MARK) / 2.0, cy, dot);
    x += c.px(size::STATUS_MARK) + c.px(space::S);
    c.text(x, cy, state, text::META, Some((btn.x - gap - x).max(0.0)));

    let (body, _) = toml_body(column, scale);
    let lines: Vec<TomlLine> = highlight_toml(&t.text);
    ui::toml_view(c, body, &lines, t.scroll, t.mark, t.error_line);
}

// ----- discard --------------------------------------------------------------------------------

/// The question before unsaved changes are dropped, over a SCRIM.
fn discard(c: &mut Canvas<'_>, area: Rect) {
    c.fill(area, SCRIM, 0.0);
    let (pad, gap) = (c.px(space::XL), c.px(space::M));
    let w = c.px(size::DIALOG_W).min(area.w);
    let line = c.px(size::FORM_LINE_H);
    let control = c.px(size::CONTROL_H);
    let h = 2.0 * pad + c.px(size::SECTION_H) / 2.0 + line + gap + control;
    let card = rect(
        area.x + (area.w - w) / 2.0,
        area.y + (area.h - h) / 3.0,
        w,
        h,
    );
    ui::card(c, card);
    let mut y = card.y + pad;
    c.text(
        card.x + pad,
        y + c.px(size::SECTION_H) / 4.0,
        "Discard changes?",
        text::TITLE,
        Some((w - 2.0 * pad).max(0.0)),
    );
    y += c.px(size::SECTION_H) / 2.0;
    c.text(
        card.x + pad,
        y + line / 2.0,
        "What you changed is not saved.",
        text::META,
        Some((w - 2.0 * pad).max(0.0)),
    );
    y += line + gap;
    let keep = ui::button(
        c,
        card.x + w - pad,
        y,
        "Keep editing",
        ButtonKind::Secondary,
    );
    c.hit(keep, Hit::Settings(SettingsHit::KeepEditing));
    let go = ui::button(c, keep.x - gap, y, "Discard", ButtonKind::Primary);
    c.hit(go, Hit::Settings(SettingsHit::Discard));
}

// ----- delete ---------------------------------------------------------------------------------

/// The question before a workspace is deleted, over a SCRIM.
fn delete(c: &mut Canvas<'_>, d: &DeleteView, area: Rect) {
    c.fill(area, SCRIM, 0.0);
    let (pad, gap) = (c.px(space::XL), c.px(space::M));
    let w = c.px(size::DIALOG_W).min(area.w);
    let inner = (w - 2.0 * pad).max(0.0);
    let line = c.px(size::FORM_LINE_H);
    let control = c.px(size::CONTROL_H);

    let mut lines = ui::wrap_lines(c, &d.file_note, text::META, inner);
    if d.unsaved {
        lines.push("Unsaved changes are lost.".to_owned());
    }
    let mut switches = Vec::new();
    if let Some(on) = d.delete_file {
        switches.push((DeleteSwitch::File, on, "Also delete menel.toml".to_owned()));
    }
    if let Some((n, on)) = d.stop_sessions {
        let sessions = if n == 1 { "session" } else { "sessions" };
        let label = format!("Stop its {n} running {sessions}");
        switches.push((DeleteSwitch::Sessions, on, label));
    }

    let rows_h = if switches.is_empty() {
        0.0
    } else {
        switches.len() as f32 * control + gap
    };
    let h = 2.0 * pad
        + c.px(size::SECTION_H) / 2.0
        + lines.len() as f32 * line
        + gap
        + rows_h
        + control;
    let card = rect(
        area.x + (area.w - w) / 2.0,
        area.y + (area.h - h) / 3.0,
        w,
        h,
    );
    ui::card(c, card);
    let x = card.x + pad;
    let mut y = card.y + pad;
    c.text(
        x,
        y + c.px(size::SECTION_H) / 4.0,
        &format!("Delete workspace \"{}\"?", d.name),
        text::TITLE,
        Some(inner),
    );
    y += c.px(size::SECTION_H) / 2.0;
    for l in &lines {
        c.text(x, y + line / 2.0, l, text::META, Some(inner));
        y += line;
    }
    y += gap;
    for (which, on, label) in &switches {
        let cy = y + control / 2.0;
        let sw = ui::switch(c, x, cy, *on, false);
        let label_x = sw.x + sw.w + gap;
        let tw = c.text(
            label_x,
            cy,
            label,
            text::BODY,
            Some((x + inner - label_x).max(0.0)),
        );
        c.hit(
            rect(x, y, (label_x + tw - x).max(sw.w), control),
            Hit::Settings(SettingsHit::DeleteToggle(*which)),
        );
        y += control;
    }
    if !switches.is_empty() {
        y += gap;
    }
    let cancel = ui::button(c, card.x + w - pad, y, "Cancel", ButtonKind::Secondary);
    c.hit(cancel, Hit::Settings(SettingsHit::CancelDelete));
    let go = ui::button(c, cancel.x - gap, y, "Delete", ButtonKind::Primary);
    c.hit(go, Hit::Settings(SettingsHit::ConfirmDelete));
}
