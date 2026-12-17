//! ADR-0020 gate: a bare window with an app-drawn title bar, to check on Windows 11 that the
//! patched hit test keeps the snap layouts flyout, native dragging and edge resizing.
//!
//! `cargo build -p menel-window --example caption_spike --target x86_64-pc-windows-gnu --release`
//!
//! The bar: a drag area, a fake tab (a client area: clicking it must not drag), the free drag
//! space, and minimise / maximise / close at the right. The checks are listed in the window.

use std::sync::Arc;

use menel_render::{
    Border, FontRole, FontWeight, Frame, Rect as RRect, RectPrim, Renderer, Rgba, TextRun,
};
use menel_window::{CaptionRegions, Rect, TitleBar};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::window::{Window, WindowId};

const VOID: Rgba = Rgba::hex(0x101113);
const OBSIDIAN: Rgba = Rgba::hex(0x17191C);
const NEBULA: Rgba = Rgba::hex(0x22262B);
const STAR: Rgba = Rgba::hex(0xE5E7EB);
const SILVER: Rgba = Rgba::hex(0xA1A6AD);
const CYAN: Rgba = Rgba::hex(0x22D3EE);
const CLOSE_RED: Rgba = Rgba::hex(0xC42B1C);

/// Logical px, as ADR-0020 sets them.
const BAR_H: f32 = 36.0;
const BUTTON_W: f32 = 46.0;
const RESIZE_BAND: f32 = 6.0;
const BRAND_W: f32 = 120.0;
const TAB_W: f32 = 180.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Part {
    Tab,
    Minimize,
    Maximize,
    Close,
}

struct Layout {
    bar: RRect,
    brand: RRect,
    tab: RRect,
    free: RRect,
    min: RRect,
    max: RRect,
    close: RRect,
}

fn layout(w: f32, s: f32) -> Layout {
    let (h, bw) = (BAR_H * s, BUTTON_W * s);
    let close = RRect {
        x: w - bw,
        y: 0.0,
        w: bw,
        h,
    };
    let max = RRect {
        x: w - 2.0 * bw,
        ..close
    };
    let min = RRect {
        x: w - 3.0 * bw,
        ..close
    };
    let brand = RRect {
        x: 0.0,
        y: 0.0,
        w: BRAND_W * s,
        h,
    };
    let tab = RRect {
        x: brand.w,
        y: 0.0,
        w: TAB_W * s,
        h,
    };
    let free_x = tab.x + tab.w;
    let free = RRect {
        x: free_x,
        y: 0.0,
        w: (min.x - free_x).max(0.0),
        h,
    };
    Layout {
        bar: RRect {
            x: 0.0,
            y: 0.0,
            w,
            h,
        },
        brand,
        tab,
        free,
        min,
        max,
        close,
    }
}

fn r(v: RRect) -> Rect {
    Rect {
        x: v.x,
        y: v.y,
        w: v.w,
        h: v.h,
    }
}

struct Spike {
    window: Option<Arc<Window>>,
    renderer: Option<Renderer>,
    size: (u32, u32),
    cursor: Option<(f32, f32)>,
    pressed: Option<Part>,
    tab_clicks: u32,
    log: Vec<String>,
}

impl Spike {
    fn scale(&self) -> f32 {
        self.window
            .as_ref()
            .map_or(1.0, |w| w.scale_factor() as f32)
    }

    fn part_at(&self, l: &Layout) -> Option<Part> {
        let (x, y) = self.cursor?;
        [
            (l.tab, Part::Tab),
            (l.min, Part::Minimize),
            (l.max, Part::Maximize),
            (l.close, Part::Close),
        ]
        .into_iter()
        .find(|(rect, _)| rect.contains(x, y))
        .map(|(_, p)| p)
    }

    fn send_regions(&self) {
        let Some(window) = &self.window else { return };
        let s = self.scale();
        let l = layout(self.size.0 as f32, s);
        let regions = CaptionRegions {
            drag: vec![r(l.brand), r(l.free)],
            maximize: Some(r(l.max)),
            resize_band: RESIZE_BAND * s,
        };
        menel_window::set_caption_regions(window, TitleBar::Integrated, Some(&regions));
    }

    fn note(&mut self, line: String) {
        self.log.push(line);
        if self.log.len() > 8 {
            self.log.remove(0);
        }
    }

    fn draw(&mut self) {
        let s = self.scale();
        let (w, h) = (self.size.0 as f32, self.size.1 as f32);
        let l = layout(w, s);
        let hover = self.part_at(&l);
        let maximized = self.window.as_ref().is_some_and(|w| w.is_maximized());
        let mut f = Frame {
            clear: VOID,
            ..Frame::default()
        };
        let fill = |rect: RRect, color: Rgba| RectPrim {
            rect,
            color,
            radius: 0.0,
            border: None,
        };
        f.rects.push(fill(l.bar, VOID));
        f.rects.push(fill(l.free, OBSIDIAN));
        let tab_fill = if hover == Some(Part::Tab) {
            NEBULA
        } else {
            OBSIDIAN
        };
        f.rects.push(fill(l.tab, tab_fill));
        for (part, rect) in [
            (Part::Minimize, l.min),
            (Part::Maximize, l.max),
            (Part::Close, l.close),
        ] {
            if hover == Some(part) {
                f.rects.push(fill(
                    rect,
                    if part == Part::Close {
                        CLOSE_RED
                    } else {
                        NEBULA
                    },
                ));
            }
        }
        let text = |x: f32, y: f32, t: &str, color: Rgba, size: f32| TextRun {
            x,
            y,
            text: t.to_owned(),
            color,
            size: size * s,
            role: FontRole::Ui,
            weight: FontWeight::Regular,
            tracking: 0.0,
            max_width: None,
        };
        let line = 13.0 * s;
        let mid = (l.bar.h - line) / 2.0;
        f.texts
            .push(text(12.0 * s, mid, "MENEL (drag)", SILVER, 13.0));
        f.texts.push(text(
            l.tab.x + 12.0 * s,
            mid,
            &format!("tab: click me ({})", self.tab_clicks),
            STAR,
            13.0,
        ));
        f.texts.push(text(
            l.free.x + 12.0 * s,
            mid,
            "free space (drag)",
            SILVER,
            13.0,
        ));
        // Glyphs from rects: minimise a line, maximise a square, restore two squares.
        let g = 10.0 * s;
        let cx = |rect: RRect| rect.x + (rect.w - g) / 2.0;
        let cy = (l.bar.h - g) / 2.0;
        f.rects.push(fill(
            RRect {
                x: cx(l.min),
                y: cy + g / 2.0,
                w: g,
                h: s.max(1.0),
            },
            SILVER,
        ));
        let outline = |rect: RRect| RectPrim {
            rect,
            color: Rgba { a: 0, ..VOID },
            radius: 0.0,
            border: Some(Border {
                width: s.max(1.0),
                color: SILVER,
            }),
        };
        if maximized {
            let o = 2.0 * s;
            f.overlay.push(outline(RRect {
                x: cx(l.max) + o,
                y: cy - o,
                w: g,
                h: g,
            }));
            f.overlay.push(fill(
                RRect {
                    x: cx(l.max),
                    y: cy,
                    w: g,
                    h: g,
                },
                if hover == Some(Part::Maximize) {
                    NEBULA
                } else {
                    VOID
                },
            ));
            f.overlay.push(outline(RRect {
                x: cx(l.max),
                y: cy,
                w: g,
                h: g,
            }));
        } else {
            f.overlay.push(outline(RRect {
                x: cx(l.max),
                y: cy,
                w: g,
                h: g,
            }));
        }
        f.texts
            .push(text(cx(l.close), mid - 2.0 * s, "×", STAR, 16.0));

        let checks = [
            "ADR-0020 caption spike: check on Windows 11, at 100 % and 150 %, on two monitors.",
            "1. Hover the maximise button: the snap layouts flyout opens. A click maximises / restores.",
            "2. Drag MENEL or the free space; double-click it; right-click it (system menu);",
            "   Win+Arrow; resize from every edge and corner (not when maximised).",
            "   Clicking the tab must NOT drag the window, and its counter must go up.",
            "3. Drag the window between the two monitors: no bouncing, no shrinking.",
            "4. Maximised: the window fills the work area; an auto-hidden taskbar still shows.",
        ];
        let mut y = l.bar.h + 24.0 * s;
        for c in checks {
            f.texts.push(text(24.0 * s, y, c, STAR, 14.0));
            y += 22.0 * s;
        }
        y += 12.0 * s;
        let status = format!(
            "scale {:.2} · size {}×{} · maximised {} · hover {:?}",
            s, self.size.0, self.size.1, maximized, hover
        );
        f.texts.push(text(24.0 * s, y, &status, CYAN, 13.0));
        y += 22.0 * s;
        for entry in &self.log {
            f.texts.push(text(24.0 * s, y, entry, SILVER, 12.0));
            y += 18.0 * s;
        }
        let _ = h;
        if let Some(renderer) = &mut self.renderer
            && let Err(e) = renderer.render(&f)
        {
            eprintln!("caption_spike: render failed: {e:?}");
        }
    }
}

impl ApplicationHandler for Spike {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("MENEL caption spike")
            .with_inner_size(LogicalSize::new(1100.0, 640.0));
        let attrs = menel_window::attributes(attrs, TitleBar::Integrated);
        let window = Arc::new(event_loop.create_window(attrs).expect("window"));
        let size = window.inner_size();
        self.size = (size.width.max(1), size.height.max(1));
        self.renderer =
            Some(Renderer::new(window.clone(), self.size.0, self.size.1).expect("renderer"));
        self.window = Some(window);
        self.send_regions();
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                self.size = (size.width.max(1), size.height.max(1));
                if let Some(renderer) = &mut self.renderer {
                    renderer.resize(self.size.0, self.size.1);
                }
                self.send_regions();
                self.request();
            }
            WindowEvent::ScaleFactorChanged { .. } => {
                self.note(format!("scale factor changed to {:.2}", self.scale()));
                self.send_regions();
                self.request();
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = Some((position.x as f32, position.y as f32));
                self.request();
            }
            WindowEvent::CursorLeft { .. } => {
                self.cursor = None;
                self.request();
            }
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => {
                let l = layout(self.size.0 as f32, self.scale());
                let part = self.part_at(&l);
                match state {
                    ElementState::Pressed => self.pressed = part,
                    ElementState::Released => {
                        if part.is_some() && part == self.pressed {
                            self.click(event_loop, part.unwrap_or(Part::Tab));
                        }
                        self.pressed = None;
                    }
                }
                self.request();
            }
            WindowEvent::RedrawRequested => self.draw(),
            _ => {}
        }
    }
}

impl Spike {
    fn request(&self) {
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }

    fn click(&mut self, event_loop: &ActiveEventLoop, part: Part) {
        let Some(window) = self.window.clone() else {
            return;
        };
        self.note(format!("click: {part:?}"));
        match part {
            Part::Tab => self.tab_clicks += 1,
            Part::Minimize => window.set_minimized(true),
            Part::Maximize => window.set_maximized(!window.is_maximized()),
            Part::Close => event_loop.exit(),
        }
    }
}

fn main() {
    let event_loop = EventLoop::new().expect("event loop");
    let mut spike = Spike {
        window: None,
        renderer: None,
        size: (1, 1),
        cursor: None,
        pressed: None,
        tab_clicks: 0,
        log: Vec::new(),
    };
    event_loop.run_app(&mut spike).expect("run");
}
