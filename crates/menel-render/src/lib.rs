//! MENEL GPU renderer (ADR-0004): draws a [`Frame`] of rectangles, text runs and terminal grids
//! with `wgpu` and `glyphon`.
//!
//! This is the only crate that depends on `wgpu` and `glyphon`. It knows nothing about windows:
//! [`Renderer`] draws into a surface the caller provides, and [`OffscreenRenderer`] draws into a
//! texture (self-test and tests). All coordinates are physical pixels.
//!
//! Colour handling: the surface format is non-sRGB when the platform offers one and glyphon runs
//! in `ColorMode::Web`, so palette hex values reach the screen unchanged.

#![forbid(unsafe_code)]

mod engine;
mod fonts;
mod icon_pipeline;
pub mod icons;
mod layout;
mod rect_pipeline;
mod renderer;
mod types;

pub use icons::encode_png;
pub use layout::{bg_runs, fit_with_ellipsis, text_spans};
pub use menel_core::grid::{GridSnapshot, Rgb};
pub use renderer::{OffscreenRenderer, Renderer};
pub use types::{
    Border, FontRole, FontWeight, Frame, GridLayer, Icon, IconPrim, Layer, Rect, RectPrim,
    RenderError, Rgba, TextRun,
};
