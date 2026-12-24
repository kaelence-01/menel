//! Left sidebar: project blocks with their tabs and sub-agents (ADR-0012).

use std::borrow::Cow;

use menel_render::{Icon, Rect};

use super::canvas::{Canvas, rect};
use super::theme::{
    CYAN, NEBULA_2, OBSIDIAN, SILVER, WAITING, format_mem, project_color, project_tint, radius,
    size, space, status_color, text,
};
use super::ui::{self, ButtonKind, Glyph};
use super::update;
use super::vm::{Dot, Hit, HostStatus, ProjectView, SessionRow, ViewModel, monogram};

const COMMAND_HINT: &str = "Ctrl+Shift+P";

/// Status marks a collapsed block shows before it folds the rest into `+N`.
const COLLAPSED_MARKS: usize = 8;

/// One project block of the sidebar and the rows of `vm.sessions` it covers.
struct Block<'a> {
    project: Cow<'a, ProjectView>,
    rows: &'a [SessionRow],
    /// Index of `rows[0]` in `vm.sessions`.
    first: usize,
}

/// The blocks in the order of `vm.sessions`, which keeps a project's rows together. A block
/// without a `ProjectView` in `vm.projects` is drawn as an expanded, uncoloured one.
fn blocks(vm: &ViewModel) -> Vec<Block<'_>> {
    let mut out = Vec::new();
    let mut first = 0;
    while first < vm.sessions.len() {
        let group = vm.sessions[first].group.as_str();
        let len = vm.sessions[first..]
            .iter()
            .take_while(|s| s.group == group)
            .count();
        let rows = &vm.sessions[first..first + len];
        let project = match vm.projects.iter().find(|p| p.name == group) {
            Some(p) => Cow::Borrowed(p),
            None => Cow::Owned(ProjectView {
                name: group.to_owned(),
                monogram: monogram(group),
                color: None,
                collapsed: false,
                tabs: len,
                summary: Vec::new(),
                active: rows.iter().any(|s| s.focused),
                branch: None,
                branch_session: None,
                declared: false,
            }),
        };
        out.push(Block {
            project,
            rows,
            first,
        });
        first += len;
    }
    out
}

/// Vertical sizes of a block, in physical px.
#[derive(Clone, Copy)]
struct Metrics {
    head: f32,
    summary: f32,
    row: f32,
    pad: f32,
    gap: f32,
}

impl Metrics {
    fn new(c: &Canvas<'_>) -> Self {
        Self {
            head: c.px(size::SECTION_H),
            summary: c.px(size::SUMMARY_H),
            row: c.px(size::ROW_H),
            pad: c.px(space::XS),
            gap: c.px(space::M),
        }
    }

    /// Height of a block without its rows.
    fn fixed(&self, b: &Block<'_>) -> f32 {
        let summary = if has_summary_line(&b.project) {
            self.summary
        } else {
            0.0
        };
        self.head + summary + self.pad
    }
}

/// An open block has a line under its header when it has statuses or a branch to show.
fn has_summary_line(p: &ProjectView) -> bool {
    !p.collapsed && (!p.summary.is_empty() || p.branch.is_some())
}

/// A block that fits, with the rows of `vm.sessions` it draws (`from..to`; empty when collapsed).
struct Placed {
    block: usize,
    from: usize,
    to: usize,
}

struct Plan {
    placed: Vec<Placed>,
    /// Rows of expanded blocks before `start`.
    above: usize,
    /// Rows of expanded blocks that do not fit under the last placed block.
    below: usize,
}

/// Lays blocks out from session `start` down to `limit`, top at `y`.
///
/// Rows of collapsed blocks are never counted in `above` or `below`: they are not drawn on
/// purpose, only the rows that do not fit are "more". A block is drawn only when its header,
/// summary and first row fit; the others stop the walk. Only the block that holds `start` can
/// begin mid-way, and it keeps its header.
fn plan(blocks: &[Block<'_>], start: usize, mut y: f32, limit: f32, m: Metrics) -> Plan {
    let mut out = Plan {
        placed: Vec::new(),
        above: 0,
        below: 0,
    };
    let mut full = false;
    for (i, b) in blocks.iter().enumerate() {
        let end = b.first + b.rows.len();
        let expanded = !b.project.collapsed;
        if end <= start {
            if expanded {
                out.above += b.rows.len();
            }
            continue;
        }
        let from = b.first.max(start);
        if expanded {
            out.above += from - b.first;
        }
        if full {
            if expanded {
                out.below += end - from;
            }
            continue;
        }
        if !expanded {
            if y + m.head + m.pad > limit {
                full = true;
                continue;
            }
            out.placed.push(Placed {
                block: i,
                from,
                to: from,
            });
            y += m.head + m.pad + m.gap;
            continue;
        }
        let top = y + m.fixed(b);
        let mut n = 0;
        while from + n < end && top + (n + 1) as f32 * m.row <= limit {
            n += 1;
        }
        if n == 0 {
            full = true;
            out.below += end - from;
            continue;
        }
        out.placed.push(Placed {
            block: i,
            from,
            to: from + n,
        });
        out.below += end - from - n;
        full = from + n < end;
        y = top + n as f32 * m.row + m.gap;
    }
    out
}

/// Draws the sidebar card into `area` (physical px).
/// Draws the sidebar straight on the window background, with no card (ADR-0019 §3).
/// Draws the sidebar card area. With `brand` the band with the lockup tops it; without, the
/// integrated title bar carries the brand (`brand_band`) and the list starts at `area.y`.
pub(crate) fn draw(
    c: &mut Canvas<'_>,
    vm: &ViewModel,
    area: Rect,
    brand: bool,
    compact: bool,
) -> Option<Rect> {
    let below = if brand {
        let band = rect(area.x, area.y, area.w, c.px(size::BRAND_H).min(area.h));
        brand_band(c, vm, band, compact);
        rect(area.x, band.y + band.h, area.w, (area.h - band.h).max(0.0))
    } else {
        area
    };
    let inset = c.px(space::XS);
    let (foot_top, chip) = foot(c, vm, area, compact);
    let bottom = foot_top - inset;

    if compact {
        let band = rect(below.x, below.y, below.w, c.px(size::SECTION_H));
        let toggle = ui::glyph_button(
            c,
            band.x + (band.w + c.px(size::SYMBOL)) / 2.0,
            band.y + band.h / 2.0,
            Glyph::SidebarLeft,
            false,
        );
        c.hit(toggle, Hit::ToggleSidebar);
        rail(c, vm, area, band.y + band.h + inset, bottom);
        return chip;
    }

    let band = ui::section_heading(c, below, "Projects");
    let right = band.x + band.w - c.px(space::L);
    let arrow = vm.wsl.offered.then(|| {
        let r = ui::icon_button(c, right, band.y + band.h / 2.0, "▾");
        c.hit(r, Hit::NewSessionDistro);
        r
    });
    let new = ui::button(
        c,
        arrow.map_or(right, |r| r.x - c.px(space::XS)),
        band.y + (band.h - c.px(size::CONTROL_H)) / 2.0,
        "+ New",
        ButtonKind::Secondary,
    );
    c.hit(new, Hit::NewSession);
    let toggle = ui::glyph_button(
        c,
        new.x - c.px(space::S),
        band.y + band.h / 2.0,
        Glyph::SidebarLeft,
        true,
    );
    c.hit(toggle, Hit::ToggleSidebar);

    let pad = c.px(space::L);
    let more_h = c.px(space::XL);
    let m = Metrics::new(c);
    let list_x = area.x + inset;
    let list_w = area.w - 2.0 * inset;
    let mut y = band.y + band.h + inset;

    let all = blocks(vm);
    let start = vm.sidebar_scroll.min(vm.sessions.len().saturating_sub(1));
    let mut limit = bottom;
    let mut layout = plan(&all, start, y, limit, m);
    if layout.above > 0 {
        let t = format!("▲ {} more", layout.above);
        c.text(
            area.x + pad,
            y + more_h / 2.0,
            &t,
            text::META,
            Some(area.w - 2.0 * pad),
        );
        y += more_h;
        layout = plan(&all, start, y, limit, m);
    }
    if layout.below > 0 {
        // Reserve the space of the "more" line and fit again.
        limit = bottom - more_h;
        layout = plan(&all, start, y, limit, m);
    }
    for placed in &layout.placed {
        let b = &all[placed.block];
        let rows = &vm.sessions[placed.from..placed.to];
        let h = m.fixed(b) + rows.len() as f32 * m.row;
        block(c, b, rows, rect(list_x, y, list_w, h), m);
        y += h + m.gap;
    }
    if layout.below > 0 {
        let t = format!("▼ {} more", layout.below);
        c.text(
            area.x + pad,
            limit + more_h / 2.0,
            &t,
            text::META,
            Some(area.w - 2.0 * pad),
        );
    }
    // Last, so its rows win the clicks over the session list under them.
    if let Some(menu) = &vm.wsl.menu {
        let anchor = rect(area.x + pad, new.y, (area.w - 2.0 * pad).max(0.0), new.h);
        for (i, r) in ui::dropdown(c, anchor, menu, area) {
            c.hit(r, Hit::Distro(i));
        }
    }
    chip
}

/// The foot of the sidebar (ADR-0021): *Run a command* and under it the host status with the
/// update chip. Returns its top edge and the chip.
fn foot(c: &mut Canvas<'_>, vm: &ViewModel, area: Rect, compact: bool) -> (f32, Option<Rect>) {
    let (m, xs, s) = (c.px(space::M), c.px(space::XS), c.px(space::S));
    let (button_h, line_h) = (c.px(size::CONTROL_H), c.px(size::SUMMARY_H));
    let top = area.y + area.h - (m + button_h + xs + line_h + s);
    let button = rect(area.x + m, top + m, area.w - 2.0 * m, button_h);
    let cy = button.y + button.h / 2.0;
    c.fill(button, OBSIDIAN, radius::CONTROL);
    c.hit(button, Hit::OpenPalette);
    let line_cy = button.y + button.h + xs + line_h / 2.0;
    let mark = c.px(size::STATUS_MARK);
    let dot = match &vm.host {
        HostStatus::Connected => Dot::Done,
        HostStatus::Connecting => Dot::Waiting,
        HostStatus::Disconnected(_) => Dot::Failed,
    };
    if compact {
        c.text_centred(button.x, button.w, cy, "›", text::DATA.color(CYAN));
        ui::status_mark(c, area.x + area.w / 2.0, line_cy, dot);
        return (top, None);
    }

    let pad = c.px(space::L);
    let prompt = c.text(
        button.x + pad,
        cy,
        "›",
        text::DATA.color(CYAN),
        Some(button.w),
    );
    let label_x = button.x + pad + prompt + c.px(space::S);
    let keys_w = c.width(COMMAND_HINT, text::DATA) + 2.0 * s;
    let keys_x = button.x + button.w - pad - keys_w;
    c.text(
        label_x,
        cy,
        "Run a command…",
        text::META,
        Some((keys_x - label_x - s).max(0.0)),
    );
    ui::kbd(c, keys_x, cy, COMMAND_HINT);

    let right = area.x + area.w - m;
    let chip = update::chip(c, &vm.update, right, line_cy);
    let room_right = chip.map_or(right, |r| r.x - c.px(space::M));
    let message = match &vm.host {
        HostStatus::Connected => "host connected".to_string(),
        HostStatus::Connecting => "connecting…".to_string(),
        HostStatus::Disconnected(why) => format!("host offline: {why}"),
    };
    let x = area.x + pad;
    ui::status_mark(c, x + mark / 2.0, line_cy, dot);
    let tx = x + mark + s;
    c.text(
        tx,
        line_cy,
        &message,
        text::META,
        Some((room_right - tx).max(0.0)),
    );
    (top, chip)
}

/// The compact rail: per project its monogram, with the status marks of its sessions under it.
/// A click focuses the project's focused (or first) session.
fn rail(c: &mut Canvas<'_>, vm: &ViewModel, area: Rect, top: f32, bottom: f32) {
    let (inset, gap) = (c.px(space::XS), c.px(space::M));
    let tile_h = c.px(size::ROW_H);
    let (mark, step) = (
        c.px(size::STATUS_MARK),
        c.px(size::STATUS_MARK) + c.px(space::XS),
    );
    let sym = c.px(size::SYMBOL);
    let mut y = top;
    for b in blocks(vm) {
        if y + tile_h > bottom {
            break;
        }
        let tile = rect(area.x + inset, y, area.w - 2.0 * inset, tile_h);
        if b.project.active {
            c.fill(tile, OBSIDIAN, radius::CARD);
        }
        let mono = if b.project.monogram.is_empty() {
            "S"
        } else {
            b.project.monogram.as_str()
        };
        let color = b.project.color.map(project_color);
        let mono_y = y + c.px(space::XS) + sym / 2.0;
        ui::monogram(
            c,
            tile.x + (tile.w - sym) / 2.0,
            mono_y,
            size::SYMBOL,
            mono,
            color,
        );
        let shown = b.rows.len().min(4);
        let marks_w = shown as f32 * step - c.px(space::XS);
        let mut mx = tile.x + (tile.w - marks_w) / 2.0 + mark / 2.0;
        let marks_y = y + c.px(space::XS) + sym + c.px(space::S) + mark / 2.0;
        for s in &b.rows[..shown] {
            ui::status_mark(c, mx, marks_y, s.dot);
            mx += step;
        }
        if let Some(s) = b.rows.iter().find(|s| s.focused).or(b.rows.first()) {
            c.hit(tile, Hit::Session(s.id));
        }
        y += tile_h + gap;
    }
}

/// One project block in `r`: header, summary and the rows in `rows` (the ones that fit). It has
/// no frame; the block of the focused tab is an OBSIDIAN surface.
fn block(c: &mut Canvas<'_>, b: &Block<'_>, rows: &[SessionRow], r: Rect, m: Metrics) {
    let p = &b.project;
    if p.active {
        c.fill(r, OBSIDIAN, radius::CARD);
    }
    let color = p.color.map(project_color);
    if let Some(color) = color {
        let corner = c.px(radius::CARD);
        c.fill(
            rect(
                r.x,
                r.y + corner,
                c.px(size::ACCENT_BAR),
                (r.h - 2.0 * corner).max(0.0),
            ),
            color,
            0.0,
        );
    }
    block_header(c, b, rect(r.x, r.y, r.w, m.head));
    if p.collapsed {
        return;
    }
    let mut y = r.y + m.head;
    if has_summary_line(p) {
        summary(c, p, rect(r.x, y, r.w, m.summary));
        y += m.summary;
    }
    let inset = c.px(space::XS);
    let step = c.px(space::L);
    let guide = color.map_or(NEBULA_2, project_tint);
    let line = c.px(size::BORDER);
    for s in rows {
        let indent = f32::from(s.depth) * step;
        let row_r = rect(r.x + inset + indent, y, r.w - 2.0 * inset - indent, m.row);
        // One guide per level, centred in that level's indent, so a child hangs under its parent.
        for level in 0..s.depth {
            let gx = r.x + inset + f32::from(level) * step + step / 2.0;
            c.fill(rect(gx, y, line, m.row), guide, 0.0);
        }
        row(c, s, row_r);
        y += m.row;
    }
}

/// Chevron, monogram, name with its tab count (or the tab marks when collapsed), the `⋯` of a
/// declared project and the `+`.
fn block_header(c: &mut Canvas<'_>, b: &Block<'_>, band: Rect) {
    let p = &b.project;
    let grouped = !p.name.is_empty();
    let cy = band.y + band.h / 2.0;
    let gap = c.px(space::S);
    let mut x = band.x + c.px(space::L);
    let right = band.x + band.w - c.px(space::S);

    let plus = grouped.then(|| ui::icon_button(c, right, cy, "+"));
    let more = (grouped && p.declared)
        .then(|| ui::icon_button(c, plus.map_or(right, |r| r.x - gap), cy, "⋯"));
    let edge = more.or(plus).map_or(right, |r| r.x - gap);

    let chevron = if p.collapsed { "▸" } else { "▾" };
    c.text(x, cy, chevron, text::META, None);
    x += c.px(space::XL);
    if !p.monogram.is_empty() {
        let color = p.color.map(project_color);
        x += ui::monogram(c, x, cy, size::SYMBOL, &p.monogram, color).w + c.px(space::M);
    }

    let title = if grouped { p.name.as_str() } else { "Sessions" };
    let mark = c.px(size::STATUS_MARK);
    let mark_step = mark + c.px(space::XS);
    let shown = b.rows.len().min(COLLAPSED_MARKS);
    let extra = (b.rows.len() > shown).then(|| format!("+{}", b.rows.len() - shown));
    let tail = if p.collapsed {
        let more = extra
            .as_deref()
            .map_or(0.0, |t| gap + c.width(t, text::META));
        shown as f32 * mark_step + more
    } else {
        c.width(&tabs_label(b.rows.len()), text::META)
    };
    let name_max = (edge - x - gap - tail).max(0.0);
    let name_w = c.text(x, cy, title, text::LABEL, Some(name_max));
    let mut tx = x + name_w + gap;
    if p.collapsed {
        for s in &b.rows[..shown] {
            ui::status_mark(c, tx + mark / 2.0, cy, s.dot);
            tx += mark_step;
        }
        if let Some(t) = &extra {
            c.text(tx, cy, t, text::META, None);
        }
    } else if tx + tail <= edge {
        c.text(tx, cy, &tabs_label(b.rows.len()), text::META, None);
    }

    let toggle_right = more.or(plus).map_or(band.x + band.w, |r| r.x);
    c.hit(
        rect(band.x, band.y, toggle_right - band.x, band.h),
        Hit::ToggleProject(p.name.clone()),
    );
    if let Some(r) = plus {
        c.hit(r, Hit::NewTabIn(p.name.clone()));
    }
    if let Some(r) = more {
        c.hit(r, Hit::EditWorkspace(p.name.clone()));
    }
}

fn tabs_label(n: usize) -> String {
    format!("{n} {}", if n == 1 { "tab" } else { "tabs" })
}

/// `⎇ develop ●3 · 2 working   1 waiting`: the branch of the project's first tab, then the
/// block's statuses with their marks, as many as fit. The branch is cut to the line and the
/// statuses are dropped before it.
fn summary(c: &mut Canvas<'_>, p: &ProjectView, band: Rect) {
    let cy = band.y + band.h / 2.0;
    let mark = c.px(size::STATUS_MARK);
    let gap = c.px(space::XS);
    let sep = c.px(space::L);
    let right = band.x + band.w - c.px(space::L);
    let mut x = band.x + c.px(space::L);
    if let Some(chip) = &p.branch
        && ui::git_chip_width(c, chip) <= right - x
    {
        let shown = ui::git_chip(c, x, cy, chip);
        if let Some(session) = p.branch_session {
            c.hit(shown, Hit::GitChip(session));
        }
        x += shown.w;
        if !p.summary.is_empty() {
            x += sep / 2.0;
            x += c.text(x, cy, "·", text::META, None) + sep / 2.0;
        }
    }
    for (dot, n) in &p.summary {
        let label = format!("{n} {}", status_word(*dot));
        let w = mark + gap + c.width(&label, text::META);
        if x + w > right {
            break;
        }
        ui::status_mark(c, x + mark / 2.0, cy, *dot);
        c.text(x + mark + gap, cy, &label, text::META, None);
        x += w + sep;
    }
}

fn status_word(dot: Dot) -> &'static str {
    match dot {
        Dot::Starting => "starting",
        Dot::Working => "working",
        Dot::Waiting => "waiting",
        Dot::Idle => "idle",
        Dot::Done => "done",
        Dot::Failed => "failed",
        Dot::Shell => "shell",
        Dot::Ended => "ended",
    }
}

/// The lockup, the version mark and the workspace name across the top of the sidebar. The
/// workspace name is dropped when less than `space::XXL` is left for it.
/// The lockup, the version mark and the workspace title in `band`: the top of the sidebar, or its
/// part of the integrated title bar.
pub(super) fn brand_band(c: &mut Canvas<'_>, vm: &ViewModel, band: Rect, compact: bool) {
    let line = c.px(size::BORDER);
    let cy = band.y + band.h / 2.0;
    if compact {
        let sym = c.px(size::SYMBOL);
        let r = rect(band.x + (band.w - sym) / 2.0, cy - sym / 2.0, sym, sym);
        c.icon(r, Icon::Symbol, CYAN);
        return;
    }
    let pad = c.px(space::L);
    let right = band.x + band.w - pad;

    let mut x = band.x + pad;
    x += ui::lockup(c, x, cy).w;
    if !vm.update.current.is_empty() {
        x += c.px(space::M);
        x = super::version_mark(c, &vm.update, x, cy, right);
    }
    if !vm.title.is_empty() {
        let gap = c.px(space::M);
        let room = right - x - 2.0 * gap - line;
        if room >= c.px(space::XXL) {
            let sep = c.px(space::XL);
            x += gap;
            c.fill(rect(x, cy - sep / 2.0, line, sep), NEBULA_2, 0.0);
            x += line + gap;
            c.text(x, cy, &vm.title, text::DATA, Some(room));
        }
    }
}

fn row(c: &mut Canvas<'_>, s: &SessionRow, r: Rect) {
    ui::list_row(c, r, s.focused);
    let pad = c.px(space::L);
    let gap = c.px(space::S);
    let left = r.x + pad;
    let right = r.x + r.w - pad;
    let cy1 = r.y + r.h * 0.32;
    let cy2 = r.y + r.h * 0.7;

    let mem_left = match s.rss_bytes {
        Some(b) => c.text_right(right, cy1, &format_mem(b), text::DATA),
        None => right,
    };
    let name_right = if s.attention > 0 {
        let b = ui::badge(c, mem_left - gap, cy1, s.attention, WAITING);
        b.x - gap
    } else {
        mem_left - gap
    };
    let mark = c.px(size::STATUS_MARK);
    let bell_w = if s.bell { gap + mark } else { 0.0 };
    let name_w = c.text(
        left,
        cy1,
        &s.name,
        text::LABEL,
        Some((name_right - left - bell_w).max(0.0)),
    );
    if s.bell {
        ui::status_mark(c, left + name_w + gap + mark / 2.0, cy1, Dot::Waiting);
    }

    let cpu = s
        .cpu_pct
        .map_or_else(|| "—".to_string(), |v| format!("{}%", v.round() as i64));
    let cpu_left = c.text_right(right, cy2, &cpu, text::DATA.color(SILVER));
    let spark_w = c.px(size::SPARK_W);
    let spark_h = c.px(size::SPARK_H);
    let spark = rect(
        cpu_left - gap - spark_w,
        cy2 - spark_h / 2.0,
        spark_w,
        spark_h,
    );
    ui::sparkline(c, spark, &s.cpu_history, status_color(s.dot));

    let free = (spark.x - gap - left).max(0.0);
    if let Some(kind) = &s.agent {
        let chip = ui::status_chip(c, left, cy2, s.dot, &s.status);
        let kx = chip.x + chip.w + gap;
        c.text(kx, cy2, kind, text::META, Some((left + free - kx).max(0.0)));
    } else if s.dot == Dot::Shell {
        c.text(
            left,
            cy2,
            &s.kind_label,
            text::DATA.color(SILVER),
            Some(free),
        );
    } else {
        ui::status_chip(c, left, cy2, s.dot, &s.status);
    }
    c.hit(r, Hit::Session(s.id));
}

#[cfg(test)]
mod tests {
    use menel_ipc::msg::{ProjectColor, SessionId};
    use menel_render::{FontRole, FontWeight, Icon, IconPrim, RectPrim};

    use super::*;
    use crate::view::theme::{FAILED, NEBULA, PROJECT_LIME, WORKING};
    use crate::view::vm::{HostStatus, ResourceRow};

    fn measure(t: &str, s: f32, _: FontRole, _: FontWeight, _: f32) -> f32 {
        t.chars().count() as f32 * s * 0.6
    }

    fn session(id: u64, dot: Dot) -> SessionRow {
        SessionRow {
            id: SessionId(id),
            group: "web".into(),
            depth: 0,
            parent: None,
            name: format!("s{id}"),
            kind_label: "native".into(),
            dot,
            status: "Working".into(),
            agent: None,
            cpu_pct: Some(12.4),
            cpu_history: Vec::new(),
            rss_bytes: Some(145 << 20),
            focused: false,
            visible: true,
            attention: 0,
            bell: false,
        }
    }

    fn tab(id: u64, group: &str, depth: u8) -> SessionRow {
        SessionRow {
            group: group.into(),
            depth,
            parent: (depth > 0).then_some(SessionId(1)),
            ..session(id, Dot::Working)
        }
    }

    fn project(name: &str, color: Option<ProjectColor>, collapsed: bool) -> ProjectView {
        ProjectView {
            name: name.into(),
            monogram: monogram(name),
            color,
            collapsed,
            tabs: 0,
            summary: vec![(Dot::Working, 2), (Dot::Waiting, 1)],
            active: false,
            branch: None,
            branch_session: None,
            declared: false,
        }
    }

    fn model(sessions: Vec<SessionRow>) -> ViewModel {
        let zero = |label: &str| ResourceRow {
            label: label.into(),
            cpu_pct: 0.0,
            rss_bytes: 0,
            cpu_share: 0.0,
        };
        ViewModel {
            projects: Vec::new(),
            title: "MENEL".into(),
            host: HostStatus::Connected,
            layout: None,
            tab_bar: None,
            sessions,
            panes: Vec::new(),
            attention: Vec::new(),
            resources: Vec::new(),
            total: zero("Total"),
            overhead: None,
            banner: None,
            show_right_panel: true,
            sidebar_scroll: 0,
            attention_scroll: 0,
            palette: None,
            search: None,
            update: Default::default(),
            drop_preview: None,
            tab_insert: None,
            picker: None,
            wsl: Default::default(),
            settings: None,
        }
    }

    struct Drawn {
        rects: Vec<RectPrim>,
        icons: Vec<IconPrim>,
        texts: Vec<String>,
        hits: Vec<Hit>,
    }

    /// Where the foot starts in the 600 px tall test sidebar.
    const FOOT_FROM: f32 = 520.0;

    fn drawn(vm: &ViewModel) -> Drawn {
        let mut m = measure;
        let mut c = Canvas::new(1.0, crate::view::theme::VOID, &mut m);
        draw(&mut c, vm, rect(0.0, 0.0, 240.0, 600.0), true, false);
        Drawn {
            rects: c.frame.rects,
            // The brand band's symbol and the host mark of the foot are drawn on every sidebar;
            // the tests look at the rows.
            icons: c
                .frame
                .icons
                .into_iter()
                .filter(|i| i.icon != Icon::Symbol && i.rect.y < FOOT_FROM)
                .collect(),
            texts: c.frame.texts.into_iter().map(|t| t.text).collect(),
            hits: c.hits.into_iter().map(|h| h.hit).collect(),
        }
    }

    #[test]
    fn selected_row_has_the_nebula_fill() {
        let mut s = session(1, Dot::Working);
        s.focused = true;
        // Buttons are NEBULA too: the selection adds exactly one NEBULA fill.
        let fills = |d: &Drawn| d.rects.iter().filter(|r| r.color == NEBULA).count();
        let selected = fills(&drawn(&model(vec![s])));
        let plain = fills(&drawn(&model(vec![session(1, Dot::Working)])));
        assert_eq!(selected, plain + 1);
    }

    #[test]
    fn agent_row_draws_chip_and_kind() {
        let mut s = session(1, Dot::Working);
        s.agent = Some("claude".into());
        let d = drawn(&model(vec![s]));
        assert!(d.texts.iter().any(|t| t == "Working"));
        assert!(d.texts.iter().any(|t| t == "claude"));
        assert!(d.icons.iter().any(|i| {
            i.icon == crate::view::theme::status_icon(Dot::Working) && i.color == WORKING
        }));
    }

    #[test]
    fn shell_row_draws_its_kind_and_no_chip() {
        let mut s = session(1, Dot::Shell);
        s.status = "Shell".into();
        let d = drawn(&model(vec![s]));
        assert!(d.texts.iter().any(|t| t == "native"));
        assert!(!d.texts.iter().any(|t| t == "Shell"));
        assert!(d.icons.is_empty());
    }

    #[test]
    fn bell_row_draws_the_waiting_mark() {
        let mut s = session(1, Dot::Shell);
        s.bell = true;
        let d = drawn(&model(vec![s]));
        assert!(d.icons.iter().any(|i| i.color == WAITING));
        let d = drawn(&model(vec![session(1, Dot::Shell)]));
        assert!(d.icons.is_empty());
    }

    #[test]
    fn attention_draws_a_badge() {
        let mut s = session(1, Dot::Shell);
        s.attention = 3;
        let d = drawn(&model(vec![s]));
        assert!(d.texts.iter().any(|t| t == "3"));
        assert!(d.rects.iter().any(|r| r.color == WAITING));
    }

    #[test]
    fn sparkline_is_drawn_with_history() {
        let mut s = session(1, Dot::Working);
        let bars = |d: &Drawn| d.rects.iter().filter(|r| r.color == WORKING).count();
        let without = bars(&drawn(&model(vec![s.clone()])));
        s.cpu_history = vec![1.0, 5.0, 3.0, 8.0];
        let with = bars(&drawn(&model(vec![s])));
        assert_eq!(with, without + 4);
    }

    #[test]
    fn one_hit_per_visible_row_plus_new_session() {
        let d = drawn(&model(vec![
            session(1, Dot::Working),
            session(2, Dot::Shell),
            session(3, Dot::Ended),
        ]));
        let sessions = d
            .hits
            .iter()
            .filter(|h| matches!(h, Hit::Session(_)))
            .count();
        assert_eq!(sessions, 3);
        assert_eq!(d.hits.iter().filter(|h| **h == Hit::NewSession).count(), 1);
    }

    fn blocks_model(collapsed: bool) -> ViewModel {
        let mut rows = vec![
            tab(1, "api", 0),
            tab(2, "api", 1),
            tab(3, "api", 0),
            tab(4, "", 0),
        ];
        for row in &mut rows[..3] {
            row.dot = Dot::Failed;
        }
        let mut vm = model(rows);
        vm.projects = vec![
            project("api", Some(ProjectColor::Lime), collapsed),
            project("", None, false),
        ];
        vm
    }

    fn session_x(vm: &ViewModel, id: u64) -> f32 {
        let mut m = measure;
        let mut c = Canvas::new(1.0, crate::view::theme::VOID, &mut m);
        draw(&mut c, vm, rect(0.0, 0.0, 240.0, 600.0), true, false);
        c.hits
            .iter()
            .find(|h| h.hit == Hit::Session(SessionId(id)))
            .expect("row is drawn")
            .rect
            .x
    }

    fn on_branch(vm: &mut ViewModel) {
        vm.projects[0].branch = Some(crate::view::vm::GitChip {
            label: "develop".into(),
            changed: 3,
            ahead: 0,
            behind: 0,
        });
    }

    #[test]
    fn project_line_starts_with_the_branch_then_the_statuses() {
        let mut vm = blocks_model(false);
        on_branch(&mut vm);
        let mut m = measure;
        let mut c = Canvas::new(1.0, crate::view::theme::VOID, &mut m);
        draw(&mut c, &vm, rect(0.0, 0.0, 240.0, 600.0), true, false);
        let x = |s: &str| c.frame.texts.iter().find(|t| t.text == s).map(|t| t.x);
        let (branch, changed, dot, working) = (x("develop"), x("●3"), x("·"), x("2 working"));
        assert!(branch < changed && changed < dot && dot < working);
        assert!(x("⎇").is_some());
        assert!(x("3 tabs").is_some());
    }

    #[test]
    fn the_project_chip_opens_the_switcher_of_its_session() {
        let mut vm = blocks_model(false);
        on_branch(&mut vm);
        let mut m = measure;
        let mut c = Canvas::new(1.0, crate::view::theme::VOID, &mut m);
        draw(&mut c, &vm, rect(0.0, 0.0, 240.0, 600.0), true, false);
        assert!(!c.hits.iter().any(|h| matches!(h.hit, Hit::GitChip(_))));

        vm.projects[0].branch_session = Some(SessionId(2));
        let mut c = Canvas::new(1.0, crate::view::theme::VOID, &mut m);
        draw(&mut c, &vm, rect(0.0, 0.0, 240.0, 600.0), true, false);
        let chips: Vec<_> = c
            .hits
            .iter()
            .filter(|h| h.hit == Hit::GitChip(SessionId(2)))
            .collect();
        assert_eq!(chips.len(), 1);
        assert!(chips[0].rect.w > 0.0);
    }

    #[test]
    fn project_line_is_unchanged_without_a_branch() {
        let d = drawn(&blocks_model(false));
        assert!(!d.texts.iter().any(|t| t == "⎇" || t == "·"));
        assert!(d.texts.iter().any(|t| t == "2 working"));
    }

    #[test]
    fn a_branch_alone_still_gets_its_line() {
        let mut vm = blocks_model(false);
        on_branch(&mut vm);
        vm.projects[0].summary.clear();
        let with = session_y(&vm, 1);
        let mut plain = blocks_model(false);
        plain.projects[0].summary.clear();
        assert!(with > session_y(&plain, 1));
        assert!(drawn(&vm).texts.iter().any(|t| t == "develop"));
        assert!(!drawn(&vm).texts.iter().any(|t| t == "·"));
    }

    fn session_y(vm: &ViewModel, id: u64) -> f32 {
        let mut m = measure;
        let mut c = Canvas::new(1.0, crate::view::theme::VOID, &mut m);
        draw(&mut c, vm, rect(0.0, 0.0, 240.0, 600.0), true, false);
        c.hits
            .iter()
            .find(|h| h.hit == Hit::Session(SessionId(id)))
            .expect("row is drawn")
            .rect
            .y
    }

    #[test]
    fn heading_says_projects() {
        let d = drawn(&blocks_model(false));
        assert!(d.texts.iter().any(|t| t == "Projects"));
    }

    #[test]
    fn collapsed_block_draws_no_rows_but_toggles() {
        let d = drawn(&blocks_model(true));
        let rows: Vec<_> = d
            .hits
            .iter()
            .filter_map(|h| match h {
                Hit::Session(id) => Some(id.0),
                _ => None,
            })
            .collect();
        assert_eq!(rows, [4]);
        assert!(d.hits.contains(&Hit::ToggleProject("api".into())));
        assert!(d.texts.iter().any(|t| t == "api"));
        assert!(!d.texts.iter().any(|t| t == "s1"));
        // One status mark per hidden tab.
        let marks = d.icons.iter().filter(|i| i.color == FAILED).count();
        assert_eq!(marks, 3);
    }

    #[test]
    fn expanded_block_has_a_plus_and_one_hit_per_row() {
        let d = drawn(&blocks_model(false));
        let sessions = d
            .hits
            .iter()
            .filter(|h| matches!(h, Hit::Session(_)))
            .count();
        assert_eq!(sessions, 4);
        assert!(d.hits.contains(&Hit::NewTabIn("api".into())));
        assert!(d.hits.contains(&Hit::ToggleProject("api".into())));
        assert!(d.texts.iter().any(|t| t == "2 working"));
        assert!(d.texts.iter().any(|t| t == "3 tabs"));
    }

    #[test]
    fn only_a_declared_project_has_the_edit_button() {
        let d = drawn(&blocks_model(false));
        assert!(!d.hits.contains(&Hit::EditWorkspace("api".into())));
        let mut vm = blocks_model(false);
        vm.projects[0].declared = true;
        // The ungrouped block never gets it, even marked.
        vm.projects[1].declared = true;
        let d = drawn(&vm);
        assert!(d.hits.contains(&Hit::EditWorkspace("api".into())));
        assert!(d.hits.contains(&Hit::NewTabIn("api".into())));
        assert!(!d.hits.contains(&Hit::EditWorkspace(String::new())));
        assert!(d.texts.iter().any(|t| t == "⋯"));
    }

    #[test]
    fn ungrouped_block_has_no_new_tab_hit() {
        let d = drawn(&blocks_model(false));
        assert!(!d.hits.contains(&Hit::NewTabIn(String::new())));
        assert!(d.texts.iter().any(|t| t == "Sessions"));
        assert!(d.hits.contains(&Hit::ToggleProject(String::new())));
    }

    #[test]
    fn child_rows_are_indented_under_their_parent() {
        let vm = blocks_model(false);
        assert!(session_x(&vm, 2) > session_x(&vm, 1));
        assert_eq!(session_x(&vm, 3), session_x(&vm, 1));
    }

    #[test]
    fn coloured_block_has_a_coloured_edge_and_monogram() {
        let d = drawn(&blocks_model(false));
        let lime = |r: &RectPrim| r.color == PROJECT_LIME;
        assert!(
            d.rects
                .iter()
                .any(|r| lime(r) && r.rect.w == size::ACCENT_BAR)
        );
        assert!(d.texts.iter().any(|t| t == "AP"));
        let plain = drawn(&model(vec![tab(1, "", 0)]));
        assert!(!plain.rects.iter().any(lime));
    }

    #[test]
    fn rows_of_collapsed_blocks_are_not_counted_as_more() {
        let mut rows: Vec<SessionRow> = (1..=3).map(|i| tab(i, "old", 0)).collect();
        rows.extend((4..=40).map(|i| tab(i, "", 0)));
        let mut vm = model(rows);
        vm.projects = vec![project("old", None, true), project("", None, false)];
        let d = drawn(&vm);
        let shown = d
            .hits
            .iter()
            .filter(|h| matches!(h, Hit::Session(_)))
            .count();
        let down = d.texts.iter().find(|t| t.starts_with('▼')).unwrap();
        assert_eq!(*down, format!("▼ {} more", 37 - shown));
        assert!(!d.texts.iter().any(|t| t.starts_with('▲')));
    }
}
