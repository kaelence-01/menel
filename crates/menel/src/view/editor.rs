//! The workspace editor sheet (ADR-0015): a form over the centre area, below the tab bar. It
//! draws what `editor::Editor::view` describes and registers one hit per control; the terminals
//! keep running under the SCRIM.

use menel_render::Rect;

use super::canvas::{Canvas, rect};
use super::theme::{CYAN, DIM, FAILED, NEBULA, SCRIM, SILVER, WAITING, radius, size, space, text};
use super::ui::{self, ButtonKind};
use super::vm::{
    ChoiceView, Dot, EditorField, EditorHit, EditorView, Hit, SessionForm, StatusKind,
};

const HINT: &str = "Tab next field · Ctrl+S save · Ctrl+Enter save and start · Esc close";

/// Heights and gaps of the form, in physical px.
#[derive(Clone, Copy)]
struct Metrics {
    field_h: f32,
    line: f32,
    tight: f32,
    gap: f32,
    group: f32,
    wide_gap: f32,
}

impl Metrics {
    fn new(c: &Canvas<'_>) -> Self {
        Self {
            field_h: c.px(size::FIELD_H),
            line: c.px(size::FORM_LINE_H),
            tight: c.px(space::XS),
            gap: c.px(space::M),
            group: c.px(space::L),
            wide_gap: c.px(space::XL),
        }
    }

    /// A label above a field.
    fn cell_h(&self) -> f32 {
        self.line + self.tight + self.field_h
    }
}

fn hit(c: &mut Canvas<'_>, r: Rect, h: EditorHit) {
    c.hit(r, Hit::Editor(h));
}

/// The draw state shared by the parts of the sheet.
struct Form<'a> {
    e: &'a EditorView,
    m: Metrics,
}

impl Form<'_> {
    fn focused(&self, f: EditorField) -> bool {
        self.e.focus == f
    }

    /// A label at `(x, y)` and the box of the field under it, `w` wide.
    fn labelled(&self, c: &mut Canvas<'_>, x: f32, y: f32, w: f32, label: &str) -> Rect {
        ui::field_label(c, x, y, label);
        rect(x, y + self.m.line + self.m.tight, w, self.m.field_h)
    }

    fn text(
        &self,
        c: &mut Canvas<'_>,
        r: Rect,
        field: EditorField,
        value: &str,
        placeholder: &str,
        error: bool,
    ) {
        let focused = self.focused(field);
        let caret = focused.then_some(self.e.caret);
        ui::text_field_at(c, r, value, placeholder, focused, error, caret);
        hit(c, r, EditorHit::Field(field));
    }

    fn select(&self, c: &mut Canvas<'_>, r: Rect, field: EditorField, value: &str) {
        ui::select(c, r, value, self.focused(field));
        hit(c, r, EditorHit::Field(field));
    }

    /// A select, with the text field of "Other…" beside it when that is chosen.
    fn choice(
        &self,
        c: &mut Canvas<'_>,
        r: Rect,
        v: &ChoiceView,
        select: EditorField,
        other: EditorField,
    ) {
        let Some(typed) = &v.other else {
            return self.select(c, r, select, &v.label);
        };
        let half = ((r.w - self.m.gap) / 2.0).max(0.0);
        self.select(c, rect(r.x, r.y, half, r.h), select, &v.label);
        let at = rect(r.x + half + self.m.gap, r.y, half, r.h);
        self.text(c, at, other, typed, "program", v.error);
    }
}

/// Draws the sheet over `area`.
pub(super) fn draw(c: &mut Canvas<'_>, e: &EditorView, area: Rect) {
    let inner = ui::sheet(c, area);
    let m = Metrics::new(c);
    let form = Form { e, m };

    let top = header(c, e, inner);
    let footer_top = footer(c, &form, inner);
    if let Some(text) = &e.loading {
        let cy = top + (footer_top - top) / 2.0;
        c.text_centred(inner.x, inner.w, cy, text, text::META);
        return;
    }
    let mut y = top;
    y = project(c, &form, inner.x, y, inner.w);
    y += m.group;
    sessions(c, &form, inner.x, y, inner.w, footer_top - m.group);
    if e.confirm_discard {
        discard(c, inner);
    }
}

/// The title, the name and the shortcuts, the file's path and the note about kept keys, then a
/// divider. Returns where the form starts.
fn header(c: &mut Canvas<'_>, e: &EditorView, inner: Rect) -> f32 {
    let (row, line, gap) = (
        c.px(size::CONTROL_H),
        c.px(size::FORM_LINE_H),
        c.px(space::L),
    );
    let cy = inner.y + row / 2.0;
    let right = inner.x + inner.w;
    let mut x = inner.x;
    x += c.text(x, cy, "Workspace", text::TITLE, Some(inner.w)) + gap;
    let hint_w = c.width(HINT, text::META);
    let name_room = (inner.w - (x - inner.x) - hint_w - gap).max(0.0);
    c.text(x, cy, &e.name, text::DATA, Some(name_room));
    let hint_room = (right - x).max(0.0);
    let hint_left = (right - hint_w).max(x);
    c.text(hint_left, cy, HINT, text::META, Some(hint_room));

    let mut y = inner.y + row;
    c.text(
        inner.x,
        y + line / 2.0,
        &e.path,
        text::DATA.color(SILVER),
        Some(inner.w),
    );
    y += line;
    if !e.kept.is_empty() {
        c.text(inner.x, y + line / 2.0, &e.kept, text::META, Some(inner.w));
        y += line;
    }
    y += c.px(space::M);
    let rule = c.px(size::BORDER);
    c.fill(rect(inner.x, y, inner.w, rule), NEBULA, 0.0);
    y + rule + c.px(space::L)
}

/// The project fields in one row, or two on a narrow sheet. Returns the bottom of the group.
fn project(c: &mut Canvas<'_>, f: &Form<'_>, x: f32, y: f32, w: f32) -> f32 {
    let (e, m) = (f.e, f.m);
    let title = ui::group_title(c, x, y, w, "Project");
    let y = title.y + title.h + m.gap;
    let cols: usize = if w >= c.px(size::EDITOR_WIDE_W) { 4 } else { 2 };
    let col_w = ((w - (cols - 1) as f32 * m.wide_gap) / cols as f32).max(0.0);
    let at = |i: usize| {
        (
            x + (i % cols) as f32 * (col_w + m.wide_gap),
            y + (i / cols) as f32 * (m.cell_h() + m.group),
        )
    };
    let p = &e.project;

    let (cx, cy) = at(0);
    let r = f.labelled(c, cx, cy, col_w, "Name");
    f.text(c, r, EditorField::Name, &p.name, "my-project", p.name_error);

    let (cx, cy) = at(1);
    let r = f.labelled(c, cx, cy, col_w, "Colour");
    let swatches = ui::swatches(c, r.x, r.y + r.h / 2.0, p.colour);
    for (colour, sw) in &swatches {
        hit(c, *sw, EditorHit::Colour(*colour));
    }
    if f.focused(EditorField::Colour)
        && let (Some((_, first)), Some((_, last))) = (swatches.first(), swatches.last())
    {
        let ring = c.px(size::FOCUS_RING);
        c.fill(
            rect(first.x, r.y + r.h - ring, last.x + last.w - first.x, ring),
            CYAN,
            0.0,
        );
    }

    let (cx, cy) = at(2);
    let r = f.labelled(c, cx, cy, col_w, "Root folder");
    f.text(c, r, EditorField::Root, &p.root, ".", false);

    let (cx, cy) = at(3);
    let r = f.labelled(c, cx, cy, col_w, "Default shell");
    f.choice(
        c,
        r,
        &p.shell,
        EditorField::DefaultShell,
        EditorField::DefaultShellOther,
    );

    let rows = 4_usize.div_ceil(cols);
    y + rows as f32 * m.cell_h() + (rows - 1) as f32 * m.group
}

/// The session list on the left and the selected session on the right, down to `bottom`.
fn sessions(c: &mut Canvas<'_>, f: &Form<'_>, x: f32, y: f32, w: f32, bottom: f32) {
    let m = f.m;
    let title = ui::group_title(c, x, y, w, "Sessions");
    let y = title.y + title.h + m.gap;
    let list_w = c.px(size::EDITOR_LIST_W).min(w / 3.0);
    session_list(c, f, x, y, list_w, bottom);
    let detail_x = x + list_w + m.wide_gap;
    let detail_w = (w - list_w - m.wide_gap).max(0.0);
    match &f.e.detail {
        Some(d) => detail(c, f, d, detail_x, y, detail_w, bottom),
        None => {
            let cy = y + m.field_h / 2.0;
            c.text(
                detail_x,
                cy,
                "No sessions yet. Add one to start from the form.",
                text::META,
                Some(detail_w),
            );
        }
    }
}

fn session_list(c: &mut Canvas<'_>, f: &Form<'_>, x: f32, y: f32, w: f32, bottom: f32) {
    let (e, m) = (f.e, f.m);
    let button_h = c.px(size::SEGMENT_H);
    let fit = (((bottom - y - button_h - m.gap) / m.field_h).floor() as usize).max(1);
    let selected = e.selected.unwrap_or(0);
    let first = (selected + 1).saturating_sub(fit);
    let shown = e.sessions.len().saturating_sub(first).min(fit);
    for (slot, (i, s)) in e
        .sessions
        .iter()
        .enumerate()
        .skip(first)
        .take(fit)
        .enumerate()
    {
        let row = rect(x, y + slot as f32 * m.field_h, w, m.field_h);
        let focused = f.focused(EditorField::SessionList);
        ui::session_row(
            c,
            row,
            &s.label,
            s.running,
            e.selected == Some(i),
            focused,
            s.error,
        );
        hit(c, row, EditorHit::Session(i));
    }
    let cy = y + shown as f32 * m.field_h + m.gap + button_h / 2.0;
    let detail = e.detail.as_ref();
    let buttons = [
        ("+ Add session", EditorField::AddSession, true),
        ("Remove", EditorField::RemoveSession, detail.is_some()),
        (
            "↑",
            EditorField::MoveUp,
            detail.is_some_and(|d| d.can_move_up),
        ),
        (
            "↓",
            EditorField::MoveDown,
            detail.is_some_and(|d| d.can_move_down),
        ),
    ];
    let mut bx = x;
    for (label, field, enabled) in buttons {
        let r = ui::text_button(c, bx, cy, label, enabled, f.focused(field));
        if enabled {
            hit(c, r, EditorHit::Field(field));
        }
        bx = r.x + r.w + c.px(space::S);
    }
}

fn detail(c: &mut Canvas<'_>, f: &Form<'_>, d: &SessionForm, x: f32, y: f32, w: f32, bottom: f32) {
    let m = f.m;
    let col_w = ((w - m.wide_gap) / 2.0).max(0.0);
    let right = x + col_w + m.wide_gap;
    let row = m.cell_h() + m.group;

    let r = f.labelled(c, x, y, col_w, "Name");
    f.text(
        c,
        r,
        EditorField::SessionName,
        &d.name,
        "name",
        d.name_error,
    );
    let r = f.labelled(c, right, y, col_w, "Parent");
    f.select(c, r, EditorField::SessionParent, &d.parent.label);
    if d.parent.error {
        c.ring(r, FAILED, radius::CONTROL, size::BORDER);
    }

    let y = y + row;
    let r = f.labelled(c, x, y, col_w, "Shell");
    f.choice(
        c,
        r,
        &d.shell,
        EditorField::SessionShell,
        EditorField::SessionShellOther,
    );
    let r = f.labelled(c, right, y, col_w, "Folder");
    f.text(
        c,
        r,
        EditorField::SessionFolder,
        &d.folder,
        &d.folder_hint,
        false,
    );

    let y = y + row;
    let r = f.labelled(c, x, y, col_w, "Runs");
    f.select(c, r, EditorField::SessionRuns, &d.runs);
    if let Some(agent) = &d.agent {
        let r = f.labelled(c, right, y, col_w, "Agent");
        f.choice(
            c,
            r,
            agent,
            EditorField::SessionAgent,
            EditorField::SessionAgentOther,
        );
    }
    let mut y = y + row;
    if let Some(command) = &d.command {
        let r = f.labelled(c, x, y, w, "Command");
        f.text(
            c,
            r,
            EditorField::SessionCommand,
            command,
            "program \"argument with spaces\"",
            d.command_error,
        );
        y += row;
    }
    environment(c, f, d, x, y, w, bottom);
}

fn environment(
    c: &mut Canvas<'_>,
    f: &Form<'_>,
    d: &SessionForm,
    x: f32,
    y: f32,
    w: f32,
    bottom: f32,
) {
    let m = f.m;
    ui::field_label(c, x, y, "Environment");
    let rows_top = y + m.line + m.tight;
    let button_h = c.px(size::SEGMENT_H);
    let step = m.field_h + m.gap;
    let fit = (((bottom - rows_top - button_h - m.gap) / step).floor() as usize).max(1);
    let focused_row = match f.e.focus {
        EditorField::EnvKey(i) | EditorField::EnvValue(i) | EditorField::EnvRemove(i) => Some(i),
        _ => None,
    };
    let first = focused_row.map_or(0, |i| (i + 1).saturating_sub(fit));
    let shown = d.env.len().saturating_sub(first).min(fit);
    if d.env.len() > shown {
        let note = format!("{} more", d.env.len() - shown);
        c.text_right(x + w, y + m.line / 2.0, &note, text::META);
    }
    for (slot, (i, (key, value))) in d.env.iter().enumerate().skip(first).take(fit).enumerate() {
        let r = rect(x, rows_top + slot as f32 * step, w, m.field_h);
        let (cell, caret) = match f.e.focus {
            EditorField::EnvKey(n) if n == i => (Some(0), Some(f.e.caret)),
            EditorField::EnvValue(n) if n == i => (Some(1), Some(f.e.caret)),
            EditorField::EnvRemove(n) if n == i => (Some(2), None),
            _ => (None, None),
        };
        let (k, v, rm) = ui::key_value_row_at(c, r, key, value, cell, caret);
        hit(c, k, EditorHit::Field(EditorField::EnvKey(i)));
        hit(c, v, EditorHit::Field(EditorField::EnvValue(i)));
        hit(c, rm, EditorHit::Field(EditorField::EnvRemove(i)));
    }
    let cy = rows_top + shown as f32 * step + button_h / 2.0;
    let add = ui::text_button(
        c,
        x,
        cy,
        "+ Add variable",
        true,
        f.focused(EditorField::AddVariable),
    );
    hit(c, add, EditorHit::Field(EditorField::AddVariable));
}

/// The status line, the note about running sessions and the buttons. Returns the top of the
/// footer: where the form must stop.
fn footer(c: &mut Canvas<'_>, f: &Form<'_>, inner: Rect) -> f32 {
    let (e, m) = (f.e, f.m);
    let control = c.px(size::CONTROL_H);
    let note_h = if e.note.is_empty() { 0.0 } else { m.line };
    let top = inner.y + inner.h - control - note_h - c.px(space::L);
    let rule = c.px(size::BORDER);
    c.fill(rect(inner.x, top, inner.w, rule), NEBULA, 0.0);
    if !e.note.is_empty() {
        let cy = top + rule + m.tight + m.line / 2.0;
        c.text(
            inner.x,
            cy,
            &e.note,
            text::META.color(WAITING),
            Some(inner.w),
        );
    }
    let row_top = top + rule + note_h + c.px(space::S);
    let cy = row_top + control / 2.0;

    let mut right = inner.x + inner.w;
    let close = ui::button(c, right, row_top, "Close", ButtonKind::Secondary);
    hit(c, close, EditorHit::Close);
    right = close.x - m.gap;
    let start = ui::button(c, right, row_top, "Save and start", ButtonKind::Primary);
    hit(c, start, EditorHit::SaveAndStart);
    right = start.x - m.gap;
    let save = ui::button(c, right, row_top, "Save", ButtonKind::Secondary);
    hit(c, save, EditorHit::Save);
    right = save.x - m.wide_gap;

    let (dot, ink, style) = match e.status.kind {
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
    if e.conflict {
        let buttons = ["Reload", "Overwrite"];
        let widths: f32 = buttons
            .iter()
            .map(|b| c.width(b, text::LABEL) + 2.0 * c.px(space::M) + c.px(space::S))
            .sum();
        room = (room - widths).max(0.0);
        let shown = c.text(text_x, cy, &e.status.text, style.color(ink), Some(room));
        let mut bx = text_x + shown + c.px(space::L);
        for (label, field) in [
            ("Reload", EditorField::Reload),
            ("Overwrite", EditorField::Overwrite),
        ] {
            let r = ui::text_button(c, bx, cy, label, true, f.focused(field));
            hit(c, r, EditorHit::Field(field));
            bx = r.x + r.w + c.px(space::S);
        }
    } else {
        c.text(text_x, cy, &e.status.text, style.color(ink), Some(room));
    }
    top
}

/// The question before unsaved changes are dropped, over a SCRIM.
fn discard(c: &mut Canvas<'_>, inner: Rect) {
    c.fill(inner, SCRIM, 0.0);
    let (pad, gap) = (c.px(space::XL), c.px(space::M));
    let w = c.px(size::DIALOG_W).min(inner.w);
    let line = c.px(size::FORM_LINE_H);
    let control = c.px(size::CONTROL_H);
    let h = 2.0 * pad + c.px(size::SECTION_H) / 2.0 + line + gap + control;
    let card = rect(
        inner.x + (inner.w - w) / 2.0,
        inner.y + (inner.h - h) / 3.0,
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
        "What you changed in this workspace is not saved.",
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
    hit(c, keep, EditorHit::KeepEditing);
    let go = ui::button(c, keep.x - gap, y, "Discard", ButtonKind::Primary);
    hit(c, go, EditorHit::Discard);
}

#[cfg(test)]
mod tests {
    use menel_ipc::msg::ProjectColor;
    use menel_render::{FontRole, FontWeight};

    use super::*;
    use crate::view::theme::VOID;
    use crate::view::vm::{ProjectForm, SessionItem, StatusLine};

    fn measure(t: &str, s: f32, _: FontRole, _: FontWeight, _: f32) -> f32 {
        t.chars().count() as f32 * s * 0.6
    }

    fn choice(label: &str, other: Option<&str>) -> ChoiceView {
        ChoiceView {
            label: label.into(),
            other: other.map(str::to_owned),
            error: false,
        }
    }

    fn sample() -> EditorView {
        EditorView {
            loading: None,
            name: "acl-financiero".into(),
            path: "C:\\work\\acl\\menel.toml".into(),
            kept: "Kept, not editable here: worktree, budget".into(),
            focus: EditorField::Name,
            caret: 3,
            project: ProjectForm {
                name: "acl-financiero".into(),
                name_error: false,
                colour: Some(ProjectColor::Violet),
                root: String::new(),
                shell: choice("wsl:Ubuntu", None),
            },
            sessions: vec![
                SessionItem {
                    name: "agent".into(),
                    label: "agent".into(),
                    running: true,
                    error: false,
                },
                SessionItem {
                    name: "api".into(),
                    label: "↳ api".into(),
                    running: false,
                    error: false,
                },
            ],
            selected: Some(1),
            detail: Some(SessionForm {
                name: "api".into(),
                name_error: false,
                parent: choice("agent", None),
                shell: choice("Default", None),
                folder_hint: "root".into(),
                folder: "services/api".into(),
                runs: "Command".into(),
                agent: None,
                command: Some("cargo watch -x test".into()),
                command_error: false,
                env: vec![("RUST_LOG".into(), "info".into())],
                can_move_up: true,
                can_move_down: false,
            }),
            status: StatusLine {
                text: "Not saved".into(),
                kind: StatusKind::Unsaved,
            },
            note: String::new(),
            conflict: false,
            confirm_discard: false,
            saving: false,
        }
    }

    struct Drawn {
        hits: Vec<EditorHit>,
        texts: Vec<String>,
    }

    fn drawn(e: &EditorView) -> Drawn {
        let mut m = measure;
        let mut c = Canvas::new(1.0, VOID, &mut m);
        // As `view::build` draws the sheet.
        c.set_popup(true);
        draw(&mut c, e, rect(0.0, 0.0, 880.0, 800.0));
        Drawn {
            hits: c
                .hits
                .into_iter()
                .filter_map(|h| match h.hit {
                    Hit::Editor(h) => Some(h),
                    _ => None,
                })
                .collect(),
            texts: c.frame.popup.texts.into_iter().map(|t| t.text).collect(),
        }
    }

    #[test]
    fn the_sheet_registers_a_hit_for_every_control() {
        let d = drawn(&sample());
        let f = |field| EditorHit::Field(field);
        for hit in [
            f(EditorField::Name),
            f(EditorField::Root),
            f(EditorField::DefaultShell),
            EditorHit::Colour(None),
            EditorHit::Colour(Some(ProjectColor::Lime)),
            EditorHit::Session(0),
            EditorHit::Session(1),
            f(EditorField::AddSession),
            f(EditorField::RemoveSession),
            f(EditorField::MoveUp),
            f(EditorField::SessionName),
            f(EditorField::SessionParent),
            f(EditorField::SessionShell),
            f(EditorField::SessionFolder),
            f(EditorField::SessionRuns),
            f(EditorField::SessionCommand),
            f(EditorField::EnvKey(0)),
            f(EditorField::EnvValue(0)),
            f(EditorField::EnvRemove(0)),
            f(EditorField::AddVariable),
            EditorHit::Save,
            EditorHit::SaveAndStart,
            EditorHit::Close,
        ] {
            assert!(d.hits.contains(&hit), "{hit:?}");
        }
        assert!(!d.hits.contains(&f(EditorField::MoveDown)), "disabled");
        assert!(!d.hits.contains(&EditorHit::Discard));
    }

    #[test]
    fn the_header_names_the_file_and_the_kept_keys() {
        let d = drawn(&sample());
        assert!(d.texts.iter().any(|t| t == "Workspace"));
        assert!(d.texts.iter().any(|t| t.ends_with("menel.toml")));
        assert!(d.texts.iter().any(|t| t.contains("worktree, budget")));
        assert!(d.texts.iter().any(|t| t == "Not saved"));
    }

    #[test]
    fn the_discard_question_has_its_two_buttons() {
        let mut e = sample();
        e.confirm_discard = true;
        let d = drawn(&e);
        assert!(d.hits.contains(&EditorHit::Discard));
        assert!(d.hits.contains(&EditorHit::KeepEditing));
        assert!(d.texts.iter().any(|t| t == "Discard changes?"));
    }

    #[test]
    fn a_conflict_offers_reload_and_overwrite() {
        let mut e = sample();
        e.conflict = true;
        e.status = StatusLine {
            text: "menel.toml changed on disk.".into(),
            kind: StatusKind::Warning,
        };
        let d = drawn(&e);
        assert!(d.hits.contains(&EditorHit::Field(EditorField::Reload)));
        assert!(d.hits.contains(&EditorHit::Field(EditorField::Overwrite)));
    }

    #[test]
    fn loading_shows_no_form() {
        let mut e = sample();
        e.loading = Some("Loading…".into());
        let d = drawn(&e);
        assert!(d.texts.iter().any(|t| t == "Loading…"));
        assert!(!d.hits.contains(&EditorHit::Field(EditorField::Name)));
    }

    #[test]
    fn an_agent_session_shows_its_select_and_a_shell_session_neither() {
        let mut e = sample();
        if let Some(d) = e.detail.as_mut() {
            d.runs = "Agent".into();
            d.command = None;
            d.agent = Some(choice("claude", None));
        }
        let d = drawn(&e);
        assert!(
            d.hits
                .contains(&EditorHit::Field(EditorField::SessionAgent))
        );
        assert!(
            !d.hits
                .contains(&EditorHit::Field(EditorField::SessionCommand))
        );
        if let Some(d) = e.detail.as_mut() {
            d.runs = "Shell".into();
            d.agent = None;
        }
        let d = drawn(&e);
        assert!(
            !d.hits
                .contains(&EditorHit::Field(EditorField::SessionAgent))
        );
    }

    #[test]
    fn other_shows_a_text_field_beside_the_select() {
        let mut e = sample();
        e.project.shell = choice("Other…", Some("nu"));
        let d = drawn(&e);
        assert!(
            d.hits
                .contains(&EditorHit::Field(EditorField::DefaultShellOther))
        );
    }

    #[test]
    fn a_long_environment_list_is_windowed_around_the_focused_row() {
        let mut e = sample();
        if let Some(d) = e.detail.as_mut() {
            d.env = (0..40).map(|i| (format!("K{i}"), "v".into())).collect();
        }
        e.focus = EditorField::EnvValue(39);
        let d = drawn(&e);
        assert!(
            d.hits
                .contains(&EditorHit::Field(EditorField::EnvValue(39)))
        );
        assert!(!d.hits.contains(&EditorHit::Field(EditorField::EnvValue(0))));
        assert!(d.texts.iter().any(|t| t.ends_with(" more")));
    }
}
