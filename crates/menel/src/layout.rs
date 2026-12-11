//! The per-project split tree of [ADR-0013](../../../docs/adr/0013-project-layouts.md): presets,
//! edits and pane rectangles. Pure: no drawing, no I/O, no state.

use menel_ipc::msg::SessionId;
use menel_render::Rect;
use serde::{Deserialize, Serialize};

pub const MAX_PANES: usize = 6;
/// Share of the width the main pane gets in `Preset::MainStack`.
pub const MAIN_SHARE: f32 = 0.58;

/// Absorbs float error so that a size computed as `100.0 - 1e-5` still floors to 100.
const EPS: f32 = 1e-3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Axis {
    Row,
    Column,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Side {
    Left,
    Right,
    Up,
    Down,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Preset {
    Focus,
    MainStack,
    Columns,
    Grid,
}

impl Preset {
    pub const ALL: [Preset; 4] = [
        Preset::Focus,
        Preset::MainStack,
        Preset::Columns,
        Preset::Grid,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Preset::Focus => "Focus",
            Preset::MainStack => "Main + stack",
            Preset::Columns => "Columns",
            Preset::Grid => "Grid",
        }
    }

    /// Cycles in `ALL` order; `Grid` goes back to `Focus`.
    pub fn next(self) -> Preset {
        match self {
            Preset::Focus => Preset::MainStack,
            Preset::MainStack => Preset::Columns,
            Preset::Columns => Preset::Grid,
            Preset::Grid => Preset::Focus,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Node {
    Leaf(SessionId),
    /// `weights` has one entry per child and adds up to 1 once normalised.
    Split {
        axis: Axis,
        children: Vec<Node>,
        weights: Vec<f32>,
    },
}

/// A project's layout. `custom == false`: the tree is rebuilt from `preset` whenever the tabs
/// change. `custom == true`: the tree keeps its shape (ADR-0013 §2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Layout {
    pub preset: Preset,
    pub custom: bool,
    pub root: Option<Node>,
}

impl Default for Layout {
    fn default() -> Self {
        Layout {
            preset: Preset::Grid,
            custom: false,
            root: None,
        }
    }
}

/// Which part of a pane a drop lands on (ADR-0013 §4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropZone {
    Edge(Side),
    Centre,
}

/// The gap between two children of a split, as a draggable band.
#[derive(Debug, Clone, PartialEq)]
pub struct Divider {
    /// Child indexes from the root to the split that owns the divider.
    pub path: Vec<usize>,
    /// The divider sits between child `index` and child `index + 1`.
    pub index: usize,
    /// Axis of the owning split: a `Row` divider is vertical and moves left/right.
    pub axis: Axis,
    /// The band between the two children (the gap), in px.
    pub rect: Rect,
}

fn equal(n: usize) -> Vec<f32> {
    vec![1.0 / n as f32; n]
}

fn weight_at(weights: &[f32], i: usize, n: usize) -> f32 {
    if weights.len() == n {
        weights[i]
    } else {
        1.0 / n as f32
    }
}

fn split(axis: Axis, children: Vec<Node>) -> Node {
    let weights = equal(children.len());
    Node::Split {
        axis,
        children,
        weights,
    }
}

pub fn build(
    preset: Preset,
    tabs: &[SessionId],
    focused: Option<SessionId>,
    count: usize,
) -> Option<Node> {
    if tabs.is_empty() {
        return None;
    }
    if preset == Preset::Focus {
        let id = focused.filter(|f| tabs.contains(f)).unwrap_or(tabs[0]);
        return Some(Node::Leaf(id));
    }
    let n = count.min(tabs.len()).min(MAX_PANES);
    if n == 0 {
        return None;
    }
    let mut shown = tabs[..n].to_vec();
    if let Some(f) = focused
        && tabs.contains(&f)
        && !shown.contains(&f)
    {
        shown[n - 1] = f;
    }
    let leaf = |id: &SessionId| Node::Leaf(*id);
    let node = if n == 1 {
        leaf(&shown[0])
    } else {
        match preset {
            Preset::Focus => unreachable!("handled above"),
            Preset::MainStack => {
                let rest = if n == 2 {
                    leaf(&shown[1])
                } else {
                    split(Axis::Column, shown[1..].iter().map(leaf).collect())
                };
                Node::Split {
                    axis: Axis::Row,
                    children: vec![leaf(&shown[0]), rest],
                    weights: vec![MAIN_SHARE, 1.0 - MAIN_SHARE],
                }
            }
            Preset::Columns => split(Axis::Row, shown.iter().map(leaf).collect()),
            Preset::Grid => {
                let rows: Vec<Node> = shown
                    .chunks(2)
                    .map(|pair| {
                        if pair.len() == 2 {
                            split(Axis::Row, pair.iter().map(leaf).collect())
                        } else {
                            leaf(&pair[0])
                        }
                    })
                    .collect();
                if rows.len() == 1 {
                    rows.into_iter().next()?
                } else {
                    split(Axis::Column, rows)
                }
            }
        }
    };
    normalize(node)
}

/// `build` with the most panes (down to one) whose rectangles all reach `min`. A single pane is
/// returned even when it does not fit.
pub fn build_fitting(
    preset: Preset,
    tabs: &[SessionId],
    focused: Option<SessionId>,
    area: Rect,
    gap: f32,
    min: (f32, f32),
) -> Option<Node> {
    let max = tabs.len().min(MAX_PANES);
    for count in (1..=max).rev() {
        let node = build(preset, tabs, focused, count)?;
        if count == 1
            || rects(&node, area, gap)
                .iter()
                .all(|(_, r)| r.w >= min.0 && r.h >= min.1)
        {
            return Some(node);
        }
    }
    None
}

pub fn normalize(node: Node) -> Option<Node> {
    let Node::Split {
        axis,
        children,
        weights,
    } = node
    else {
        return Some(node);
    };
    let n = children.len();
    let weights = if weights.len() == n {
        weights
    } else {
        equal(n)
    };
    let mut items: Vec<(Node, f32)> = Vec::new();
    for (child, w) in children.into_iter().zip(weights) {
        let w = if w.is_finite() && w > 0.0 { w } else { 0.0 };
        match normalize(child) {
            None => {}
            Some(Node::Split {
                axis: a,
                children: gc,
                weights: gw,
            }) if a == axis => {
                items.extend(gc.into_iter().zip(gw).map(|(c, x)| (c, w * x)));
            }
            Some(other) => items.push((other, w)),
        }
    }
    match items.len() {
        0 => None,
        1 => items.pop().map(|(c, _)| c),
        k => {
            let sum: f32 = items.iter().map(|(_, w)| w).sum();
            let (children, weights): (Vec<Node>, Vec<f32>) = if sum.is_finite() && sum > 0.0 {
                items.into_iter().map(|(c, w)| (c, w / sum)).unzip()
            } else {
                (items.into_iter().map(|(c, _)| c).collect(), equal(k))
            };
            Some(Node::Split {
                axis,
                children,
                weights,
            })
        }
    }
}

/// Left to right, top to bottom.
pub fn leaves(node: &Node) -> Vec<SessionId> {
    let mut out = Vec::new();
    collect_leaves(node, &mut out);
    out
}

fn collect_leaves(node: &Node, out: &mut Vec<SessionId>) {
    match node {
        Node::Leaf(id) => out.push(*id),
        Node::Split { children, .. } => children.iter().for_each(|c| collect_leaves(c, out)),
    }
}

pub fn contains(node: &Node, id: SessionId) -> bool {
    match node {
        Node::Leaf(l) => *l == id,
        Node::Split { children, .. } => children.iter().any(|c| contains(c, id)),
    }
}

fn side_axis(side: Side) -> (Axis, bool) {
    match side {
        Side::Left => (Axis::Row, true),
        Side::Right => (Axis::Row, false),
        Side::Up => (Axis::Column, true),
        Side::Down => (Axis::Column, false),
    }
}

/// An unknown `target` puts `id` beside the whole tree.
pub fn insert_beside(root: Option<Node>, target: SessionId, id: SessionId, side: Side) -> Node {
    let Some(mut root) = root else {
        return Node::Leaf(id);
    };
    let (axis, before) = side_axis(side);
    if !insert_rec(&mut root, target, id, axis, before) {
        let pair = if before {
            vec![Node::Leaf(id), root]
        } else {
            vec![root, Node::Leaf(id)]
        };
        root = split(axis, pair);
    }
    normalize(root).unwrap_or(Node::Leaf(id))
}

fn insert_rec(node: &mut Node, target: SessionId, id: SessionId, axis: Axis, before: bool) -> bool {
    match node {
        Node::Leaf(l) if *l == target => {
            let pair = if before {
                vec![Node::Leaf(id), Node::Leaf(target)]
            } else {
                vec![Node::Leaf(target), Node::Leaf(id)]
            };
            *node = split(axis, pair);
            true
        }
        Node::Leaf(_) => false,
        Node::Split {
            axis: a,
            children,
            weights,
        } => {
            if *a == axis
                && let Some(i) = children.iter().position(|c| *c == Node::Leaf(target))
            {
                let n = children.len();
                if weights.len() != n {
                    *weights = equal(n);
                }
                let half = weights[i] / 2.0;
                weights[i] = half;
                let at = if before { i } else { i + 1 };
                children.insert(at, Node::Leaf(id));
                weights.insert(at, half);
                return true;
            }
            children
                .iter_mut()
                .any(|c| insert_rec(c, target, id, axis, before))
        }
    }
}

/// The removed leaf's weight goes to the previous sibling, else the next.
pub fn remove(root: Node, id: SessionId) -> Option<Node> {
    normalize(remove_rec(root, id)?)
}

fn remove_rec(node: Node, id: SessionId) -> Option<Node> {
    match node {
        Node::Leaf(l) => (l != id).then_some(node),
        Node::Split {
            axis,
            children,
            weights,
        } => {
            let n = children.len();
            let mut weights = if weights.len() == n {
                weights
            } else {
                equal(n)
            };
            let mut kept: Vec<Option<Node>> =
                children.into_iter().map(|c| remove_rec(c, id)).collect();
            for i in 0..n {
                if kept[i].is_some() {
                    continue;
                }
                let target = (0..i)
                    .rev()
                    .find(|&j| kept[j].is_some())
                    .or_else(|| (i + 1..n).find(|&j| kept[j].is_some()));
                if let Some(j) = target {
                    weights[j] += weights[i];
                }
            }
            let (children, weights): (Vec<Node>, Vec<f32>) = kept
                .iter_mut()
                .zip(weights)
                .filter_map(|(c, w)| c.take().map(|c| (c, w)))
                .unzip();
            Some(Node::Split {
                axis,
                children,
                weights,
            })
        }
    }
}

fn map_leaves(node: &mut Node, f: &impl Fn(SessionId) -> SessionId) {
    match node {
        Node::Leaf(id) => *id = f(*id),
        Node::Split { children, .. } => children.iter_mut().for_each(|c| map_leaves(c, f)),
    }
}

/// No-op when either leaf is missing.
pub fn swap(mut root: Node, a: SessionId, b: SessionId) -> Node {
    if contains(&root, a) && contains(&root, b) {
        map_leaves(&mut root, &|x| {
            if x == a {
                b
            } else if x == b {
                a
            } else {
                x
            }
        });
    }
    root
}

/// `old` becomes `new`. If `new` was already a leaf, that leaf becomes `old` (a swap).
pub fn replace(mut root: Node, old: SessionId, new: SessionId) -> Node {
    if contains(&root, old) {
        map_leaves(&mut root, &|x| {
            if x == old {
                new
            } else if x == new {
                old
            } else {
                x
            }
        });
    }
    root
}

fn child_areas(axis: Axis, weights: &[f32], n: usize, area: Rect, gap: f32) -> Vec<Rect> {
    let extent = if axis == Axis::Row { area.w } else { area.h };
    let total = (extent - gap * (n as f32 - 1.0)).max(0.0);
    let mut pos = if axis == Axis::Row { area.x } else { area.y };
    let mut used = 0.0;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let size = if i + 1 == n {
            (total - used).max(0.0)
        } else {
            (total * weight_at(weights, i, n) + EPS)
                .floor()
                .clamp(0.0, (total - used).max(0.0))
        };
        used += size;
        out.push(match axis {
            Axis::Row => Rect {
                x: pos,
                y: area.y,
                w: size,
                h: area.h,
            },
            Axis::Column => Rect {
                x: area.x,
                y: pos,
                w: area.w,
                h: size,
            },
        });
        pos += size + gap;
    }
    out
}

/// In `leaves` order. A split shares `extent - gap * (n - 1)` by weight; sizes are whole pixels
/// and the last child takes the remainder, so children and gaps fill the area exactly.
pub fn rects(node: &Node, area: Rect, gap: f32) -> Vec<(SessionId, Rect)> {
    let mut out = Vec::new();
    rects_rec(node, area, gap, &mut out);
    out
}

fn rects_rec(node: &Node, area: Rect, gap: f32, out: &mut Vec<(SessionId, Rect)>) {
    match node {
        Node::Leaf(id) => out.push((*id, area)),
        Node::Split {
            axis,
            children,
            weights,
        } => {
            let areas = child_areas(*axis, weights, children.len(), area, gap);
            for (c, a) in children.iter().zip(areas) {
                rects_rec(c, a, gap, out);
            }
        }
    }
}

pub fn dividers(node: &Node, area: Rect, gap: f32) -> Vec<Divider> {
    let mut out = Vec::new();
    dividers_rec(node, area, gap, &mut Vec::new(), &mut out);
    out
}

fn dividers_rec(node: &Node, area: Rect, gap: f32, path: &mut Vec<usize>, out: &mut Vec<Divider>) {
    let Node::Split {
        axis,
        children,
        weights,
    } = node
    else {
        return;
    };
    let areas = child_areas(*axis, weights, children.len(), area, gap);
    for (i, pair) in areas.windows(2).enumerate() {
        let rect = match axis {
            Axis::Row => Rect {
                x: pair[0].x + pair[0].w,
                y: area.y,
                w: gap,
                h: area.h,
            },
            Axis::Column => Rect {
                x: area.x,
                y: pair[0].y + pair[0].h,
                w: area.w,
                h: gap,
            },
        };
        out.push(Divider {
            path: path.clone(),
            index: i,
            axis: *axis,
            rect,
        });
    }
    for (i, (c, a)) in children.iter().zip(areas).enumerate() {
        path.push(i);
        dividers_rec(c, a, gap, path, out);
        path.pop();
    }
}

fn min_extent(node: &Node, axis: Axis, gap: f32, min: (f32, f32)) -> f32 {
    match node {
        Node::Leaf(_) => {
            if axis == Axis::Row {
                min.0
            } else {
                min.1
            }
        }
        Node::Split {
            axis: a, children, ..
        } => {
            let mins = children.iter().map(|c| min_extent(c, axis, gap, min));
            if *a == axis {
                mins.sum::<f32>() + gap * (children.len() as f32 - 1.0)
            } else {
                mins.fold(0.0, f32::max)
            }
        }
    }
}

fn locate<'a>(node: &'a Node, path: &[usize], area: Rect, gap: f32) -> Option<(&'a Node, Rect)> {
    let Some((&i, rest)) = path.split_first() else {
        return Some((node, area));
    };
    let Node::Split {
        axis,
        children,
        weights,
    } = node
    else {
        return None;
    };
    let areas = child_areas(*axis, weights, children.len(), area, gap);
    locate(children.get(i)?, rest, *areas.get(i)?, gap)
}

fn node_mut<'a>(node: &'a mut Node, path: &[usize]) -> Option<&'a mut Node> {
    let Some((&i, rest)) = path.split_first() else {
        return Some(node);
    };
    match node {
        Node::Split { children, .. } => node_mut(children.get_mut(i)?, rest),
        Node::Leaf(_) => None,
    }
}

/// Moves a divider by `delta` px (positive = right/down). An invalid `path` or `index`, or a pair
/// with no room above the minimums, leaves the tree unchanged.
pub fn move_divider(
    mut root: Node,
    path: &[usize],
    index: usize,
    delta: f32,
    area: Rect,
    gap: f32,
    min: (f32, f32),
) -> Node {
    let Some((
        Node::Split {
            axis,
            children,
            weights,
        },
        sub,
    )) = locate(&root, path, area, gap)
    else {
        return root;
    };
    let n = children.len();
    if index + 1 >= n {
        return root;
    }
    let axis = *axis;
    let areas = child_areas(axis, weights, n, sub, gap);
    let size = |r: &Rect| if axis == Axis::Row { r.w } else { r.h };
    let (s0, s1) = (size(&areas[index]), size(&areas[index + 1]));
    let pair = s0 + s1;
    let lo = min_extent(&children[index], axis, gap, min).ceil();
    let hi = (pair - min_extent(&children[index + 1], axis, gap, min)).floor();
    if lo > hi {
        return root;
    }
    let new0 = (s0 + delta).round().clamp(lo, hi);
    let extent = if axis == Axis::Row { sub.w } else { sub.h };
    let total = (extent - gap * (n as f32 - 1.0)).max(0.0);
    if total <= 0.0 {
        return root;
    }
    let mut new_weights: Vec<f32> = (0..n).map(|i| weight_at(weights, i, n)).collect();
    let both = new_weights[index] + new_weights[index + 1];
    new_weights[index] = (new0 / total).min(both);
    new_weights[index + 1] = (both - new_weights[index]).max(0.0);
    if let Some(Node::Split { weights, .. }) = node_mut(&mut root, path) {
        *weights = new_weights;
    }
    root
}

/// The pane next to `from` on `side`: overlapping ones first, then the closest facing edge, then
/// the largest overlap, then the lowest id.
pub fn neighbour(rects: &[(SessionId, Rect)], from: SessionId, side: Side) -> Option<SessionId> {
    let (_, f) = rects.iter().find(|(id, _)| *id == from)?;
    let overlap = |a0: f32, a1: f32, b0: f32, b1: f32| a1.min(b1) - a0.max(b0);
    let cands: Vec<(SessionId, f32, f32)> = rects
        .iter()
        .filter(|(id, _)| *id != from)
        .filter_map(|(id, r)| {
            let (on_side, dist, ov) = match side {
                Side::Right => (
                    r.x >= f.x + f.w - 1.0,
                    r.x - (f.x + f.w),
                    overlap(f.y, f.y + f.h, r.y, r.y + r.h),
                ),
                Side::Left => (
                    r.x + r.w <= f.x + 1.0,
                    f.x - (r.x + r.w),
                    overlap(f.y, f.y + f.h, r.y, r.y + r.h),
                ),
                Side::Down => (
                    r.y >= f.y + f.h - 1.0,
                    r.y - (f.y + f.h),
                    overlap(f.x, f.x + f.w, r.x, r.x + r.w),
                ),
                Side::Up => (
                    r.y + r.h <= f.y + 1.0,
                    f.y - (r.y + r.h),
                    overlap(f.x, f.x + f.w, r.x, r.x + r.w),
                ),
            };
            on_side.then_some((*id, dist.max(0.0), ov))
        })
        .collect();
    let pool: Vec<_> = if cands.iter().any(|c| c.2 > 0.0) {
        cands.into_iter().filter(|c| c.2 > 0.0).collect()
    } else {
        cands
    };
    pool.into_iter()
        .reduce(|best, c| {
            let closer = if (c.1 - best.1).abs() > 0.5 {
                c.1 < best.1
            } else if (c.2 - best.2).abs() > 0.5 {
                c.2 > best.2
            } else {
                c.0 < best.0
            };
            if closer { c } else { best }
        })
        .map(|c| c.0)
}

/// The divider that moves the `side` edge of `pane`: a `Row` divider for left and right, a
/// `Column` one for up and down, whose band touches that edge and runs along it. With several, the
/// innermost (longest path) wins.
pub fn divider_beside(dividers: &[Divider], pane: Rect, side: Side) -> Option<&Divider> {
    let near = |a: f32, b: f32| (a - b).abs() <= 1.0;
    let overlaps = |a0: f32, a1: f32, b0: f32, b1: f32| a1.min(b1) - a0.max(b0) > EPS;
    dividers
        .iter()
        .filter(|d| {
            let r = d.rect;
            match side {
                Side::Right => {
                    d.axis == Axis::Row
                        && near(r.x, pane.x + pane.w)
                        && overlaps(r.y, r.y + r.h, pane.y, pane.y + pane.h)
                }
                Side::Left => {
                    d.axis == Axis::Row
                        && near(r.x + r.w, pane.x)
                        && overlaps(r.y, r.y + r.h, pane.y, pane.y + pane.h)
                }
                Side::Down => {
                    d.axis == Axis::Column
                        && near(r.y, pane.y + pane.h)
                        && overlaps(r.x, r.x + r.w, pane.x, pane.x + pane.w)
                }
                Side::Up => {
                    d.axis == Axis::Column
                        && near(r.y + r.h, pane.y)
                        && overlaps(r.x, r.x + r.w, pane.x, pane.x + pane.w)
                }
            }
        })
        .max_by_key(|d| d.path.len())
}

/// The signed distance, in px, one key press moves a divider towards `side`: two cell widths
/// sideways, one cell height vertically; negative for left and up.
pub fn key_step(side: Side, cell: (f32, f32)) -> f32 {
    match side {
        Side::Right => 2.0 * cell.0,
        Side::Left => -2.0 * cell.0,
        Side::Down => cell.1,
        Side::Up => -cell.1,
    }
}

/// `None` outside the pane. In a corner, the band whose edge is closer relative to its size wins.
pub fn drop_zone(pane: Rect, x: f32, y: f32) -> Option<DropZone> {
    if x < pane.x || x >= pane.x + pane.w || y < pane.y || y >= pane.y + pane.h {
        return None;
    }
    let (bw, bh) = (pane.w / 4.0, pane.h / 4.0);
    let bands = [
        (Side::Left, (x - pane.x) / bw),
        (Side::Right, (pane.x + pane.w - x) / bw),
        (Side::Up, (y - pane.y) / bh),
        (Side::Down, (pane.y + pane.h - y) / bh),
    ];
    bands
        .into_iter()
        .filter(|(_, ratio)| *ratio < 1.0)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map_or(Some(DropZone::Centre), |(side, _)| {
            Some(DropZone::Edge(side))
        })
}

/// The tree after dropping `source` on `target` at `zone`. `source` may be absent from `root`
/// (a hidden tab): an edge drop then adds it, a centre drop puts it in `target`'s place. A drop on
/// itself, or on a `target` that is not in the tree, changes nothing.
pub fn dock(root: Node, source: SessionId, target: SessionId, zone: DropZone) -> Node {
    if source == target || !contains(&root, target) {
        return root;
    }
    match zone {
        DropZone::Centre if contains(&root, source) => swap(root, source, target),
        DropZone::Centre => replace(root, target, source),
        DropZone::Edge(side) => {
            let rest = if contains(&root, source) {
                remove(root, source)
            } else {
                Some(root)
            };
            insert_beside(rest, target, source, side)
        }
    }
}

/// The pane under `(x, y)` that a drag of `source` would dock on, and where. `None` over no pane
/// or over `source`'s own pane.
pub fn drop_target(
    panes: &[(SessionId, Rect)],
    source: SessionId,
    x: f32,
    y: f32,
) -> Option<(SessionId, DropZone)> {
    panes
        .iter()
        .filter(|(id, _)| *id != source)
        .find_map(|(id, r)| drop_zone(*r, x, y).map(|z| (*id, z)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(n: u64) -> SessionId {
        SessionId(n)
    }
    fn leaf(n: u64) -> Node {
        Node::Leaf(id(n))
    }
    fn tabs(n: u64) -> Vec<SessionId> {
        (1..=n).map(id).collect()
    }
    fn node(axis: Axis, children: Vec<Node>, weights: Vec<f32>) -> Node {
        Node::Split {
            axis,
            children,
            weights,
        }
    }
    fn area(w: f32, h: f32) -> Rect {
        Rect {
            x: 0.0,
            y: 0.0,
            w,
            h,
        }
    }
    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }
    fn weights_of(n: &Node) -> Vec<f32> {
        match n {
            Node::Split { weights, .. } => weights.clone(),
            Node::Leaf(_) => vec![],
        }
    }
    fn width_of(rs: &[(SessionId, Rect)], n: u64) -> f32 {
        rs.iter().find(|(i, _)| *i == id(n)).unwrap().1.w
    }

    #[test]
    fn preset_cycle_and_labels() {
        assert_eq!(Preset::Focus.next(), Preset::MainStack);
        assert_eq!(Preset::Grid.next(), Preset::Focus);
        assert_eq!(
            Preset::ALL.map(Preset::label),
            ["Focus", "Main + stack", "Columns", "Grid"]
        );
        let mut p = Preset::Focus;
        for expected in Preset::ALL.iter().skip(1) {
            p = p.next();
            assert_eq!(p, *expected);
        }
    }

    #[test]
    fn default_layout() {
        let l = Layout::default();
        assert_eq!((l.preset, l.custom, l.root), (Preset::Grid, false, None));
    }

    #[test]
    fn build_empty_is_none() {
        assert_eq!(build(Preset::Grid, &[], None, 4), None);
        assert_eq!(build(Preset::Grid, &tabs(3), None, 0), None);
    }

    #[test]
    fn build_focus_ignores_count() {
        let t = tabs(5);
        assert_eq!(build(Preset::Focus, &t, None, 4), Some(leaf(1)));
        assert_eq!(build(Preset::Focus, &t, Some(id(4)), 1), Some(leaf(4)));
        assert_eq!(build(Preset::Focus, &t, Some(id(99)), 4), Some(leaf(1)));
    }

    #[test]
    fn build_main_stack() {
        assert_eq!(build(Preset::MainStack, &tabs(1), None, 6), Some(leaf(1)));
        let two = build(Preset::MainStack, &tabs(2), None, 6).unwrap();
        assert_eq!(
            two,
            node(
                Axis::Row,
                vec![leaf(1), leaf(2)],
                vec![MAIN_SHARE, 1.0 - MAIN_SHARE]
            )
        );
        let five = build(Preset::MainStack, &tabs(5), None, 6).unwrap();
        let Node::Split {
            axis,
            children,
            weights,
        } = &five
        else {
            panic!()
        };
        assert_eq!(*axis, Axis::Row);
        assert!(close(weights[0], 0.58) && close(weights[1], 0.42));
        assert_eq!(children[0], leaf(1));
        assert_eq!(
            children[1],
            node(
                Axis::Column,
                vec![leaf(2), leaf(3), leaf(4), leaf(5)],
                vec![0.25; 4]
            )
        );
    }

    #[test]
    fn build_columns() {
        assert_eq!(build(Preset::Columns, &tabs(1), None, 6), Some(leaf(1)));
        let three = build(Preset::Columns, &tabs(3), None, 6).unwrap();
        let Node::Split { axis, weights, .. } = &three else {
            panic!()
        };
        assert_eq!(*axis, Axis::Row);
        assert!(weights.iter().all(|w| close(*w, 1.0 / 3.0)));
        assert_eq!(leaves(&three), tabs(3));
    }

    #[test]
    fn build_grid() {
        assert_eq!(build(Preset::Grid, &tabs(1), None, 6), Some(leaf(1)));
        assert_eq!(
            build(Preset::Grid, &tabs(2), None, 6),
            Some(node(Axis::Row, vec![leaf(1), leaf(2)], vec![0.5, 0.5]))
        );
        let three = build(Preset::Grid, &tabs(3), None, 6).unwrap();
        assert_eq!(
            three,
            node(
                Axis::Column,
                vec![
                    node(Axis::Row, vec![leaf(1), leaf(2)], vec![0.5, 0.5]),
                    leaf(3)
                ],
                vec![0.5, 0.5]
            )
        );
        let five = build(Preset::Grid, &tabs(5), None, 6).unwrap();
        assert_eq!(leaves(&five), tabs(5));
        assert_eq!(weights_of(&five).len(), 3);
    }

    #[test]
    fn build_caps_at_six_panes() {
        for preset in [Preset::MainStack, Preset::Columns, Preset::Grid] {
            let n = build(preset, &tabs(7), None, 10).unwrap();
            assert_eq!(leaves(&n), tabs(6), "{preset:?}");
        }
    }

    #[test]
    fn build_focused_replaces_last_shown() {
        let n = build(Preset::Columns, &tabs(7), Some(id(7)), 3).unwrap();
        assert_eq!(leaves(&n), vec![id(1), id(2), id(7)]);
        let n = build(Preset::Columns, &tabs(7), Some(id(2)), 3).unwrap();
        assert_eq!(leaves(&n), tabs(3));
        let n = build(Preset::Columns, &tabs(7), Some(id(99)), 3).unwrap();
        assert_eq!(leaves(&n), tabs(3));
    }

    #[test]
    fn build_fitting_drops_panes() {
        let t = tabs(5);
        let wide = build_fitting(
            Preset::Columns,
            &t,
            None,
            area(1000.0, 400.0),
            4.0,
            (100.0, 50.0),
        );
        assert_eq!(leaves(&wide.unwrap()).len(), 5);
        let narrow = build_fitting(
            Preset::Columns,
            &t,
            None,
            area(320.0, 400.0),
            4.0,
            (100.0, 50.0),
        );
        assert_eq!(leaves(&narrow.unwrap()).len(), 3);
        let tiny = build_fitting(
            Preset::Columns,
            &t,
            None,
            area(50.0, 400.0),
            4.0,
            (100.0, 50.0),
        );
        assert_eq!(tiny, Some(leaf(1)));
        assert_eq!(
            build_fitting(Preset::Grid, &[], None, area(9.0, 9.0), 0.0, (1.0, 1.0)),
            None
        );
    }

    #[test]
    fn normalize_collapses_and_merges() {
        assert_eq!(normalize(node(Axis::Row, vec![], vec![])), None);
        assert_eq!(
            normalize(node(Axis::Row, vec![leaf(1)], vec![1.0])),
            Some(leaf(1))
        );
        let nested = node(
            Axis::Row,
            vec![
                node(Axis::Row, vec![leaf(1), leaf(2)], vec![0.25, 0.75]),
                leaf(3),
            ],
            vec![0.5, 0.5],
        );
        let n = normalize(nested).unwrap();
        let Node::Split {
            children, weights, ..
        } = &n
        else {
            panic!()
        };
        assert_eq!(children, &vec![leaf(1), leaf(2), leaf(3)]);
        assert!(close(weights[0], 0.125) && close(weights[1], 0.375) && close(weights[2], 0.5));
    }

    #[test]
    fn normalize_rescales_and_recurses() {
        let n = normalize(node(Axis::Row, vec![leaf(1), leaf(2)], vec![1.0, 3.0])).unwrap();
        assert_eq!(weights_of(&n), vec![0.25, 0.75]);
        let zero = normalize(node(Axis::Row, vec![leaf(1), leaf(2)], vec![0.0, 0.0])).unwrap();
        assert_eq!(weights_of(&zero), vec![0.5, 0.5]);
        let nan = normalize(node(Axis::Row, vec![leaf(1), leaf(2)], vec![f32::NAN, 1.0])).unwrap();
        assert_eq!(weights_of(&nan), vec![0.0, 1.0]);
        let inner = node(Axis::Column, vec![leaf(2)], vec![1.0]);
        let n = normalize(node(Axis::Row, vec![leaf(1), inner], vec![0.5, 0.5])).unwrap();
        assert_eq!(n, node(Axis::Row, vec![leaf(1), leaf(2)], vec![0.5, 0.5]));
    }

    #[test]
    fn leaves_and_contains() {
        let n = build(Preset::Grid, &tabs(4), None, 4).unwrap();
        assert_eq!(leaves(&n), tabs(4));
        assert!(contains(&n, id(3)));
        assert!(!contains(&n, id(9)));
    }

    #[test]
    fn insert_into_none_and_unknown_target() {
        assert_eq!(insert_beside(None, id(1), id(2), Side::Right), leaf(2));
        let n = insert_beside(Some(leaf(1)), id(9), id(2), Side::Left);
        assert_eq!(n, node(Axis::Row, vec![leaf(2), leaf(1)], vec![0.5, 0.5]));
        let n = insert_beside(
            Some(node(Axis::Row, vec![leaf(1), leaf(2)], vec![0.5, 0.5])),
            id(9),
            id(3),
            Side::Down,
        );
        assert_eq!(
            n,
            node(
                Axis::Column,
                vec![
                    node(Axis::Row, vec![leaf(1), leaf(2)], vec![0.5, 0.5]),
                    leaf(3)
                ],
                vec![0.5, 0.5]
            )
        );
    }

    #[test]
    fn insert_same_axis_halves_weight() {
        let root = node(Axis::Row, vec![leaf(1), leaf(2)], vec![0.7, 0.3]);
        let right = insert_beside(Some(root.clone()), id(1), id(3), Side::Right);
        assert_eq!(leaves(&right), vec![id(1), id(3), id(2)]);
        let w = weights_of(&right);
        assert!(close(w[0], 0.35) && close(w[1], 0.35) && close(w[2], 0.3));
        let left = insert_beside(Some(root), id(2), id(3), Side::Left);
        assert_eq!(leaves(&left), vec![id(1), id(3), id(2)]);
        let w = weights_of(&left);
        assert!(close(w[0], 0.7) && close(w[1], 0.15) && close(w[2], 0.15));
    }

    #[test]
    fn insert_other_axis_makes_new_split() {
        let root = node(Axis::Row, vec![leaf(1), leaf(2)], vec![0.6, 0.4]);
        let n = insert_beside(Some(root), id(2), id(3), Side::Up);
        assert_eq!(
            n,
            node(
                Axis::Row,
                vec![
                    leaf(1),
                    node(Axis::Column, vec![leaf(3), leaf(2)], vec![0.5, 0.5])
                ],
                vec![0.6, 0.4]
            )
        );
        let n = insert_beside(Some(leaf(1)), id(1), id(2), Side::Down);
        assert_eq!(
            n,
            node(Axis::Column, vec![leaf(1), leaf(2)], vec![0.5, 0.5])
        );
        let n = insert_beside(Some(leaf(1)), id(1), id(2), Side::Right);
        assert_eq!(n, node(Axis::Row, vec![leaf(1), leaf(2)], vec![0.5, 0.5]));
    }

    #[test]
    fn remove_gives_weight_to_previous_then_next() {
        let root = node(
            Axis::Row,
            vec![leaf(1), leaf(2), leaf(3)],
            vec![0.2, 0.3, 0.5],
        );
        let n = remove(root.clone(), id(2)).unwrap();
        let w = weights_of(&n);
        assert_eq!(leaves(&n), vec![id(1), id(3)]);
        assert!(close(w[0], 0.5) && close(w[1], 0.5));
        let n = remove(root, id(1)).unwrap();
        let w = weights_of(&n);
        assert!(close(w[0], 0.5) && close(w[1], 0.5));
    }

    #[test]
    fn remove_collapses_and_empties() {
        assert_eq!(remove(leaf(1), id(1)), None);
        let root = node(
            Axis::Row,
            vec![
                leaf(1),
                node(Axis::Column, vec![leaf(2), leaf(3)], vec![0.5; 2]),
            ],
            vec![0.5; 2],
        );
        assert_eq!(
            remove(root.clone(), id(3)),
            Some(node(Axis::Row, vec![leaf(1), leaf(2)], vec![0.5; 2]))
        );
        assert_eq!(remove(root.clone(), id(9)), Some(root));
    }

    #[test]
    fn swap_and_replace() {
        let root = node(
            Axis::Row,
            vec![leaf(1), leaf(2), leaf(3)],
            vec![0.2, 0.3, 0.5],
        );
        let s = swap(root.clone(), id(1), id(3));
        assert_eq!(leaves(&s), vec![id(3), id(2), id(1)]);
        assert_eq!(swap(root.clone(), id(1), id(9)), root);
        let r = replace(root.clone(), id(2), id(7));
        assert_eq!(leaves(&r), vec![id(1), id(7), id(3)]);
        let r = replace(root.clone(), id(1), id(3));
        assert_eq!(leaves(&r), vec![id(3), id(2), id(1)]);
        assert_eq!(replace(root.clone(), id(9), id(7)), root);
    }

    #[test]
    fn rects_fill_area_exactly() {
        let n = build(Preset::Columns, &tabs(3), None, 3).unwrap();
        for gap in [0.0, 4.0] {
            let rs = rects(&n, area(1001.0, 300.0), gap);
            let widths: f32 = rs.iter().map(|(_, r)| r.w).sum();
            assert_eq!(widths + gap * 2.0, 1001.0);
            assert_eq!(rs[0].1.x, 0.0);
            assert_eq!(rs[1].1.x, rs[0].1.w + gap);
            let last = rs[2].1;
            assert_eq!(last.x + last.w, 1001.0);
            assert!(rs.iter().all(|(_, r)| r.h == 300.0));
        }
    }

    #[test]
    fn rects_nested_and_negative() {
        let n = build(Preset::Grid, &tabs(4), None, 4).unwrap();
        let rs = rects(
            &n,
            Rect {
                x: 10.0,
                y: 20.0,
                w: 101.0,
                h: 51.0,
            },
            1.0,
        );
        assert_eq!(rs.len(), 4);
        assert_eq!(
            rs[0].1,
            Rect {
                x: 10.0,
                y: 20.0,
                w: 50.0,
                h: 25.0
            }
        );
        assert_eq!(rs[3].1.x + rs[3].1.w, 111.0);
        assert_eq!(rs[3].1.y + rs[3].1.h, 71.0);
        let squeezed = rects(&n, area(1.0, 1.0), 4.0);
        assert!(squeezed.iter().all(|(_, r)| r.w >= 0.0 && r.h >= 0.0));
    }

    #[test]
    fn dividers_row_of_three() {
        let n = build(Preset::Columns, &tabs(3), None, 3).unwrap();
        let ds = dividers(&n, area(1002.0, 200.0), 6.0);
        assert_eq!(ds.len(), 2);
        assert_eq!(
            (ds[0].path.clone(), ds[0].index, ds[0].axis),
            (vec![], 0, Axis::Row)
        );
        assert_eq!(
            ds[0].rect,
            Rect {
                x: 330.0,
                y: 0.0,
                w: 6.0,
                h: 200.0
            }
        );
        assert_eq!(ds[1].index, 1);
        assert_eq!(
            ds[1].rect,
            Rect {
                x: 666.0,
                y: 0.0,
                w: 6.0,
                h: 200.0
            }
        );
    }

    #[test]
    fn dividers_nested_column() {
        let n = build(Preset::MainStack, &tabs(3), None, 3).unwrap();
        let ds = dividers(&n, area(1000.0, 400.0), 0.0);
        assert_eq!(ds.len(), 2);
        assert_eq!(ds[0].rect.x, 580.0);
        assert_eq!(
            (ds[1].path.clone(), ds[1].axis, ds[1].index),
            (vec![1], Axis::Column, 0)
        );
        assert_eq!(
            ds[1].rect,
            Rect {
                x: 580.0,
                y: 200.0,
                w: 420.0,
                h: 0.0
            }
        );
        let gapped = dividers(&n, area(1000.0, 400.0), 10.0);
        assert_eq!(
            gapped[0].rect,
            Rect {
                x: 574.0,
                y: 0.0,
                w: 10.0,
                h: 400.0
            }
        );
        assert_eq!(
            gapped[1].rect,
            Rect {
                x: 584.0,
                y: 195.0,
                w: 416.0,
                h: 10.0
            }
        );
    }

    #[test]
    fn move_divider_moves() {
        let n = build(Preset::Columns, &tabs(2), None, 2).unwrap();
        let a = area(1000.0, 300.0);
        let moved = move_divider(n, &[], 0, 100.0, a, 0.0, (20.0, 5.0));
        let rs = rects(&moved, a, 0.0);
        assert_eq!(width_of(&rs, 1), 600.0);
        assert_eq!(width_of(&rs, 2), 400.0);
        let back = move_divider(moved, &[], 0, -250.0, a, 0.0, (20.0, 5.0));
        let rs = rects(&back, a, 0.0);
        assert_eq!(width_of(&rs, 1), 350.0);
        assert_eq!(width_of(&rs, 2), 650.0);
    }

    #[test]
    fn move_divider_clamps_both_sides() {
        let n = build(Preset::Columns, &tabs(3), None, 3).unwrap();
        let a = area(1000.0, 300.0);
        let min = (100.0, 50.0);
        let far = move_divider(n.clone(), &[], 0, 10_000.0, a, 0.0, min);
        let rs = rects(&far, a, 0.0);
        assert_eq!(width_of(&rs, 2), 100.0);
        assert_eq!(width_of(&rs, 1) + width_of(&rs, 2), 333.0 + 333.0);
        assert_eq!(width_of(&rs, 3), 334.0);
        let near = move_divider(n, &[], 0, -10_000.0, a, 0.0, min);
        let rs = rects(&near, a, 0.0);
        assert_eq!(width_of(&rs, 1), 100.0);
        let last = move_divider(near, &[], 1, 10_000.0, a, 0.0, min);
        let rs = rects(&last, a, 0.0);
        assert_eq!(width_of(&rs, 3), 100.0);
        assert_eq!(width_of(&rs, 2), 800.0);
    }

    #[test]
    fn move_divider_respects_nested_minimum() {
        let inner = node(
            Axis::Column,
            vec![
                node(Axis::Row, vec![leaf(1), leaf(2)], vec![0.5; 2]),
                leaf(3),
            ],
            vec![0.5; 2],
        );
        let n = node(Axis::Row, vec![inner, leaf(4)], vec![0.5; 2]);
        let a = area(1000.0, 400.0);
        let moved = move_divider(n.clone(), &[], 0, -10_000.0, a, 4.0, (100.0, 50.0));
        let rs = rects(&moved, a, 4.0);
        // The Column holds a Row of two leaves: 100 + 4 + 100.
        assert_eq!(width_of(&rs, 3), 204.0);
        let ok = move_divider(
            n,
            &[0, 0],
            0,
            10_000.0,
            area(1000.0, 400.0),
            4.0,
            (100.0, 50.0),
        );
        let rs = rects(&ok, a, 4.0);
        assert_eq!(width_of(&rs, 2), 100.0);
    }

    #[test]
    fn move_divider_invalid_is_unchanged() {
        let n = build(Preset::Columns, &tabs(2), None, 2).unwrap();
        let a = area(1000.0, 300.0);
        assert_eq!(
            move_divider(n.clone(), &[3], 0, 50.0, a, 0.0, (1.0, 1.0)),
            n
        );
        assert_eq!(move_divider(n.clone(), &[], 1, 50.0, a, 0.0, (1.0, 1.0)), n);
        assert_eq!(
            move_divider(n.clone(), &[0], 0, 50.0, a, 0.0, (1.0, 1.0)),
            n
        );
    }

    #[test]
    fn neighbour_in_grid() {
        let n = build(Preset::Grid, &tabs(4), None, 4).unwrap();
        let rs = rects(&n, area(1000.0, 800.0), 4.0);
        assert_eq!(neighbour(&rs, id(1), Side::Right), Some(id(2)));
        assert_eq!(neighbour(&rs, id(1), Side::Down), Some(id(3)));
        assert_eq!(neighbour(&rs, id(4), Side::Left), Some(id(3)));
        assert_eq!(neighbour(&rs, id(4), Side::Up), Some(id(2)));
        assert_eq!(neighbour(&rs, id(1), Side::Left), None);
        assert_eq!(neighbour(&rs, id(1), Side::Up), None);
        assert_eq!(neighbour(&rs, id(9), Side::Up), None);
    }

    #[test]
    fn neighbour_in_main_stack() {
        let n = build(Preset::MainStack, &tabs(3), None, 3).unwrap();
        let rs = rects(&n, area(1000.0, 800.0), 0.0);
        assert_eq!(neighbour(&rs, id(1), Side::Right), Some(id(2)));
        assert_eq!(neighbour(&rs, id(3), Side::Left), Some(id(1)));
        assert_eq!(neighbour(&rs, id(2), Side::Down), Some(id(3)));
        assert_eq!(neighbour(&rs, id(1), Side::Down), None);
    }

    #[test]
    fn neighbour_picks_nearest_and_largest_overlap() {
        let rs = vec![
            (
                id(1),
                Rect {
                    x: 0.0,
                    y: 0.0,
                    w: 100.0,
                    h: 100.0,
                },
            ),
            (
                id(2),
                Rect {
                    x: 110.0,
                    y: 0.0,
                    w: 50.0,
                    h: 30.0,
                },
            ),
            (
                id(3),
                Rect {
                    x: 110.0,
                    y: 40.0,
                    w: 50.0,
                    h: 60.0,
                },
            ),
            (
                id(4),
                Rect {
                    x: 300.0,
                    y: 0.0,
                    w: 50.0,
                    h: 100.0,
                },
            ),
            (
                id(5),
                Rect {
                    x: 110.0,
                    y: 200.0,
                    w: 50.0,
                    h: 50.0,
                },
            ),
        ];
        assert_eq!(neighbour(&rs, id(1), Side::Right), Some(id(3)));
        // With no overlapping candidate, the nearest edge still counts.
        assert_eq!(
            neighbour(
                &rs[..1].iter().cloned().chain([rs[4]]).collect::<Vec<_>>(),
                id(1),
                Side::Right
            ),
            Some(id(5))
        );
    }

    fn outer_of(rs: &[(SessionId, Rect)], n: u64) -> Rect {
        rs.iter().find(|(i, _)| *i == id(n)).unwrap().1
    }

    #[test]
    fn divider_beside_in_a_main_stack() {
        let n = build(Preset::MainStack, &tabs(3), None, 3).unwrap();
        let a = area(1000.0, 800.0);
        let (rs, ds) = (rects(&n, a, 4.0), dividers(&n, a, 4.0));
        let at = |pane: u64, side| divider_beside(&ds, outer_of(&rs, pane), side);
        assert_eq!(at(1, Side::Right).map(|d| d.path.len()), Some(0));
        assert_eq!(at(2, Side::Left).map(|d| d.path.len()), Some(0));
        assert_eq!(at(3, Side::Left).map(|d| d.path.len()), Some(0));
        assert_eq!(
            at(2, Side::Down).map(|d| (d.path.clone(), d.axis)),
            Some((vec![1], Axis::Column))
        );
        assert_eq!(at(3, Side::Up).map(|d| d.path.clone()), Some(vec![1]));
        assert!(at(1, Side::Left).is_none());
        assert!(at(1, Side::Up).is_none() && at(1, Side::Down).is_none());
        assert!(at(2, Side::Up).is_none() && at(3, Side::Down).is_none());
        assert!(at(2, Side::Right).is_none() && at(3, Side::Right).is_none());
    }

    #[test]
    fn divider_beside_in_a_grid_picks_the_pane_s_own_row() {
        let n = grid2x2();
        let a = area(1000.0, 800.0);
        let (rs, ds) = (rects(&n, a, 4.0), dividers(&n, a, 4.0));
        let at = |pane: u64, side| {
            divider_beside(&ds, outer_of(&rs, pane), side).map(|d| d.path.clone())
        };
        assert_eq!(at(1, Side::Right), Some(vec![0]));
        assert_eq!(at(2, Side::Left), Some(vec![0]));
        assert_eq!(at(3, Side::Right), Some(vec![1]));
        assert_eq!(at(4, Side::Left), Some(vec![1]));
        for p in [1, 2] {
            assert_eq!(at(p, Side::Down), Some(vec![]));
        }
        for p in [3, 4] {
            assert_eq!(at(p, Side::Up), Some(vec![]));
        }
        assert_eq!(at(1, Side::Left), None);
        assert_eq!(at(2, Side::Right), None);
        assert_eq!(at(3, Side::Down), None);
        assert_eq!(at(4, Side::Up).map(|p| p.len()), Some(0));
    }

    #[test]
    fn divider_beside_works_without_a_gap_and_prefers_the_innermost() {
        // 1 | (2 / (3 | 4)): pane 3's right side is the inner Row divider, pane 4's left too.
        let inner = node(Axis::Row, vec![leaf(3), leaf(4)], vec![0.5; 2]);
        let right = node(Axis::Column, vec![leaf(2), inner], vec![0.5; 2]);
        let n = node(Axis::Row, vec![leaf(1), right], vec![0.5; 2]);
        let a = area(1000.0, 400.0);
        let (rs, ds) = (rects(&n, a, 0.0), dividers(&n, a, 0.0));
        let at = |pane: u64, side| {
            divider_beside(&ds, outer_of(&rs, pane), side).map(|d| d.path.clone())
        };
        assert_eq!(at(3, Side::Right), Some(vec![1, 1]));
        assert_eq!(at(4, Side::Left), Some(vec![1, 1]));
        assert_eq!(at(3, Side::Left), Some(vec![]));
        assert_eq!(at(1, Side::Right), Some(vec![]));
    }

    #[test]
    fn a_key_step_moves_the_divider_by_the_expected_pixels() {
        let cell = (9.0, 18.0);
        assert_eq!(key_step(Side::Right, cell), 18.0);
        assert_eq!(key_step(Side::Left, cell), -18.0);
        assert_eq!(key_step(Side::Down, cell), 18.0);
        assert_eq!(key_step(Side::Up, cell), -18.0);

        let n = build(Preset::Columns, &tabs(2), None, 2).unwrap();
        let a = area(1000.0, 300.0);
        let min = (20.0, 5.0);
        let right = move_divider(n.clone(), &[], 0, key_step(Side::Right, cell), a, 0.0, min);
        assert_eq!(width_of(&rects(&right, a, 0.0), 1), 518.0);
        let left = move_divider(n, &[], 0, key_step(Side::Left, cell), a, 0.0, min);
        assert_eq!(width_of(&rects(&left, a, 0.0), 1), 482.0);

        let col = build(Preset::Grid, &tabs(3), None, 3).unwrap();
        let a = area(1000.0, 400.0);
        let down = move_divider(col, &[], 0, key_step(Side::Down, cell), a, 0.0, min);
        let h = |n: u64| outer_of(&rects(&down, a, 0.0), n).h;
        assert_eq!((h(1), h(3)), (218.0, 182.0));
    }

    fn grid2x2() -> Node {
        build(Preset::Grid, &tabs(4), None, 4).unwrap()
    }

    #[test]
    fn dock_on_an_edge_moves_the_source_beside_the_target() {
        // 1 2 / 3 4: take 4 and put it left of 1.
        let t = dock(grid2x2(), id(4), id(1), DropZone::Edge(Side::Left));
        assert_eq!(leaves(&t), vec![id(4), id(1), id(2), id(3)]);
        let Node::Split { axis, children, .. } = &t else {
            panic!("a split")
        };
        assert_eq!((*axis, children.len()), (Axis::Column, 2));
        assert_eq!(leaves(&children[0]), vec![id(4), id(1), id(2)]);
        // Below 2 splits 2's cell vertically.
        let t = dock(grid2x2(), id(3), id(2), DropZone::Edge(Side::Down));
        assert_eq!(leaves(&t), vec![id(1), id(2), id(3), id(4)]);
        assert!(t != grid2x2());
    }

    #[test]
    fn dock_in_the_centre_swaps_two_panes() {
        let t = dock(grid2x2(), id(1), id(4), DropZone::Centre);
        assert_eq!(leaves(&t), vec![id(4), id(2), id(3), id(1)]);
    }

    #[test]
    fn dock_of_a_hidden_tab_adds_it_or_takes_a_place() {
        let t = dock(grid2x2(), id(9), id(2), DropZone::Edge(Side::Right));
        assert_eq!(leaves(&t), vec![id(1), id(2), id(9), id(3), id(4)]);
        let t = dock(grid2x2(), id(9), id(2), DropZone::Centre);
        assert_eq!(leaves(&t), vec![id(1), id(9), id(3), id(4)]);
    }

    #[test]
    fn dock_on_itself_or_on_a_stranger_changes_nothing() {
        for (s, t) in [(1, 1), (1, 9)] {
            let tree = dock(grid2x2(), id(s), id(t), DropZone::Edge(Side::Up));
            assert_eq!(tree, grid2x2());
        }
    }

    #[test]
    fn drop_target_skips_the_source_pane() {
        let rs = rects(&grid2x2(), area(808.0, 408.0), 8.0);
        let centre = |n: u64| {
            let r = rs.iter().find(|(i, _)| *i == id(n)).unwrap().1;
            (r.x + r.w / 2.0, r.y + r.h / 2.0)
        };
        let (x, y) = centre(2);
        assert_eq!(
            drop_target(&rs, id(1), x, y),
            Some((id(2), DropZone::Centre))
        );
        let (x, y) = centre(1);
        assert_eq!(drop_target(&rs, id(1), x, y), None);
        assert_eq!(drop_target(&rs, id(1), 5000.0, 5000.0), None);
    }

    #[test]
    fn drop_zone_bands() {
        let p = Rect {
            x: 100.0,
            y: 100.0,
            w: 400.0,
            h: 200.0,
        };
        assert_eq!(drop_zone(p, 110.0, 200.0), Some(DropZone::Edge(Side::Left)));
        assert_eq!(
            drop_zone(p, 490.0, 200.0),
            Some(DropZone::Edge(Side::Right))
        );
        assert_eq!(drop_zone(p, 300.0, 110.0), Some(DropZone::Edge(Side::Up)));
        assert_eq!(drop_zone(p, 300.0, 290.0), Some(DropZone::Edge(Side::Down)));
        assert_eq!(drop_zone(p, 300.0, 200.0), Some(DropZone::Centre));
        assert_eq!(drop_zone(p, 99.0, 200.0), None);
        assert_eq!(drop_zone(p, 500.0, 200.0), None);
        assert_eq!(drop_zone(p, 300.0, 300.0), None);
    }

    #[test]
    fn drop_zone_corner_picks_closer_band() {
        let p = Rect {
            x: 0.0,
            y: 0.0,
            w: 400.0,
            h: 200.0,
        };
        // 10 px from the left (band 100) and 40 px from the top (band 50): left is closer.
        assert_eq!(drop_zone(p, 10.0, 40.0), Some(DropZone::Edge(Side::Left)));
        // 90 px from the left (0.9 of band) and 5 px from the top (0.1 of band): top.
        assert_eq!(drop_zone(p, 90.0, 5.0), Some(DropZone::Edge(Side::Up)));
    }

    #[test]
    fn layout_serde_round_trip() {
        let layout = Layout {
            preset: Preset::MainStack,
            custom: true,
            root: build(Preset::MainStack, &tabs(4), None, 4),
        };
        let json = serde_json::to_string(&layout).unwrap();
        let back: Layout = serde_json::from_str(&json).unwrap();
        assert_eq!(back, layout);
        let empty: Layout =
            serde_json::from_str(&serde_json::to_string(&Layout::default()).unwrap()).unwrap();
        assert_eq!(empty, Layout::default());
    }
}
