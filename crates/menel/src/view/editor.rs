//! The workspace form (ADR-0015) in the centre column of the Settings tab (ADR-0017): the
//! workspace's fields and one card per session (ADR-0025 §4), with the status line and the Save
//! buttons under them. It draws what `editor::Editor::view` describes and registers one hit per
//! control. The canvas cannot clip, so the body scrolls by whole blocks ([`FormLayout`]).

use std::cell::Cell;

use menel_render::Rect;

use super::canvas::{Canvas, rect};
use super::theme::{
    CYAN, DIM, ELEVATED, FAILED, NEBULA, OBSIDIAN, SILVER, WAITING, radius, size, space, text,
};
use super::ui::{self, ButtonKind, TreeDrop};
use super::vm::{
    ChoiceView, Dot, EditorField, EditorHit, EditorView, Hit, SessionForm, SessionItem,
    SettingsHit, StatusKind, TreeDrag, TreeZone,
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
const BROWSE: &str = "Browse…";
const ADD_SESSION: &str = "+ Add session";
const DELETE: &str = "Delete workspace…";
const SESSIONS_NOTE: &str = "Each session browses the folders of its own shell.";
const NO_SESSIONS: &str = "No sessions yet. Add one to start from the form.";
const OPENS_PREFIX: &str = "Opens in ";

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

    /// Where the rows that `n` cells fill end.
    fn bottom(&self, n: usize) -> f32 {
        let rows = n.div_ceil(self.cols);
        self.y + rows as f32 * self.row_h + self.shift(rows)
    }
}

// ----- layout ---------------------------------------------------------------------------------

/// One line of a session card.
#[derive(Debug, Clone, PartialEq)]
enum Row {
    /// Handle, mark, name, shell, folder and where it opens.
    Head,
    /// Labelled fields side by side.
    Fields(Vec<EditorField>),
    Command,
    EnvLabel,
    EnvVar(usize),
    AddVariable,
    Actions,
}

impl Row {
    fn holds(&self, f: EditorField) -> bool {
        use EditorField::*;
        match (self, f) {
            (Row::Head, SessionShell | SessionFolder) => true,
            (Row::Fields(cells), SessionAgentOther) => cells.contains(&SessionAgent),
            (Row::Fields(cells), f) => cells.contains(&f),
            (Row::Command, SessionCommand) => true,
            (Row::EnvVar(i), EnvKey(n) | EnvValue(n) | EnvRemove(n)) => *i == n,
            (Row::AddVariable, AddVariable) => true,
            (Row::Actions, RemoveSession | MoveUp | MoveDown) => true,
            _ => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Part {
    Project,
    Sessions,
    /// A whole card, or one row of a card taller than the view. Each row is `(row, offset from
    /// the top of the block, height)`.
    Card(usize, Vec<(Row, f32, f32)>),
    /// "+ Add session" and "Delete workspace…".
    Tail,
}

#[derive(Debug, Clone)]
struct Block {
    part: Part,
    /// Space above it, unless it is the first one drawn.
    gap: f32,
    h: f32,
}

/// The body of the form as the blocks it scrolls by. A scroll offset is the index of the first
/// block drawn.
#[derive(Debug, Clone)]
pub(crate) struct FormLayout {
    /// Between the header and the footer.
    view: Rect,
    /// Height of a "more" line.
    line: f32,
    blocks: Vec<Block>,
    /// First and last block of what has the focus.
    target: Option<(usize, usize)>,
}

impl FormLayout {
    /// One past the last block drawn when `first` is the first one. At least one is drawn.
    fn end(&self, first: usize) -> usize {
        let len = self.blocks.len();
        let above = if first > 0 { self.line } else { 0.0 };
        let fit = |room: f32| {
            let mut used = 0.0;
            let mut n = first;
            for (i, b) in self.blocks.iter().enumerate().skip(first) {
                used += b.h + if i > first { b.gap } else { 0.0 };
                if used > room {
                    break;
                }
                n = i + 1;
            }
            n
        };
        if fit(self.view.h - above) == len {
            return len;
        }
        fit(self.view.h - above - self.line).max(first + 1).min(len)
    }

    /// `first` kept from scrolling past the point where the last block shows.
    pub(crate) fn clamp(&self, first: usize) -> usize {
        let last = self.blocks.len().saturating_sub(1);
        let max = (0..last)
            .find(|f| self.end(*f) == self.blocks.len())
            .unwrap_or(last);
        first.min(max)
    }

    /// The offset nearest to `first` that shows what has the focus, its start before its end
    /// when both do not fit.
    pub(crate) fn reveal(&self, first: usize) -> usize {
        let first = self.clamp(first);
        let Some((from, to)) = self.target else {
            return first;
        };
        let mut at = first.min(from);
        while at < from && self.end(at) <= to {
            at += 1;
        }
        at
    }
}

/// Parts of the card head, in physical px from the left of the card's content.
struct Head {
    two_rows: bool,
    name_x: f32,
    shell: (f32, f32),
    folder: (f32, f32),
    browse_x: f32,
}

fn head(c: &mut Canvas<'_>, w: f32) -> Head {
    let (gap, handle) = (c.px(space::M), c.px(size::TREE_HANDLE_W));
    let name_x = handle + c.px(size::STATUS_MARK) + c.px(space::S);
    let browse = ui::text_button_width(c, BROWSE);
    let browse_x = (w - browse).max(0.0);
    let shell_w = c.px(size::SESSION_SHELL_W);
    let one_x = name_x + c.px(size::SESSION_NAME_W) + gap;
    let one_folder = browse_x - gap - (one_x + shell_w + gap);
    let two_rows = one_folder < c.px(size::SESSION_FOLDER_MIN_W);
    let (shell_x, shell_w) = if two_rows {
        let room = (browse_x - 2.0 * gap - handle).max(0.0);
        (handle, shell_w.min((room / 2.0).floor()))
    } else {
        (one_x, shell_w)
    };
    let folder_x = shell_x + shell_w + gap;
    Head {
        two_rows,
        name_x,
        shell: (shell_x, shell_w),
        folder: (folder_x, (browse_x - gap - folder_x).max(0.0)),
        browse_x,
    }
}

/// The lines under the folder of a card, `w` wide. A path too long keeps its end.
fn opens_lines(c: &mut Canvas<'_>, s: &SessionItem, w: f32) -> Vec<String> {
    if s.opens.bad {
        return ui::wrap_lines(c, &s.opens.text, text::DATA, w);
    }
    match s.opens.text.strip_prefix(OPENS_PREFIX) {
        Some(path) => {
            let room = (w - c.width(OPENS_PREFIX, text::DATA)).max(0.0);
            let path = ui::clip_value(c, path, text::DATA, room, true);
            vec![format!("{OPENS_PREFIX}{path}")]
        }
        None => vec![s.opens.text.clone()],
    }
}

/// Where the card of a session at `depth` starts and how wide it is, inside `w`.
fn card_span(c: &Canvas<'_>, depth: u8, w: f32) -> (f32, f32) {
    let indent = (f32::from(depth) * c.px(size::TREE_INDENT)).min((w / 3.0).floor());
    (indent, w - indent)
}

fn pair_cols(c: &Canvas<'_>, w: f32) -> usize {
    if w >= c.px(size::SETTINGS_PAIR_W) {
        2
    } else {
        1
    }
}

/// The rows of the card of session `i` as `(row, space above, height)`; `detail` is set on the
/// expanded one.
fn card_rows(
    c: &mut Canvas<'_>,
    f: &Form<'_>,
    s: &SessionItem,
    detail: Option<&SessionForm>,
    w: f32,
) -> Vec<(Row, f32, f32)> {
    let m = f.m;
    let h = head(c, w);
    let lines = opens_lines(c, s, (w - c.px(size::TREE_HANDLE_W)).max(0.0)).len();
    let controls = if h.two_rows {
        2.0 * m.field_h + m.tight
    } else {
        m.field_h
    };
    let mut rows = vec![(Row::Head, 0.0, controls + m.tight + lines as f32 * m.line)];
    let Some(d) = detail else {
        return rows;
    };
    let mut cells = vec![EditorField::SessionName, EditorField::SessionParent];
    if d.shell.other.is_some() {
        cells.push(EditorField::SessionShellOther);
    }
    cells.push(EditorField::SessionRuns);
    if d.agent.is_some() {
        cells.push(EditorField::SessionAgent);
    }
    let cols = pair_cols(c, w);
    let col_w = ((w - (cols - 1) as f32 * m.wide_gap) / cols as f32).max(0.0);
    for chunk in cells.chunks(cols) {
        let extra = chunk
            .iter()
            .map(|field| {
                let field = match field {
                    EditorField::SessionAgent => EditorField::SessionAgentOther,
                    other => *other,
                };
                f.problem_h(c, field, col_w)
            })
            .fold(0.0, f32::max);
        rows.push((Row::Fields(chunk.to_vec()), m.group, m.cell_h() + extra));
    }
    if d.command.is_some() {
        let extra = f.problem_h(c, EditorField::SessionCommand, w);
        rows.push((Row::Command, m.group, m.cell_h() + extra));
    }
    rows.push((Row::EnvLabel, m.group, m.line));
    for i in 0..d.env.len() {
        let gap = if i == 0 { m.tight } else { m.gap };
        rows.push((Row::EnvVar(i), gap, m.field_h));
    }
    let button = c.px(size::SEGMENT_H);
    rows.push((Row::AddVariable, m.gap, button));
    rows.push((Row::Actions, m.group, button));
    rows
}

/// The height of the workspace's fields and the note about mixed systems.
fn project_h(c: &mut Canvas<'_>, f: &Form<'_>, w: f32) -> f32 {
    let m = f.m;
    let top = c.px(size::FORM_LINE_H) + c.px(size::BORDER) + m.gap;
    let grid = project_grid(c, f, 0.0, top, w);
    let mut h = grid.bottom(4) - m.group;
    if let Some(note) = &f.e.project.mixed {
        h += m.group + note_h(c, m, note, w);
    }
    h
}

fn note_h(c: &mut Canvas<'_>, m: Metrics, note: &str, w: f32) -> f32 {
    let inner = (w - 2.0 * m.gap).max(0.0);
    let lines = ui::wrap_lines(c, note, text::META, inner).len();
    2.0 * m.gap + lines as f32 * m.line
}

fn sessions_h(c: &mut Canvas<'_>, f: &Form<'_>, w: f32) -> f32 {
    let m = f.m;
    let lines = ui::wrap_lines(c, SESSIONS_NOTE, text::META, w).len();
    let mut h = m.line + c.px(size::BORDER) + lines as f32 * m.line;
    if f.e.sessions.is_empty() {
        let empty = ui::wrap_lines(c, NO_SESSIONS, text::META, w).len();
        h += m.gap + empty as f32 * m.line;
    }
    h
}

/// The blocks of the body inside `view`. While a session is dragged every card is collapsed.
fn blocks(c: &mut Canvas<'_>, f: &Form<'_>, view: Rect, dragging: bool) -> FormLayout {
    let (e, m) = (f.e, f.m);
    let w = view.w;
    let mut blocks = vec![
        Block {
            part: Part::Project,
            gap: 0.0,
            h: project_h(c, f, w),
        },
        Block {
            part: Part::Sessions,
            gap: m.wide_gap,
            h: sessions_h(c, f, w),
        },
    ];
    let pad = m.gap;
    for (i, s) in e.sessions.iter().enumerate() {
        let detail = e
            .detail
            .as_ref()
            .filter(|_| !dragging && !e.header && e.selected == Some(i));
        let (_, card_w) = card_span(c, s.depth, w);
        let inner = (card_w - 2.0 * pad).max(0.0);
        let rows = card_rows(c, f, s, detail, inner);
        let gap = if i == 0 { m.gap } else { c.px(space::S) };
        let whole = 2.0 * pad + rows.iter().map(|(_, g, h)| g + h).sum::<f32>();
        // A view it does not fit in also has both "more" lines.
        if rows.len() == 1 || whole <= view.h - 2.0 * m.line {
            let mut y = pad;
            let placed = rows
                .into_iter()
                .map(|(row, g, h)| {
                    y += g + h;
                    (row, y - h, h)
                })
                .collect();
            blocks.push(Block {
                part: Part::Card(i, placed),
                gap,
                h: whole,
            });
            continue;
        }
        let n = rows.len();
        for (k, (row, g, h)) in rows.into_iter().enumerate() {
            let top = if k == 0 { pad } else { 0.0 };
            let below = if k + 1 == n { pad } else { 0.0 };
            blocks.push(Block {
                part: Part::Card(i, vec![(row, top, h)]),
                gap: if k == 0 { gap } else { g },
                h: top + h + below,
            });
        }
    }
    let button = c.px(size::SEGMENT_H);
    let delete = if e.can_delete { m.group + button } else { 0.0 };
    blocks.push(Block {
        part: Part::Tail,
        gap: m.gap,
        h: button + delete,
    });

    let target = target(e, &blocks);
    FormLayout {
        view,
        line: m.line,
        blocks,
        target,
    }
}

fn target(e: &EditorView, blocks: &[Block]) -> Option<(usize, usize)> {
    use EditorField::*;
    let selected = e.selected.filter(|_| !e.header);
    let wanted = |part: &Part| match (e.focus, part) {
        (Name | Colour | Root | DefaultShell | DefaultShellOther, Part::Project) => true,
        (SessionList, Part::Project) => selected.is_none(),
        (SessionList, Part::Card(i, _)) => selected == Some(*i),
        (AddSession, Part::Tail) => true,
        (f, Part::Card(i, rows)) => {
            selected == Some(*i) && rows.iter().any(|(row, ..)| row.holds(f))
        }
        _ => false,
    };
    let from = blocks.iter().position(|b| wanted(&b.part))?;
    let to = blocks.iter().rposition(|b| wanted(&b.part))?;
    Some((from, to))
}

// ----- drawing --------------------------------------------------------------------------------

fn inner_of(c: &Canvas<'_>, area: Rect) -> Rect {
    let pad = c.px(space::XL);
    rect(
        area.x + pad,
        area.y + pad,
        (area.w - 2.0 * pad).max(0.0),
        (area.h - 2.0 * pad).max(0.0),
    )
}

fn body_view(c: &Canvas<'_>, e: &EditorView, inner: Rect) -> Rect {
    let top = inner.y + header_h(c, e);
    let bottom = footer_top(c, e, inner) - c.px(space::M);
    rect(inner.x, top, inner.w, (bottom - top).max(0.0))
}

fn form_of<'a>(c: &Canvas<'_>, e: &'a EditorView) -> Form<'a> {
    Form {
        e,
        m: Metrics::new(c),
        anchor: Cell::new(None),
    }
}

/// How the body of a form drawn over `area` is laid out; `None` while the file loads.
pub(super) fn layout(
    c: &mut Canvas<'_>,
    e: &EditorView,
    area: Rect,
    dragging: bool,
) -> Option<FormLayout> {
    if e.loading.is_some() {
        return None;
    }
    let view = body_view(c, e, inner_of(c, area));
    let form = form_of(c, e);
    Some(blocks(c, &form, view, dragging))
}

/// Draws the form over `area`, from block `scroll` of its body. Returns where the select with the
/// open list is, for [`dropdown`], which goes on top of everything drawn after the form.
pub(super) fn draw(
    c: &mut Canvas<'_>,
    e: &EditorView,
    area: Rect,
    scroll: usize,
    drag: Option<TreeDrag>,
) -> Option<Rect> {
    ui::card(c, area);
    let inner = inner_of(c, area);
    let form = form_of(c, e);
    header(c, e, inner);
    let view = body_view(c, e, inner);
    if let Some(text) = &e.loading {
        c.text_centred(inner.x, inner.w, view.y + view.h / 2.0, text, text::META);
    } else {
        let layout = blocks(c, &form, view, drag.is_some());
        body(c, &form, &layout, layout.clamp(scroll), drag);
    }
    // After the body: its buttons win over a block that does not fit.
    footer(c, &form, inner);
    form.anchor.get()
}

fn body(c: &mut Canvas<'_>, f: &Form<'_>, l: &FormLayout, first: usize, drag: Option<TreeDrag>) {
    let view = l.view;
    let end = l.end(first);
    let mut y = view.y;
    if first > 0 {
        c.text_centred(view.x, view.w, y + l.line / 2.0, "▲ More", text::META);
        y += l.line;
    }
    let mut placed = Vec::with_capacity(end - first);
    for (i, b) in l.blocks.iter().enumerate().take(end).skip(first) {
        if i > first {
            y += b.gap;
        }
        placed.push((b, y));
        y += b.h;
    }
    if end < l.blocks.len() {
        let cy = (view.y + view.h - l.line / 2.0).max(y + l.line / 2.0);
        c.text_centred(view.x, view.w, cy, "▼ More", text::META);
    }

    let mut k = 0;
    while k < placed.len() {
        let (b, y) = placed[k];
        k += 1;
        match &b.part {
            Part::Project => project(c, f, view.x, y, view.w),
            Part::Sessions => sessions_title(c, f, view.x, y, view.w),
            Part::Tail => tail(c, f, view.x, y),
            Part::Card(i, _) => {
                let from = k - 1;
                while matches!(placed.get(k), Some((n, _)) if matches!(&n.part, Part::Card(j, _) if j == i))
                {
                    k += 1;
                }
                card(c, f, *i, &placed[from..k], view, drag);
            }
        }
    }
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

fn header_h(c: &Canvas<'_>, e: &EditorView) -> f32 {
    let line = c.px(size::FORM_LINE_H);
    let kept = if e.kept.is_empty() { 0.0 } else { line };
    c.px(size::CONTROL_H) + line + kept + c.px(space::M) + c.px(size::BORDER) + c.px(space::L)
}

/// The title and the name, the file's path and the note about kept keys, then a divider.
fn header(c: &mut Canvas<'_>, e: &EditorView, inner: Rect) {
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
}

/// The grid of the workspace's fields, its rows grown for their messages.
fn project_grid(c: &mut Canvas<'_>, f: &Form<'_>, x: f32, y: f32, w: f32) -> Grid {
    let mut grid = Grid::new(c, &f.m, x, y, w);
    for (i, field) in [(0, EditorField::Name), (3, EditorField::DefaultShellOther)] {
        let h = f.problem_h(c, field, grid.col_w);
        grid.grow(i, h);
    }
    grid
}

/// The workspace's own fields and the note about mixed systems.
fn project(c: &mut Canvas<'_>, f: &Form<'_>, x: f32, y: f32, w: f32) {
    let (e, m) = (f.e, f.m);
    let title = ui::group_title(c, x, y, w, "Project");
    let grid = project_grid(c, f, x, title.y + title.h + m.gap, w);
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
            CYAN,
            0.0,
        );
    }

    let (cx, cy) = grid.at(2);
    let r = f.labelled(c, cx, cy, grid.col_w, "Root folder");
    let browse = ui::text_button_width(c, BROWSE);
    let field = rect(r.x, r.y, (r.w - browse - c.px(space::S)).max(0.0), r.h);
    f.text(c, field, EditorField::Root, &p.root, ".", false);
    let b = ui::text_button(c, r.x + r.w - browse, r.y + r.h / 2.0, BROWSE, true, false);
    hit(c, b, EditorHit::Browse(EditorField::Root));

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

    if let Some(note) = &p.mixed {
        let top = grid.bottom(4);
        let block = rect(x, top, w, note_h(c, m, note, w));
        c.fill(block, ELEVATED, radius::CONTROL);
        let inner = (w - 2.0 * m.gap).max(0.0);
        ui::field_hint(c, x + m.gap, top + m.gap, inner, note);
    }
}

fn sessions_title(c: &mut Canvas<'_>, f: &Form<'_>, x: f32, y: f32, w: f32) {
    let title = ui::group_title(c, x, y, w, "Sessions");
    let note = ui::field_hint(c, x, title.y + title.h, w, SESSIONS_NOTE);
    if f.e.sessions.is_empty() {
        ui::field_hint(c, x, note.y + note.h + f.m.gap, w, NO_SESSIONS);
    }
}

fn tail(c: &mut Canvas<'_>, f: &Form<'_>, x: f32, y: f32) {
    let button = c.px(size::SEGMENT_H);
    let add = ui::text_button(
        c,
        x,
        y + button / 2.0,
        ADD_SESSION,
        true,
        f.focused(EditorField::AddSession),
    );
    hit(c, add, EditorHit::Field(EditorField::AddSession));
    if f.e.can_delete {
        let cy = y + button + f.m.group + button / 2.0;
        let b = ui::text_button(c, x, cy, DELETE, true, false);
        c.hit(b, Hit::Settings(SettingsHit::DeleteWorkspace));
    }
}

/// The card of session `i`: the blocks of it that are drawn, with their tops.
fn card(
    c: &mut Canvas<'_>,
    f: &Form<'_>,
    i: usize,
    placed: &[(&Block, f32)],
    view: Rect,
    drag: Option<TreeDrag>,
) {
    let (Some(s), Some(&(_, top)), Some(&(last, last_y))) =
        (f.e.sessions.get(i), placed.first(), placed.last())
    else {
        return;
    };
    let pad = f.m.gap;
    let (indent, w) = card_span(c, s.depth, view.w);
    let r = rect(view.x + indent, top, w, last_y + last.h - top);
    let selected = !f.e.header && f.e.selected == Some(i);
    if selected || drag.is_some_and(|d| d.session == i) {
        c.fill(r, ELEVATED, radius::CARD);
    } else {
        c.fill_bordered(r, OBSIDIAN, radius::CARD, NEBULA);
    }
    if selected && f.focused(EditorField::SessionList) {
        c.ring(r, CYAN, radius::CARD, size::BORDER);
    }
    // First: every control registered after it wins.
    hit(c, r, EditorHit::Session(i));

    let (x, inner) = (r.x + pad, (r.w - 2.0 * pad).max(0.0));
    for (b, y) in placed {
        let Part::Card(_, rows) = &b.part else {
            continue;
        };
        for (row, offset, h) in rows {
            let at = rect(x, y + offset, inner, *h);
            match (row, &f.e.detail) {
                (Row::Head, _) => card_head(c, f, i, s, selected, at),
                (row, Some(d)) => card_row(c, f, d, row, at),
                (_, None) => {}
            }
        }
    }

    let drop = match drag.and_then(|d| d.target) {
        Some((to, TreeZone::Into)) if to == i => TreeDrop::Into,
        Some((to, TreeZone::Before)) if to == i => TreeDrop::Before,
        Some((to, TreeZone::After)) if to == i => TreeDrop::After,
        _ => TreeDrop::None,
    };
    ui::drop_mark(c, r, r.x, drop);
}

fn card_head(
    c: &mut Canvas<'_>,
    f: &Form<'_>,
    i: usize,
    s: &SessionItem,
    selected: bool,
    at: Rect,
) {
    let m = f.m;
    let h = head(c, at.w);
    let cy = at.y + m.field_h / 2.0;
    let handle = rect(at.x, at.y, c.px(size::TREE_HANDLE_W), m.field_h);
    ui::grip(c, handle, DIM);
    c.hit(handle, Hit::Settings(SettingsHit::TreeHandle(i)));
    let dot = if s.running { Dot::Shell } else { Dot::Ended };
    let mark = c.px(size::STATUS_MARK);
    ui::status_mark(c, handle.x + handle.w + mark / 2.0, cy, dot);
    let name_w = if h.two_rows {
        at.w - h.name_x
    } else {
        h.shell.0 - m.gap - h.name_x
    };
    let ink = if s.error {
        text::BODY.color(FAILED)
    } else {
        text::BODY
    };
    c.text(at.x + h.name_x, cy, &s.name, ink, Some(name_w.max(0.0)));

    let y = if h.two_rows {
        at.y + m.field_h + m.tight
    } else {
        at.y
    };
    let focused = |field| selected && f.focused(field);

    let shell = rect(at.x + h.shell.0, y, h.shell.1, m.field_h);
    // The expanded card types an "Other…" program in its own field; a collapsed one names it.
    let value = match &s.shell.other {
        Some(typed) if !selected => typed,
        _ => &s.shell.label,
    };
    ui::select(
        c,
        shell,
        value,
        focused(EditorField::SessionShell),
        s.shell.error,
    );
    hit(
        c,
        shell,
        EditorHit::SessionField(i, EditorField::SessionShell),
    );
    if f.e.dropdown.is_some() && focused(EditorField::SessionShell) {
        let w = shell.w.max(c.px(size::SESSION_SHELL_LIST_W));
        f.anchor.set(Some(rect(shell.x, shell.y, w, shell.h)));
    }

    let folder = rect(at.x + h.folder.0, y, h.folder.1, m.field_h);
    let on = focused(EditorField::SessionFolder);
    ui::text_field_at(
        c,
        folder,
        &s.folder,
        &s.folder_hint,
        on,
        false,
        on.then_some(f.e.caret),
    );
    hit(
        c,
        folder,
        EditorHit::SessionField(i, EditorField::SessionFolder),
    );
    let b = ui::text_button(
        c,
        at.x + h.browse_x,
        y + m.field_h / 2.0,
        BROWSE,
        true,
        false,
    );
    hit(c, b, EditorHit::SessionBrowse(i));

    let room = (at.w - handle.w).max(0.0);
    let ink = if s.opens.bad { FAILED } else { DIM };
    let top = y + m.field_h + m.tight;
    for (n, l) in opens_lines(c, s, room).iter().enumerate() {
        let cy = top + (n as f32 + 0.5) * m.line;
        c.text(at.x + handle.w, cy, l, text::DATA.color(ink), Some(room));
    }
}

/// A row of the expanded card under its head.
fn card_row(c: &mut Canvas<'_>, f: &Form<'_>, d: &SessionForm, row: &Row, at: Rect) {
    let m = f.m;
    match row {
        Row::Head => {}
        Row::Fields(cells) => {
            let cols = pair_cols(c, at.w);
            let col_w = ((at.w - (cols - 1) as f32 * m.wide_gap) / cols as f32).max(0.0);
            for (k, field) in cells.iter().enumerate() {
                let x = at.x + k as f32 * (col_w + m.wide_gap);
                session_cell(c, f, d, *field, x, at.y, col_w);
            }
        }
        Row::Command => {
            let command = d.command.as_deref().unwrap_or_default();
            let r = f.labelled(c, at.x, at.y, at.w, "Command");
            f.text(
                c,
                r,
                EditorField::SessionCommand,
                command,
                "program \"argument with spaces\"",
                d.command_error,
            );
            f.problem_under(c, r, at.w, &[EditorField::SessionCommand]);
        }
        Row::EnvLabel => {
            ui::field_label(c, at.x, at.y, "Environment");
            let problem =
                f.e.problem
                    .as_ref()
                    .filter(|p| matches!(p.field, EditorField::EnvKey(_)));
            if let Some(p) = problem {
                c.text_right(
                    at.x + at.w,
                    at.y + m.line / 2.0,
                    &p.text,
                    text::META.color(FAILED),
                );
            }
        }
        Row::EnvVar(i) => env_row(c, f, d, *i, at),
        Row::AddVariable => {
            let add = ui::text_button(
                c,
                at.x,
                at.y + at.h / 2.0,
                "+ Add variable",
                true,
                f.focused(EditorField::AddVariable),
            );
            hit(c, add, EditorHit::Field(EditorField::AddVariable));
        }
        Row::Actions => {
            let buttons = [
                ("Remove session", EditorField::RemoveSession, true),
                ("↑", EditorField::MoveUp, d.can_move_up),
                ("↓", EditorField::MoveDown, d.can_move_down),
            ];
            let mut bx = at.x;
            for (label, field, enabled) in buttons {
                let cy = at.y + at.h / 2.0;
                let r = ui::text_button(c, bx, cy, label, enabled, f.focused(field));
                if enabled {
                    hit(c, r, EditorHit::Field(field));
                }
                bx = r.x + r.w + c.px(space::S);
            }
        }
    }
}

fn session_cell(
    c: &mut Canvas<'_>,
    f: &Form<'_>,
    d: &SessionForm,
    field: EditorField,
    x: f32,
    y: f32,
    w: f32,
) {
    use EditorField::*;
    match field {
        SessionName => {
            let r = f.labelled(c, x, y, w, "Name");
            f.text(c, r, field, &d.name, "name", d.name_error);
            f.problem_under(c, r, w, &[field]);
        }
        SessionParent => {
            let r = f.labelled(c, x, y, w, "Parent");
            f.select(c, r, field, &d.parent.label, d.parent.error);
            f.problem_under(c, r, w, &[field]);
        }
        SessionShellOther => {
            let r = f.labelled(c, x, y, w, "Other shell");
            let typed = d.shell.other.as_deref().unwrap_or_default();
            f.text(c, r, field, typed, "program", d.shell.error);
            f.problem_under(c, r, w, &[field]);
        }
        SessionRuns => {
            let r = f.labelled(c, x, y, w, "Runs");
            f.select(c, r, field, &d.runs, false);
        }
        SessionAgent => {
            if let Some(agent) = &d.agent {
                let r = f.labelled(c, x, y, w, "Agent");
                f.choice(c, r, agent, SessionAgent, SessionAgentOther);
                f.problem_under(c, r, w, &[SessionAgentOther]);
            }
        }
        _ => {}
    }
}

fn env_row(c: &mut Canvas<'_>, f: &Form<'_>, d: &SessionForm, i: usize, r: Rect) {
    let Some((key, value)) = d.env.get(i) else {
        return;
    };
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

/// The height of the note's line, taller when it carries a button.
fn footer_note_h(c: &Canvas<'_>, e: &EditorView) -> f32 {
    if e.note.is_empty() {
        0.0
    } else if e.restart_selected {
        c.px(size::SEGMENT_H)
    } else {
        c.px(size::FORM_LINE_H)
    }
}

fn footer_top(c: &Canvas<'_>, e: &EditorView, inner: Rect) -> f32 {
    inner.y + inner.h - c.px(size::CONTROL_H) - footer_note_h(c, e) - c.px(space::L)
}

/// The status line, the note about running sessions and the buttons.
fn footer(c: &mut Canvas<'_>, f: &Form<'_>, inner: Rect) {
    let (e, m) = (f.e, f.m);
    let control = c.px(size::CONTROL_H);
    let note_h = footer_note_h(c, e);
    let top = footer_top(c, e, inner);
    let rule = c.px(size::BORDER);
    c.fill(rect(inner.x, top, inner.w, rule), NEBULA, 0.0);
    if !e.note.is_empty() {
        let cy = top + rule + m.tight + note_h / 2.0;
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
}

#[cfg(test)]
mod tests {
    use menel_ipc::msg::ProjectColor;
    use menel_render::{FontRole, FontWeight};

    use super::*;
    use crate::view::theme::{DROP_FILL, VOID};
    use crate::view::vm::{FieldProblem, OpensIn, ProjectForm, SessionItem, StatusLine};

    /// Room for every block of the sample, so that nothing is scrolled away.
    const TALL: f32 = 1600.0;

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
                mixed: None,
            },
            sessions: vec![
                SessionItem {
                    name: "agent".into(),
                    depth: 0,
                    running: true,
                    error: false,
                    shell: ChoiceView {
                        label: "Default".into(),
                        other: None,
                        error: false,
                    },
                    folder: String::new(),
                    folder_hint: "root".into(),
                    opens: OpensIn {
                        text: "Opens in /home/dev/echo".into(),
                        bad: false,
                    },
                },
                SessionItem {
                    name: "api".into(),
                    depth: 1,
                    running: false,
                    error: false,
                    shell: ChoiceView {
                        label: "Default".into(),
                        other: None,
                        error: false,
                    },
                    folder: String::new(),
                    folder_hint: "root".into(),
                    opens: OpensIn {
                        text: "Opens in /home/dev/echo".into(),
                        bad: false,
                    },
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
        draw(&mut c, e, rect(0.0, 0.0, w, TALL), 0, None);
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
            EditorHit::SessionField(1, EditorField::SessionShell),
            EditorHit::SessionField(1, EditorField::SessionFolder),
            EditorHit::SessionBrowse(1),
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
        assert!(d.hits.contains(&f(EditorField::Name)), "always on the form");
        assert!(d.hits.contains(&f(EditorField::AddSession)));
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
    fn every_environment_row_is_drawn() {
        let mut e = sample();
        if let Some(d) = e.detail.as_mut() {
            d.env = (0..12).map(|i| (format!("K{i}"), "v".into())).collect();
        }
        let d = drawn(&e);
        for i in [0, 11] {
            assert!(d.hits.contains(&f(EditorField::EnvValue(i))), "{i}");
        }
        assert!(!d.texts.iter().any(|t| t.ends_with(" More")));
    }

    #[test]
    fn a_wide_form_pairs_its_fields_and_a_narrow_one_stacks_them() {
        let top = |w: f32, field| {
            let mut m = measure;
            let mut c = Canvas::new(1.0, VOID, &mut m);
            draw(&mut c, &sample(), rect(0.0, 0.0, w, TALL), 0, None);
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
            draw(&mut c, &e, rect(0.0, 0.0, 760.0, TALL), 0, None);
            let at = |field| {
                c.hits
                    .iter()
                    .find(|h| h.hit == Hit::Editor(f(field)))
                    .map(|h| h.rect)
                    .unwrap()
            };
            let (name, shell) = (at(EditorField::SessionName), at(EditorField::SessionRuns));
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
    fn an_environment_problem_is_named_beside_its_label() {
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

    /// Every hit of the form with its rectangle, drawn `w` by `h` from block `scroll`.
    fn regions(e: &EditorView, w: f32, h: f32, scroll: usize) -> Vec<(Hit, Rect)> {
        let mut m = measure;
        let mut c = Canvas::new(1.0, VOID, &mut m);
        draw(&mut c, e, rect(0.0, 0.0, w, h), scroll, None);
        c.hits.into_iter().map(|h| (h.hit, h.rect)).collect()
    }

    fn find(hits: &[(Hit, Rect)], h: EditorHit) -> Option<Rect> {
        hits.iter()
            .find(|(hit, _)| *hit == Hit::Editor(h))
            .map(|(_, r)| *r)
    }

    fn laid_out(e: &EditorView, w: f32, h: f32) -> FormLayout {
        let mut m = measure;
        let mut c = Canvas::new(1.0, VOID, &mut m);
        layout(&mut c, e, rect(0.0, 0.0, w, h), false).unwrap()
    }

    fn many(n: usize) -> EditorView {
        let mut e = sample();
        let item = e.sessions[0].clone();
        e.sessions = (0..n)
            .map(|i| SessionItem {
                name: format!("s{i}"),
                ..item.clone()
            })
            .collect();
        e
    }

    fn overlap(a: Rect, b: Rect) -> bool {
        a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
    }

    #[test]
    fn every_session_has_a_card_with_its_controls_and_only_the_selected_one_more() {
        let e = sample();
        let hits = regions(&e, 560.0, TALL, 0);
        for i in 0..2 {
            for h in [
                EditorHit::Session(i),
                EditorHit::SessionField(i, EditorField::SessionShell),
                EditorHit::SessionField(i, EditorField::SessionFolder),
                EditorHit::SessionBrowse(i),
            ] {
                assert!(find(&hits, h).is_some(), "{h:?}");
            }
            let handle = Hit::Settings(SettingsHit::TreeHandle(i));
            assert!(hits.iter().any(|(h, _)| *h == handle));
        }
        let (plain, open) = (
            find(&hits, EditorHit::Session(0)).unwrap(),
            find(&hits, EditorHit::Session(1)).unwrap(),
        );
        let name = find(&hits, f(EditorField::SessionName)).unwrap();
        assert!(overlap(open, name) && !overlap(plain, name));
        assert!(open.h > plain.h);
        assert_eq!(open.x - plain.x, size::TREE_INDENT, "the child is indented");
    }

    #[test]
    fn a_card_hit_is_registered_before_its_controls() {
        let hits = regions(&sample(), 560.0, TALL, 0);
        let at = |h: EditorHit| hits.iter().position(|(x, _)| *x == Hit::Editor(h)).unwrap();
        assert!(at(EditorHit::Session(0)) < at(EditorHit::SessionBrowse(0)));
        let handle = hits
            .iter()
            .position(|(h, _)| *h == Hit::Settings(SettingsHit::TreeHandle(0)))
            .unwrap();
        assert!(at(EditorHit::Session(0)) < handle);
    }

    #[test]
    fn a_shell_that_cannot_start_in_the_folder_is_said_in_red() {
        let mut e = sample();
        e.sessions[0].opens = OpensIn {
            text: "Command Prompt cannot start in a WSL folder.".into(),
            bad: true,
        };
        let mut m = measure;
        let mut c = Canvas::new(1.0, VOID, &mut m);
        draw(&mut c, &e, rect(0.0, 0.0, 560.0, TALL), 0, None);
        let colour = |start: &str| {
            c.frame
                .texts
                .iter()
                .find(|t| t.text.starts_with(start))
                .map(|t| t.color)
        };
        assert_eq!(colour("Command Prompt cannot"), Some(FAILED));
        assert_eq!(colour("Opens in"), Some(DIM));
    }

    #[test]
    fn browse_buttons_do_not_cover_their_text_fields() {
        for w in [340.0, 460.0, 760.0] {
            let hits = regions(&sample(), w, TALL, 0);
            for (field, browse) in [
                (f(EditorField::Root), EditorHit::Browse(EditorField::Root)),
                (
                    EditorHit::SessionField(1, EditorField::SessionFolder),
                    EditorHit::SessionBrowse(1),
                ),
            ] {
                let (a, b) = (find(&hits, field).unwrap(), find(&hits, browse).unwrap());
                assert!(a.w > 0.0 && !overlap(a, b), "{w}: {field:?}");
                assert!(b.x + b.w <= w, "{w}: inside the form");
            }
        }
    }

    #[test]
    fn a_narrow_card_puts_the_shell_and_folder_on_a_second_row() {
        let rows = |w| {
            let hits = regions(&sample(), w, TALL, 0);
            let handle = hits
                .iter()
                .find(|(h, _)| *h == Hit::Settings(SettingsHit::TreeHandle(0)))
                .map(|(_, r)| r.y)
                .unwrap();
            let shell = EditorHit::SessionField(0, EditorField::SessionShell);
            find(&hits, shell).unwrap().y > handle
        };
        assert!(!rows(560.0));
        assert!(rows(340.0));
        let hits = regions(&sample(), 340.0, TALL, 0);
        for (hit, r) in &hits {
            assert!(r.x >= 0.0 && r.x + r.w <= 340.0, "{hit:?}");
        }
    }

    #[test]
    fn scrolling_keeps_the_footer_free_and_reaches_the_last_button() {
        let mut e = many(12);
        e.can_delete = true;
        let delete = Hit::Settings(SettingsHit::DeleteWorkspace);
        for h in [420.0, 600.0, 800.0] {
            let l = laid_out(&e, 560.0, h);
            let mut reached = false;
            for scroll in 0..=l.clamp(usize::MAX) {
                let hits = regions(&e, 560.0, h, scroll);
                let footer = find(&hits, EditorHit::Save).unwrap().y;
                for (hit, r) in &hits {
                    let in_footer =
                        matches!(hit, Hit::Editor(EditorHit::Save | EditorHit::SaveAndStart));
                    // The project block alone may be taller than a very short view.
                    assert!(
                        in_footer || scroll == 0 || r.y + r.h <= footer,
                        "{h} {scroll}: {hit:?}"
                    );
                }
                reached = hits.iter().any(|(x, _)| *x == delete);
            }
            assert!(reached, "{h}: the last offset shows the last button");
        }
    }

    #[test]
    fn a_cut_body_says_on_which_side_there_is_more() {
        let e = many(12);
        let more = |scroll| {
            let mut m = measure;
            let mut c = Canvas::new(1.0, VOID, &mut m);
            draw(&mut c, &e, rect(0.0, 0.0, 560.0, 600.0), scroll, None);
            c.frame
                .texts
                .into_iter()
                .map(|t| t.text)
                .filter(|t| t.ends_with(" More"))
                .collect::<Vec<_>>()
        };
        assert_eq!(more(0), ["▼ More"]);
        assert_eq!(more(3), ["▲ More", "▼ More"]);
        assert_eq!(more(usize::MAX), ["▲ More"]);
    }

    #[test]
    fn a_selected_card_taller_than_the_view_scrolls_by_its_rows() {
        let mut e = sample();
        if let Some(d) = e.detail.as_mut() {
            d.env = (0..30).map(|i| (format!("K{i}"), "v".into())).collect();
        }
        for field in [
            EditorField::SessionName,
            EditorField::EnvValue(29),
            EditorField::RemoveSession,
            EditorField::EnvKey(0),
        ] {
            e.focus = field;
            let scroll = laid_out(&e, 560.0, 500.0).reveal(0);
            let hits = regions(&e, 560.0, 500.0, scroll);
            assert!(find(&hits, f(field)).is_some(), "{field:?}");
            assert!(find(&hits, EditorHit::Session(1)).is_some());
        }
    }

    #[test]
    fn while_dragging_no_card_is_expanded_and_the_target_is_marked() {
        let drag = TreeDrag {
            session: 1,
            target: Some((0, TreeZone::Into)),
        };
        let mut m = measure;
        let mut c = Canvas::new(1.0, VOID, &mut m);
        draw(
            &mut c,
            &sample(),
            rect(0.0, 0.0, 560.0, TALL),
            0,
            Some(drag),
        );
        let name = Hit::Editor(f(EditorField::SessionName));
        assert!(!c.hits.iter().any(|h| h.hit == name));
        let target = c
            .hits
            .iter()
            .find(|h| h.hit == Hit::Editor(EditorHit::Session(0)))
            .unwrap()
            .rect;
        assert!(
            c.frame
                .rects
                .iter()
                .any(|r| r.color == DROP_FILL && r.rect == target)
        );
    }

    #[test]
    fn a_mixed_workspace_says_so_under_the_project_fields() {
        let mut e = sample();
        e.project.mixed = Some("This workspace mixes systems.".into());
        assert!(
            drawn(&e)
                .texts
                .iter()
                .any(|t| t.starts_with("This workspace"))
        );
    }

    #[test]
    fn a_workspace_without_sessions_says_so_and_offers_to_add_one() {
        let mut e = sample();
        e.sessions.clear();
        e.header = true;
        e.selected = None;
        e.detail = None;
        let d = drawn(&e);
        assert!(d.texts.iter().any(|t| t.starts_with("No sessions yet")));
        assert!(d.hits.contains(&f(EditorField::AddSession)));
    }
}
