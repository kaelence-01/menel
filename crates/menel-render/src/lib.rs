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
mod layout;
mod rect_pipeline;
mod renderer;
mod types;

pub use layout::{bg_runs, fit_with_ellipsis, text_spans};
pub use menel_core::grid::{GridSnapshot, Rgb};
pub use renderer::{OffscreenRenderer, Renderer};
pub use types::{FontRole, Frame, GridLayer, Rect, RectPrim, RenderError, Rgba, TextRun};
