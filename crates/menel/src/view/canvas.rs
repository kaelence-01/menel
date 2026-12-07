//! Small drawing helper that accumulates a frame, hit regions and measures text.

use menel_render::{
    Border, FontRole, FontWeight, Frame, Icon, IconPrim, Rect, RectPrim, Rgba, TextRun,
    fit_with_ellipsis,
};

use super::theme::size;
use super::vm::{Hit, HitRegion};

/// Text measuring callback: `(text, size_px, role, weight, tracking_em) -> width_px`.
pub(crate) type Measure<'a> = dyn FnMut(&str, f32, FontRole, FontWeight, f32) -> f32 + 'a;

/// Style of one text run; `size` is in logical px, `tracking` in em. The roles are
/// `theme::text`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Style {
    pub color: Rgba,
    pub size: f32,
    pub role: FontRole,
    pub weight: FontWeight,
    pub tracking: f32,
}

impl Style {
    pub(crate) const fn new(size: f32, role: FontRole, weight: FontWeight, color: Rgba) -> Self {
        Self {
            color,
            size,
            role,
            weight,
            tracking: 0.0,
        }
    }

    pub(crate) const fn tracked(self, em: f32) -> Self {
        Self {
            tracking: em,
            ..self
        }
    }

    pub(crate) const fn color(self, color: Rgba) -> Self {
        Self { color, ..self }
    }
}

/// Builds the frame.
pub(crate) struct Canvas<'a> {
    pub frame: Frame,
    pub hits: Vec<HitRegion>,
    pub scale: f32,
    measure: &'a mut Measure<'a>,
    /// Fills, icons and text go to `frame.popup`, over the terminals.
    popup: bool,
}

/// A rectangle from its parts.
pub(crate) fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}

impl<'a> Canvas<'a> {
    pub(crate) fn new(scale: f32, clear: Rgba, measure: &'a mut Measure<'a>) -> Self {
        Self {
            frame: Frame {
                clear,
                ..Frame::default()
            },
            hits: Vec::new(),
            scale,
            measure,
            popup: false,
        }
    }

    /// Draws what follows over the terminal grids (palette, search bar) until `false`.
    pub(crate) fn set_popup(&mut self, on: bool) {
        self.popup = on;
    }

    fn rects(&mut self) -> &mut Vec<RectPrim> {
        if self.popup {
            &mut self.frame.popup.rects
        } else {
            &mut self.frame.rects
        }
    }

    /// Logical px to physical px, rounded.
    pub(crate) fn px(&self, v: f32) -> f32 {
        super::geometry::px(v, self.scale)
    }

    pub(crate) fn fill(&mut self, r: Rect, color: Rgba, radius: f32) {
        let radius = self.px(radius);
        self.rects().push(RectPrim {
            rect: r,
            color,
            radius,
            border: None,
        });
    }

    /// `fill` with a `theme::size::BORDER` border in `border`, following `radius` (logical px).
    pub(crate) fn fill_bordered(&mut self, r: Rect, fill: Rgba, radius: f32, border: Rgba) {
        let radius = self.px(radius);
        let width = self.px(size::BORDER);
        self.rects().push(RectPrim {
            rect: r,
            color: fill,
            radius,
            border: Some(Border {
                width,
                color: border,
            }),
        });
    }

    /// A rounded outline `width` logical px thick, drawn on top of everything (focus ring).
    pub(crate) fn ring(&mut self, r: Rect, color: Rgba, radius: f32, width: f32) {
        let radius = self.px(radius);
        let width = self.px(width);
        self.frame.overlay.push(RectPrim {
            rect: r,
            color: color.with_alpha(0),
            radius,
            border: Some(Border { width, color }),
        });
    }

    /// `r` is already in physical px.
    pub(crate) fn icon(&mut self, r: Rect, icon: Icon, color: Rgba) {
        let prim = IconPrim {
            rect: r,
            icon,
            color,
        };
        if self.popup {
            self.frame.popup.icons.push(prim);
        } else {
            self.frame.icons.push(prim);
        }
    }

    pub(crate) fn hit(&mut self, rect: Rect, hit: Hit) {
        self.hits.push(HitRegion { rect, hit });
    }

    /// Width of `text` in physical px.
    pub(crate) fn width(&mut self, text: &str, st: Style) -> f32 {
        let size = self.px(st.size);
        (self.measure)(text, size, st.role, st.weight, st.tracking)
    }

    /// Draws one line of text with its left edge at `x`, vertically centred on `cy`. Returns the
    /// width of the text actually drawn.
    pub(crate) fn text(
        &mut self,
        x: f32,
        cy: f32,
        text: &str,
        st: Style,
        max_w: Option<f32>,
    ) -> f32 {
        let size = self.px(st.size);
        let shown = match max_w {
            Some(m) => {
                let m = m.max(0.0);
                fit_with_ellipsis(text, m, |t| {
                    (self.measure)(t, size, st.role, st.weight, st.tracking)
                })
            }
            None => text.to_string(),
        };
        let w = (self.measure)(&shown, size, st.role, st.weight, st.tracking);
        let run = TextRun {
            x,
            y: cy - size * 0.6,
            text: shown,
            color: st.color,
            size,
            role: st.role,
            weight: st.weight,
            tracking: st.tracking,
            max_width: max_w,
        };
        if self.popup {
            self.frame.popup.texts.push(run);
        } else {
            self.frame.texts.push(run);
        }
        w
    }

    /// Draws text whose right edge is at `right`. Returns the left edge.
    pub(crate) fn text_right(&mut self, right: f32, cy: f32, text: &str, st: Style) -> f32 {
        let w = self.width(text, st);
        self.text(right - w, cy, text, st, None);
        right - w
    }

    /// Draws text centred horizontally in `[x, x + w]`.
    pub(crate) fn text_centred(&mut self, x: f32, w: f32, cy: f32, text: &str, st: Style) {
        let tw = self.width(text, st);
        self.text(x + ((w - tw) / 2.0).max(0.0), cy, text, st, Some(w));
    }
}
