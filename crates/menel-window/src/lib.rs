//! Window frame and title bar integration (ADR-0020). All OS-specific window code lives here.

use winit::window::{Theme, Window, WindowAttributes};

/// Which frame the window has. ADR-0020.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TitleBar {
    Integrated,
    Native,
}

impl TitleBar {
    /// `Integrated` on Windows and macOS, `Native` elsewhere.
    pub fn platform_default() -> Self {
        if cfg!(any(target_os = "windows", target_os = "macos")) {
            Self::Integrated
        } else {
            Self::Native
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "integrated" => Some(Self::Integrated),
            "native" => Some(Self::Native),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Integrated => "integrated",
            Self::Native => "native",
        }
    }
}

/// A rectangle of the client area in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// The app-drawn title bar's regions, physical pixels of the client area.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CaptionRegions {
    pub drag: Vec<Rect>,
    pub maximize: Option<Rect>,
    /// Physical pixels; 0 for none.
    pub resize_band: f32,
}

/// Logical px the macOS traffic lights take at the left of an integrated bar.
pub const TRAFFIC_LIGHTS_W: f32 = 78.0;

/// Integer rectangle `(x, y, width, height)` that covers `r`: origin floored, far edges ceiled.
/// NaN or negative sizes give a zero size.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn int_rect(r: Rect) -> (i32, i32, u32, u32) {
    if r.x.is_nan() || r.y.is_nan() || r.w.is_nan() || r.h.is_nan() || r.w < 0.0 || r.h < 0.0 {
        return (r.x.floor() as i32, r.y.floor() as i32, 0, 0);
    }
    let (x, y) = (r.x.floor(), r.y.floor());
    let w = ((r.x + r.w).ceil() - x).max(0.0);
    let h = ((r.y + r.h).ceil() - y).max(0.0);
    (x as i32, y as i32, w as u32, h as u32)
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn int_band(px: f32) -> u32 {
    px.round().max(0.0) as u32
}

/// `attrs` with the frame for `bar`; always dark.
pub fn attributes(attrs: WindowAttributes, bar: TitleBar) -> WindowAttributes {
    let attrs = attrs.with_theme(Some(Theme::Dark));
    match bar {
        TitleBar::Integrated => integrated(attrs),
        TitleBar::Native => attrs,
    }
}

#[cfg(target_os = "windows")]
fn integrated(attrs: WindowAttributes) -> WindowAttributes {
    use winit::platform::windows::{Color, WindowAttributesExtWindows};
    attrs
        .with_decorations(false)
        .with_undecorated_shadow(true)
        .with_border_color(Some(Color::from_rgb(0x22, 0x26, 0x2B)))
}

#[cfg(target_os = "macos")]
fn integrated(attrs: WindowAttributes) -> WindowAttributes {
    use winit::platform::macos::WindowAttributesExtMacOS;
    attrs
        .with_titlebar_transparent(true)
        .with_title_hidden(true)
        .with_fullsize_content_view(true)
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn integrated(attrs: WindowAttributes) -> WindowAttributes {
    attrs
}

/// Sends the regions to the window (Windows + Integrated only; `None` clears them).
pub fn set_caption_regions(window: &Window, bar: TitleBar, regions: Option<&CaptionRegions>) {
    if bar == TitleBar::Integrated {
        send_regions(window, regions);
    }
}

#[cfg(target_os = "windows")]
fn send_regions(window: &Window, regions: Option<&CaptionRegions>) {
    use winit::platform::windows::{CaptionRect, CaptionRegions as Wire, WindowExtWindows};
    let rect = |r: Rect| {
        let (x, y, width, height) = int_rect(r);
        CaptionRect {
            x,
            y,
            width,
            height,
        }
    };
    window.set_caption_regions(regions.map(|r| Wire {
        drag: r.drag.iter().copied().map(rect).collect(),
        maximize: r.maximize.map(rect),
        resize_band: int_band(r.resize_band),
    }));
}

#[cfg(not(target_os = "windows"))]
fn send_regions(_window: &Window, _regions: Option<&CaptionRegions>) {}

/// MENEL draws minimise/maximise/close: Integrated on Windows.
pub fn draws_caption_buttons(bar: TitleBar) -> bool {
    bar == TitleBar::Integrated && cfg!(target_os = "windows")
}

/// The app must call `Window::drag_window` itself on a press in a drag region: Integrated on
/// macOS. On Windows the patched hit test already makes them a native caption.
pub fn app_starts_drag(bar: TitleBar) -> bool {
    bar == TitleBar::Integrated && cfg!(target_os = "macos")
}

/// Logical px to leave free at the left of the bar.
pub fn leading_inset(bar: TitleBar) -> f32 {
    if bar == TitleBar::Integrated && cfg!(target_os = "macos") {
        TRAFFIC_LIGHTS_W
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }

    #[test]
    fn parse_round_trip() {
        for bar in [TitleBar::Integrated, TitleBar::Native] {
            assert_eq!(TitleBar::parse(bar.as_str()), Some(bar));
        }
        for s in ["Integrated", "NATIVE", "", "x", " native"] {
            assert_eq!(TitleBar::parse(s), None, "{s:?}");
        }
    }

    #[test]
    fn rect_covers_fractional() {
        assert_eq!(int_rect(r(10.5, 2.25, 100.0, 30.0)), (10, 2, 101, 31));
        assert_eq!(int_rect(r(0.0, 0.0, 0.0, 0.0)), (0, 0, 0, 0));
        assert_eq!(int_rect(r(4.0, 4.0, 8.0, 8.0)), (4, 4, 8, 8));
        assert_eq!(int_rect(r(-0.5, 0.0, 1.0, 1.0)), (-1, 0, 2, 1));
    }

    #[test]
    fn rect_degenerate_sizes_are_zero() {
        assert_eq!(int_rect(r(1.0, 1.0, -5.0, 3.0)), (1, 1, 0, 0));
        assert_eq!(int_rect(r(1.0, 1.0, 5.0, f32::NAN)), (1, 1, 0, 0));
        assert_eq!(int_rect(r(f32::NAN, 1.0, 5.0, 5.0)).2, 0);
    }

    #[test]
    fn band_rounds_and_clamps() {
        assert_eq!(int_band(0.0), 0);
        assert_eq!(int_band(5.4), 5);
        assert_eq!(int_band(5.5), 6);
        assert_eq!(int_band(-3.0), 0);
        assert_eq!(int_band(f32::NAN), 0);
    }

    #[test]
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    fn linux_defaults() {
        assert_eq!(TitleBar::platform_default(), TitleBar::Native);
        assert!(!draws_caption_buttons(TitleBar::Integrated));
        assert!(!app_starts_drag(TitleBar::Integrated));
        assert_eq!(leading_inset(TitleBar::Integrated), 0.0);
    }

    #[test]
    fn native_never_changes_behaviour() {
        assert!(!draws_caption_buttons(TitleBar::Native));
        assert!(!app_starts_drag(TitleBar::Native));
        assert_eq!(leading_inset(TitleBar::Native), 0.0);
    }

    #[test]
    fn attributes_build() {
        for bar in [TitleBar::Integrated, TitleBar::Native] {
            let _ = attributes(WindowAttributes::default(), bar);
        }
    }
}
