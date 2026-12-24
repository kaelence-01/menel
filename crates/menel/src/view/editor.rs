//! The workspace form (ADR-0015) in the centre column of the Settings tab (ADR-0017): the
//! workspace's own fields or the selected session's, with the status line and the Save buttons
//! under them. It draws what `editor::Editor::view` describes and registers one hit per control.

use std::cell::Cell;

use menel_render::Rect;

use super::canvas::{Canvas, rect};
use super::theme::{DIM, FAILED, NEBULA, SILVER, WAITING, size, space, text};
use super::ui::{self, ButtonKind};
use super::vm::{
    ChoiceView, Dot, EditorField, EditorHit, EditorView, Hit, SessionForm, SettingsHit, StatusKind,
};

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

const RESTART_NOW: &str = "Restart now";

/// The draw state shared by the parts of the form.
struct Form<'a> {
    e: &'a EditorView,
    m: Metrics,
    /// Where the select with the open list was drawn.
    anchor: Cell<Option<Rect>>,
}

impl Form<'_> {
    fn focused(&self, f: EditorField) -> bool {
        self.e.focus == f
    }

    /// The message of the form's error when it is about `field`.
    fn problem(&self, field: EditorField) -> Option<&str> {
        self.e
            .problem
            .as_ref()
            .filter(|p| p.field == field)
            .map(|p| p.text.as_str())
    }

    /// Room for the message under `field`, `w` wide: its lines and the gap above them.
    fn problem_h(&self, c: &mut Canvas<'_>, field: EditorField, w: f32) -> f32 {
        self.problem(field).map_or(0.0, |t| {
            let lines = ui::wrap_lines(c, t, text::META, w).len().max(1);
            self.m.tight + lines as f32 * self.m.line
        })
    }

    /// The message of the form's error under `r` when it is about one of `fields`.
    fn problem_under(&self, c: &mut Canvas<'_>, r: Rect, w: f32, fields: &[EditorField]) {
        if let Some(t) = fields.iter().find_map(|f| self.problem(*f)) {
            ui::field_error(c, r.x, r.y + r.h + self.m.tight, w, t);
        }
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

    fn select(&self, c: &mut Canvas<'_>, r: Rect, field: EditorField, value: &str, error: bool) {
        ui::select(c, r, value, self.focused(field), error);
        hit(c, r, EditorHit::Field(field));
        if self.e.dropdown.is_some() && self.focused(field) {
            self.anchor.set(Some(r));
        }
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
            return self.select(c, r, select, &v.label, false);
        };
        let half = ((r.w - self.m.gap) / 2.0).max(0.0);
        self.select(c, rect(r.x, r.y, half, r.h), select, &v.label, false);
        let at = rect(r.x + half + self.m.gap, r.y, half, r.h);
        self.text(c, at, other, typed, "program", v.error);
    }
}

/// Fields in one column, or two when the form is wide enough.
struct Grid {
    x: f32,
    y: f32,
    cols: usize,
    col_w: f32,
    gap: f32,
    row_h: f32,
    /// A row taller by `extra` for an error message under one of its fields.
    tall_row: Option<usize>,
    extra: f32,
}

impl Grid {
    fn new(c: &Canvas<'_>, m: &Metrics, x: f32, y: f32, w: f32) -> Self {
        let cols: usize = if w >= c.px(size::SETTINGS_PAIR_W) {
            2
        } else {
            1
        };
        Self {
            x,
            y,
            cols,
            col_w: ((w - (cols - 1) as f32 * m.wide_gap) / cols as f32).max(0.0),
            gap: m.wide_gap,
            row_h: m.cell_h() + m.group,
            tall_row: None,
            extra: 0.0,
        }
    }

    /// Makes the row of cell `i` taller by `h`, for the message under its field.
    fn grow(&mut self, i: usize, h: f32) {
        if h > 0.0 {
            self.tall_row = Some(i / self.cols);
            self.extra = h;
        }
    }

    /// What rows above row `row` add to its top.
    fn shift(&self, row: usize) -> f32 {
        self.tall_row
            .filter(|t| *t < row)
            .map_or(0.0, |_| self.extra)
    }

    fn at(&self, i: usize) -> (f32, f32) {
        let row = i / self.cols;
        (
            self.x + (i % self.cols) as f32 * (self.col_w + self.gap),
            self.y + row as f32 * self.row_h + self.shift(row),
        )
    }

    /// The first cell after the rows that `n` cells fill.
    fn next_row(&self, n: usize) -> usize {
        n.div_ceil(self.cols) * self.cols
    }

    /// Where the rows that `n` cells fill end.
    fn bottom(&self, n: usize) -> f32 {
        let rows = n.div_ceil(self.cols);
        self.y + rows as f32 * self.row_h + self.shift(rows)
    }
}

/// Draws the form card over `area`.
/// Draws the form over `area`. Returns where the select with the open list is, for
/// [`dropdown`], which goes on top of everything drawn after the form.
pub(super) fn draw(c: &mut Canvas<'_>, e: &EditorView, area: Rect) -> Option<Rect> {
    ui::card(c, area);
    let pad = c.px(space::XL);
    let inner = rect(
        area.x + pad,
        area.y + pad,
        (area.w - 2.0 * pad).max(0.0),
        (area.h - 2.0 * pad).max(0.0),
    );
    let m = Metrics::new(c);
    let form = Form {
        e,
        m,
        anchor: Cell::new(None),
    };

    let top = header(c, e, inner);
    let footer_top = footer(c, &form, inner);
    if let Some(text) = &e.loading {
        let cy = top + (footer_top - top) / 2.0;
        c.text_centred(inner.x, inner.w, cy, text, text::META);
        return None;
    }
    let bottom = footer_top - m.group;
    if e.header {
        project(c, &form, inner.x, top, inner.w, bottom);
    } else if let Some(d) = &e.detail {
        session(c, &form, d, inner.x, top, inner.w, bottom);
    } else {
        let cy = top + m.field_h / 2.0;
        c.text(
            inner.x,
            cy,
            "No sessions yet. Add one to start from the form.",
            text::META,
            Some(inner.w),
        );
    }
    form.anchor.get()
}

/// The open list of the focused select, under `anchor` and inside `bounds`.
pub(super) fn dropdown(c: &mut Canvas<'_>, e: &EditorView, anchor: Rect, bounds: Rect) {
    let Some(d) = &e.dropdown else {
        return;
    };
    for (i, r) in ui::dropdown(c, anchor, d, bounds) {
        hit(c, r, EditorHit::Option(i));
    }
}

/// The title and the name, the file's path and the note about kept keys, then a divider. Returns
/// where the form starts.
fn header(c: &mut Canvas<'_>, e: &EditorView, inner: Rect) -> f32 {
    let (row, line, gap) = (
        c.px(size::CONTROL_H),
        c.px(size::FORM_LINE_H),
        c.px(space::L),
    );
    let cy = inner.y + row / 2.0;
    let mut x = inner.x;
    x += c.text(x, cy, "Workspace", text::TITLE, Some(inner.w)) + gap;
    let room = (inner.w - (x - inner.x)).max(0.0);
    c.text(x, cy, &e.name, text::DATA, Some(room));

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

/// The workspace's own fields, and the button that deletes it at `bottom`.
fn project(c: &mut Canvas<'_>, f: &Form<'_>, x: f32, y: f32, w: f32, bottom: f32) {
    let (e, m) = (f.e, f.m);
    let title = ui::group_title(c, x, y, w, "Project");
    let mut grid = Grid::new(c, &m, x, title.y + title.h + m.gap, w);
    for (i, field) in [(0, EditorField::Name), (3, EditorField::DefaultShellOther)] {
        let h = f.problem_h(c, field, grid.col_w);
        grid.grow(i, h);
    }
    let p = &e.project;

    let (cx, cy) = grid.at(0);
    let r = f.labelled(c, cx, cy, grid.col_w, "Name");
    f.text(c, r, EditorField::Name, &p.name, "my-project", p.name_error);
    f.problem_under(c, r, grid.col_w, &[EditorField::Name]);

    let (cx, cy) = grid.at(1);
    let r = f.labelled(c, cx, cy, grid.col_w, "Colour");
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
            super::theme::CYAN,
            0.0,
        );
    }

    let (cx, cy) = grid.at(2);
    let r = f.labelled(c, cx, cy, grid.col_w, "Root folder");
    f.text(c, r, EditorField::Root, &p.root, ".", false);

    let (cx, cy) = grid.at(3);
    let r = f.labelled(c, cx, cy, grid.col_w, "Default shell");
    f.choice(
        c,
        r,
        &p.shell,
        EditorField::DefaultShell,
        EditorField::DefaultShellOther,
    );
    f.problem_under(c, r, grid.col_w, &[EditorField::DefaultShellOther]);

    if e.can_delete {
        let cy = bottom - c.px(size::SEGMENT_H) / 2.0;
        let b = ui::text_button(c, x, cy, "Delete workspace…", true, false);
        c.hit(b, Hit::Settings(SettingsHit::DeleteWorkspace));
    }
}

/// The selected session's fields, its environment and the buttons that act on it, down to
/// `bottom`.
fn session(c: &mut Canvas<'_>, f: &Form<'_>, d: &SessionForm, x: f32, y: f32, w: f32, bottom: f32) {
    let m = f.m;
    let title = ui::group_title(c, x, y, w, "Session");
    let mut grid = Grid::new(c, &m, x, title.y + title.h + m.gap, w);
    let before_command = if d.agent.is_some() { 6 } else { 5 };
    let command_cell = grid.next_row(before_command);
    for (i, field, fw) in [
        (0, EditorField::SessionName, grid.col_w),
        (1, EditorField::SessionParent, grid.col_w),
        (2, EditorField::SessionShellOther, grid.col_w),
        (5, EditorField::SessionAgentOther, grid.col_w),
        (command_cell, EditorField::SessionCommand, w),
    ] {
        let h = f.problem_h(c, field, fw);
        grid.grow(i, h);
    }

    let (cx, cy) = grid.at(0);
    let r = f.labelled(c, cx, cy, grid.col_w, "Name");
    f.text(
        c,
        r,
        EditorField::SessionName,
        &d.name,
        "name",
        d.name_error,
    );
    f.problem_under(c, r, grid.col_w, &[EditorField::SessionName]);
    let (cx, cy) = grid.at(1);
    let r = f.labelled(c, cx, cy, grid.col_w, "Parent");
    f.select(
        c,
        r,
        EditorField::SessionParent,
        &d.parent.label,
        d.parent.error,
    );
    f.problem_under(c, r, grid.col_w, &[EditorField::SessionParent]);
    let (cx, cy) = grid.at(2);
    let r = f.labelled(c, cx, cy, grid.col_w, "Shell");
    f.choice(
        c,
        r,
        &d.shell,
        EditorField::SessionShell,
        EditorField::SessionShellOther,
    );
    f.problem_under(c, r, grid.col_w, &[EditorField::SessionShellOther]);
    let (cx, cy) = grid.at(3);
    let r = f.labelled(c, cx, cy, grid.col_w, "Folder");
    f.text(
        c,
        r,
        EditorField::SessionFolder,
        &d.folder,
        &d.folder_hint,
        false,
    );
    let (cx, cy) = grid.at(4);
    let r = f.labelled(c, cx, cy, grid.col_w, "Runs");
    f.select(c, r, EditorField::SessionRuns, &d.runs, false);
    let mut cells = 5;
    if let Some(agent) = &d.agent {
        let (cx, cy) = grid.at(5);
        let r = f.labelled(c, cx, cy, grid.col_w, "Agent");
        f.choice(
            c,
            r,
            agent,
            EditorField::SessionAgent,
            EditorField::SessionAgentOther,
        );
        f.problem_under(c, r, grid.col_w, &[EditorField::SessionAgentOther]);
        cells = 6;
    }
    if let Some(command) = &d.command {
        let at = command_cell;
        let (cx, cy) = grid.at(at);
        let r = f.labelled(c, cx, cy, w, "Command");
        f.text(
            c,
            r,
            EditorField::SessionCommand,
            command,
            "program \"argument with spaces\"",
            d.command_error,
        );
        f.problem_under(c, r, w, &[EditorField::SessionCommand]);
        cells = at + grid.cols;
    }

    let button_h = c.px(size::SEGMENT_H);
    let buttons_top = bottom - button_h;
    environment(c, f, d, x, grid.bottom(cells), w, buttons_top - m.gap);
    let cy = buttons_top + button_h / 2.0;
    let buttons = [
        ("Remove session", EditorField::RemoveSession, true),
        ("↑", EditorField::MoveUp, d.can_move_up),
        ("↓", EditorField::MoveDown, d.can_move_down),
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
    let env_problem =
        f.e.problem
            .as_ref()
            .filter(|p| matches!(p.field, EditorField::EnvKey(_)));
    if let Some(p) = env_problem {
        c.text_right(x + w, y + m.line / 2.0, &p.text, text::META.color(FAILED));
    } else if d.env.len() > shown {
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
        let button_w = if e.restart_selected {
            c.width(RESTART_NOW, text::LABEL) + 2.0 * m.gap + m.gap
        } else {
            0.0
        };
        let shown = c.text(
            inner.x,
            cy,
            &e.note,
            text::META.color(WAITING),
            Some((inner.w - button_w).max(0.0)),
        );
        if e.restart_selected {
            let r = ui::text_button(c, inner.x + shown + m.gap, cy, RESTART_NOW, true, false);
            hit(c, r, EditorHit::RestartSelected);
        }
    }
    let row_top = top + rule + note_h + c.px(space::S);
    let cy = row_top + control / 2.0;

    let mut right = inner.x + inner.w;
    let start = ui::button(c, right, row_top, "Save and start", ButtonKind::Primary);
    hit(c, start, EditorHit::SaveAndStart);
    right = start.x - m.gap;
    let save = ui::button(c, right, row_top, "Save", ButtonKind::Secondary);
    hit(c, save, EditorHit::Save);
    right = save.x - m.wide_gap;
    if e.restart_changed > 0 {
        let label = format!("Restart changed ({})", e.restart_changed);
        let restart = ui::button(c, right, row_top, &label, ButtonKind::Secondary);
        hit(c, restart, EditorHit::RestartChanged);
        right = restart.x - m.wide_gap;
    }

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

#[cfg(test)]
mod tests {
    use menel_ipc::msg::ProjectColor;
    use menel_render::{FontRole, FontWeight};

    use super::*;
    use crate::view::theme::VOID;
    use crate::view::vm::{FieldProblem, ProjectForm, SessionItem, StatusLine};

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
                    depth: 0,
                    running: true,
                    error: false,
                },
                SessionItem {
                    name: "api".into(),
                    depth: 1,
                    running: false,
                    error: false,
                },
            ],
            header: false,
            can_delete: false,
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
            restart_selected: false,
            restart_changed: 0,
            conflict: false,
            saving: false,
            toml: String::new(),
            toml_error_line: None,
            toml_stale: false,
            problem: None,
            dropdown: None,
        }
    }

    struct Drawn {
        hits: Vec<EditorHit>,
        texts: Vec<String>,
    }

    fn drawn_in(e: &EditorView, w: f32) -> Drawn {
        let mut m = measure;
        let mut c = Canvas::new(1.0, VOID, &mut m);
        draw(&mut c, e, rect(0.0, 0.0, w, 800.0));
        Drawn {
            hits: c
                .hits
                .into_iter()
                .filter_map(|h| match h.hit {
                    Hit::Editor(h) => Some(h),
                    _ => None,
                })
                .collect(),
            texts: c.frame.texts.into_iter().map(|t| t.text).collect(),
        }
    }

    fn drawn(e: &EditorView) -> Drawn {
        drawn_in(e, 560.0)
    }

    fn f(field: EditorField) -> EditorHit {
        EditorHit::Field(field)
    }

    #[test]
    fn a_session_form_registers_a_hit_for_every_control() {
        let d = drawn(&sample());
        for hit in [
            f(EditorField::SessionName),
            f(EditorField::SessionParent),
            f(EditorField::SessionShell),
            f(EditorField::SessionFolder),
            f(EditorField::SessionRuns),
            f(EditorField::SessionCommand),
            f(EditorField::RemoveSession),
            f(EditorField::MoveUp),
            f(EditorField::EnvKey(0)),
            f(EditorField::EnvValue(0)),
            f(EditorField::EnvRemove(0)),
            f(EditorField::AddVariable),
            EditorHit::Save,
            EditorHit::SaveAndStart,
        ] {
            assert!(d.hits.contains(&hit), "{hit:?}");
        }
        assert!(!d.hits.contains(&f(EditorField::MoveDown)), "disabled");
        assert!(!d.hits.contains(&f(EditorField::Name)), "a project field");
    }

    #[test]
    fn the_workspace_row_shows_the_project_fields_and_no_session_fields() {
        let mut e = sample();
        e.header = true;
        e.selected = None;
        e.detail = None;
        let d = drawn(&e);
        for hit in [
            f(EditorField::Name),
            f(EditorField::Root),
            f(EditorField::DefaultShell),
            EditorHit::Colour(None),
            EditorHit::Colour(Some(ProjectColor::Lime)),
        ] {
            assert!(d.hits.contains(&hit), "{hit:?}");
        }
        assert!(!d.hits.contains(&f(EditorField::SessionName)));
        assert!(!d.hits.contains(&f(EditorField::AddVariable)));
    }

    #[test]
    fn the_form_has_no_close_button_and_names_the_file() {
        let d = drawn(&sample());
        assert!(!d.texts.iter().any(|t| t == "Close"));
        assert!(d.texts.iter().any(|t| t == "Workspace"));
        assert!(d.texts.iter().any(|t| t.ends_with("menel.toml")));
        assert!(d.texts.iter().any(|t| t.contains("worktree, budget")));
        assert!(d.texts.iter().any(|t| t == "Not saved"));
    }

    #[test]
    fn the_waiting_note_shows_under_the_form() {
        let mut e = sample();
        e.note = "Changes apply when the session restarts.".into();
        let d = drawn(&e);
        assert!(d.texts.iter().any(|t| t.starts_with("Changes apply when")));
    }

    #[test]
    fn running_sessions_with_old_settings_offer_the_restart_buttons() {
        let mut e = sample();
        e.note = "1 running session keeps its old settings until restarted.".into();
        let d = drawn(&e);
        assert!(!d.hits.contains(&EditorHit::RestartSelected));
        assert!(!d.hits.contains(&EditorHit::RestartChanged));
        e.restart_selected = true;
        e.restart_changed = 2;
        let d = drawn(&e);
        assert!(d.hits.contains(&EditorHit::RestartSelected));
        assert!(d.hits.contains(&EditorHit::RestartChanged));
        assert!(d.texts.iter().any(|t| t == "Restart changed (2)"));
        assert!(d.texts.iter().any(|t| t == "Restart now"));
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
        assert!(d.hits.contains(&f(EditorField::Reload)));
        assert!(d.hits.contains(&f(EditorField::Overwrite)));
    }

    #[test]
    fn loading_shows_no_form() {
        let mut e = sample();
        e.loading = Some("Loading…".into());
        let d = drawn(&e);
        assert!(d.texts.iter().any(|t| t == "Loading…"));
        assert!(!d.hits.contains(&f(EditorField::SessionName)));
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
        assert!(d.hits.contains(&f(EditorField::SessionAgent)));
        assert!(!d.hits.contains(&f(EditorField::SessionCommand)));
        if let Some(d) = e.detail.as_mut() {
            d.runs = "Shell".into();
            d.agent = None;
        }
        let d = drawn(&e);
        assert!(!d.hits.contains(&f(EditorField::SessionAgent)));
    }

    #[test]
    fn other_shows_a_text_field_beside_the_select() {
        let mut e = sample();
        e.header = true;
        e.project.shell = choice("Other…", Some("nu"));
        let d = drawn(&e);
        assert!(d.hits.contains(&f(EditorField::DefaultShellOther)));
    }

    #[test]
    fn a_long_environment_list_is_windowed_around_the_focused_row() {
        let mut e = sample();
        if let Some(d) = e.detail.as_mut() {
            d.env = (0..40).map(|i| (format!("K{i}"), "v".into())).collect();
        }
        e.focus = EditorField::EnvValue(39);
        let d = drawn(&e);
        assert!(d.hits.contains(&f(EditorField::EnvValue(39))));
        assert!(!d.hits.contains(&f(EditorField::EnvValue(0))));
        assert!(d.texts.iter().any(|t| t.ends_with(" more")));
    }

    #[test]
    fn a_wide_form_pairs_its_fields_and_a_narrow_one_stacks_them() {
        let top = |w: f32, field| {
            let mut m = measure;
            let mut c = Canvas::new(1.0, VOID, &mut m);
            draw(&mut c, &sample(), rect(0.0, 0.0, w, 800.0));
            c.hits
                .into_iter()
                .find(|h| h.hit == Hit::Editor(f(field)))
                .map(|h| (h.rect.x, h.rect.y))
                .unwrap()
        };
        let (name_wide, parent_wide) = (
            top(760.0, EditorField::SessionName),
            top(760.0, EditorField::SessionParent),
        );
        assert_eq!(name_wide.1, parent_wide.1, "side by side");
        let (name, parent) = (
            top(420.0, EditorField::SessionName),
            top(420.0, EditorField::SessionParent),
        );
        assert_eq!(name.0, parent.0, "one column");
        assert!(parent.1 > name.1);
    }

    #[test]
    fn a_problem_is_written_under_its_field_and_pushes_the_next_row_down() {
        let msg = "Another session already has this name.";
        let layout = |problem: Option<FieldProblem>| {
            let mut e = sample();
            e.problem = problem;
            let mut m = measure;
            let mut c = Canvas::new(1.0, VOID, &mut m);
            draw(&mut c, &e, rect(0.0, 0.0, 760.0, 800.0));
            let at = |field| {
                c.hits
                    .iter()
                    .find(|h| h.hit == Hit::Editor(f(field)))
                    .map(|h| h.rect)
                    .unwrap()
            };
            let (name, shell) = (at(EditorField::SessionName), at(EditorField::SessionShell));
            let message = c
                .frame
                .texts
                .iter()
                .find(|t| t.text == msg)
                .map(|t| (t.y, t.color));
            (name, shell, message)
        };
        let (_, shell_before, none) = layout(None);
        assert_eq!(none, None);
        let (name, shell, message) = layout(Some(FieldProblem {
            field: EditorField::SessionName,
            text: msg.into(),
        }));
        let (y, colour) = message.expect("the message is drawn");
        assert_eq!(colour, FAILED);
        assert!(y > name.y + name.h, "under the field");
        assert!(y < shell.y, "above the next row");
        assert!(shell.y > shell_before.y, "the next row moves down");
    }

    #[test]
    fn an_environment_problem_replaces_the_more_note() {
        let mut e = sample();
        e.problem = Some(FieldProblem {
            field: EditorField::EnvKey(0),
            text: "A variable has no name.".into(),
        });
        assert!(
            drawn(&e)
                .texts
                .iter()
                .any(|t| t == "A variable has no name.")
        );
    }
}
