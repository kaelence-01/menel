//! Public data types of the renderer.

use std::fmt;
use std::sync::Arc;

use menel_core::grid::{GridSnapshot, Rgb};

/// A colour with alpha, 8 bits per channel (non-premultiplied).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rgba {
    /// Red.
    pub r: u8,
    /// Green.
    pub g: u8,
    /// Blue.
    pub b: u8,
    /// Alpha (255 = opaque).
    pub a: u8,
}

impl Rgba {
    /// Builds an opaque colour from `0xRRGGBB`.
    pub const fn hex(v: u32) -> Self {
        Self {
            r: (v >> 16) as u8,
            g: (v >> 8) as u8,
            b: v as u8,
            a: 255,
        }
    }

    /// The same colour with another alpha.
    pub const fn with_alpha(self, a: u8) -> Self {
        Self { a, ..self }
    }
}

impl From<Rgb> for Rgba {
    fn from(c: Rgb) -> Self {
        Self {
            r: c.r,
            g: c.g,
            b: c.b,
            a: 255,
        }
    }
}

/// An axis-aligned rectangle in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    /// Left edge.
    pub x: f32,
    /// Top edge.
    pub y: f32,
    /// Width.
    pub w: f32,
    /// Height.
    pub h: f32,
}

impl Rect {
    /// Whether the point lies inside (left/top inclusive, right/bottom exclusive).
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

/// A filled rectangle, optionally with rounded corners.
#[derive(Debug, Clone, PartialEq)]
pub struct RectPrim {
    /// Position and size.
    pub rect: Rect,
    /// Fill colour.
    pub color: Rgba,
    /// Corner radius in pixels (0 = square corners).
    pub radius: f32,
}

/// Which font family a text run uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FontRole {
    /// The monospace family (terminal text).
    Mono,
    /// The UI family (chrome).
    Ui,
}

/// One line of chrome text.
#[derive(Debug, Clone, PartialEq)]
pub struct TextRun {
    /// Left edge of the line.
    pub x: f32,
    /// Top edge of the line.
    pub y: f32,
    /// The text, a single line.
    pub text: String,
    /// Text colour.
    pub color: Rgba,
    /// Font size in physical pixels.
    pub size: f32,
    /// Font family role.
    pub role: FontRole,
    /// Bold weight.
    pub bold: bool,
    /// When the text is wider, it is cut and ends with `…`.
    pub max_width: Option<f32>,
}

/// A terminal screen to draw.
#[derive(Debug, Clone, PartialEq)]
pub struct GridLayer {
    /// Identifies the session; the row cache is kept per id.
    pub id: u64,
    /// Top-left corner of cell (0, 0).
    pub origin: (f32, f32),
    /// What to draw.
    pub grid: Arc<GridSnapshot>,
    /// Font size in physical pixels.
    pub font_size: f32,
    /// Without focus a block cursor is drawn hollow.
    pub focused: bool,
    /// Cursor colour.
    pub cursor_color: Rgba,
    /// Nothing is drawn outside this rectangle.
    pub clip: Rect,
}

/// Everything to draw in one frame, back to front: `rects`, `grids`, `texts`, `overlay`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Frame {
    /// Clear colour.
    pub clear: Rgba,
    /// Chrome backgrounds.
    pub rects: Vec<RectPrim>,
    /// Terminal grids (cell backgrounds, text, decorations, cursor).
    pub grids: Vec<GridLayer>,
    /// Chrome text.
    pub texts: Vec<TextRun>,
    /// On top of everything (focus borders, badges).
    pub overlay: Vec<RectPrim>,
}

impl Default for Rgba {
    fn default() -> Self {
        Self::hex(0)
    }
}

/// Why the renderer could not start or draw.
#[derive(Debug)]
pub enum RenderError {
    /// No suitable GPU adapter (not even a fallback one).
    NoAdapter(String),
    /// Surface creation, configuration or presentation failed.
    Surface(String),
    /// Device creation, command submission or readback failed.
    Device(String),
}

impl fmt::Display for RenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoAdapter(m) => write!(f, "no GPU adapter: {m}"),
            Self::Surface(m) => write!(f, "surface error: {m}"),
            Self::Device(m) => write!(f, "device error: {m}"),
        }
    }
}

impl std::error::Error for RenderError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgba_hex_and_alpha() {
        let c = Rgba::hex(0xE3B55B);
        assert_eq!((c.r, c.g, c.b, c.a), (0xE3, 0xB5, 0x5B, 255));
        assert_eq!(c.with_alpha(10).a, 10);
        assert_eq!(Rgba::from(Rgb::hex(0x010203)), Rgba::hex(0x010203));
    }

    #[test]
    fn rect_contains_is_half_open() {
        let r = Rect {
            x: 10.0,
            y: 10.0,
            w: 5.0,
            h: 5.0,
        };
        assert!(r.contains(10.0, 10.0));
        assert!(r.contains(14.9, 14.9));
        assert!(!r.contains(15.0, 12.0));
        assert!(!r.contains(9.9, 12.0));
    }
}
