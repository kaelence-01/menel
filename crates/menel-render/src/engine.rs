//! The rendering engine shared by [`crate::Renderer`] and [`crate::OffscreenRenderer`]: device,
//! pipelines, fonts, glyph atlas and the row and chrome text caches.
//!
//! # Draw order
//!
//! glyphon's `TextRenderer::prepare` replaces its previous glyphs, and one renderer draws all of
//! its glyphs in a single call, so text cannot be interleaved with rectangles inside one
//! renderer. The frame therefore uses two `TextRenderer`s (grids, chrome) and three rectangle
//! ranges from one instance buffer, in a single render pass:
//!
//! 1. rectangles: chrome backgrounds, grid backgrounds, cell backgrounds, filled cursor
//! 2. grid text (every grid)
//! 3. grid decorations: underline, strikeout, hollow/beam/underline cursor
//! 4. chrome text
//! 5. overlay rectangles
//!
//! Grids do not overlap, so batching their layers by kind keeps the per-grid order (background,
//! then text, then decorations) correct.

use std::collections::HashMap;
use std::ops::Range;

use glyphon::{
    Attrs, Buffer, Cache, Color, ColorMode, Family, FamilyOwned, FontSystem, Metrics, Resolution,
    Shaping, SwashCache, TextArea, TextAtlas, TextBounds, TextRenderer, Viewport, Weight, Wrap,
};

use crate::fonts::{self, LINE_HEIGHT};
use crate::icon_pipeline::IconPipeline;
use crate::layout::{cursor_fg_override, fit_with_ellipsis, grid_rects, row_hash, text_spans_with};
use crate::rect_pipeline::{RectInstance, RectPipeline};
use crate::types::{FontRole, FontWeight, Frame, GridLayer, RenderError, Rgba, TextRun};
use menel_core::grid::Rgb;

// The bundled family leads each list; the system names only matter if a bundled face fails to parse.
const MONO_PREFERENCE: [&str; 5] = [
    "JetBrains Mono",
    "Cascadia Mono",
    "Consolas",
    "DejaVu Sans Mono",
    "Menlo",
];
const UI_PREFERENCE: [&str; 5] = [
    "Inter",
    "Segoe UI",
    "Ubuntu",
    "DejaVu Sans",
    "Helvetica Neue",
];
const BRAND_PREFERENCE: [&str; 6] = [
    "Space Grotesk",
    "Inter",
    "Segoe UI",
    "Ubuntu",
    "DejaVu Sans",
    "Helvetica Neue",
];

/// Cached chrome buffers are dropped all at once past this many entries.
const CHROME_CACHE_LIMIT: usize = 512;

#[derive(Hash, PartialEq, Eq)]
struct ChromeKey {
    text: String,
    size: u32,
    role: FontRole,
    weight: FontWeight,
    tracking: u32,
    max_width: Option<u32>,
}

/// Shaped rows of one grid, with the inputs they were shaped for.
#[derive(Default)]
struct GridCache {
    cols: u16,
    font_size: u32,
    cell: (u32, u32),
    rows: Vec<Option<(u64, Buffer)>>,
}

pub(crate) struct Engine {
    device: wgpu::Device,
    queue: wgpu::Queue,
    adapter_info: String,
    format: wgpu::TextureFormat,
    pub(crate) size: (u32, u32),
    rects: RectPipeline,
    icons: IconPipeline,
    popup_icons: IconPipeline,
    font_system: FontSystem,
    swash: SwashCache,
    viewport: Viewport,
    atlas: TextAtlas,
    grid_text: TextRenderer,
    chrome_text: TextRenderer,
    popup_text: TextRenderer,
    mono: FamilyOwned,
    ui: FamilyOwned,
    brand: FamilyOwned,
    cell_sizes: HashMap<u32, (f32, f32)>,
    grids: HashMap<u64, GridCache>,
    chrome: HashMap<ChromeKey, Buffer>,
}

/// Database spelling of the installed family called `name` (ASCII case-insensitive).
fn installed_family(fs: &FontSystem, name: &str) -> Option<String> {
    fs.db()
        .faces()
        .flat_map(|f| f.families.iter())
        .find(|(n, _)| n.eq_ignore_ascii_case(name))
        .map(|(n, _)| n.clone())
}

/// Picks a family name: `wanted` when installed, else the first installed `preference`.
///
/// The flag is `false` only when `wanted` was given but is not installed. A `None` family means
/// nothing matched and the caller falls back to the generic family.
fn choose_family(
    installed: &dyn Fn(&str) -> Option<String>,
    wanted: Option<&str>,
    preference: &[&str],
) -> (Option<String>, bool) {
    if let Some(name) = wanted
        && let Some(found) = installed(name)
    {
        return (Some(found), true);
    }
    let fallback = preference.iter().find_map(|name| installed(name));
    (fallback, wanted.is_none())
}

fn pick_family(
    fs: &FontSystem,
    wanted: Option<&str>,
    preference: &[&str],
    fallback: Family<'static>,
) -> (FamilyOwned, bool) {
    let (name, found) = choose_family(&|n| installed_family(fs, n), wanted, preference);
    let family = match &name {
        Some(n) => FamilyOwned::new(Family::Name(n)),
        None => FamilyOwned::new(fallback),
    };
    (family, found)
}

fn mono_attrs(family: &FamilyOwned, bold: bool, italic: bool) -> Attrs<'_> {
    let w = if bold {
        FontWeight::Bold
    } else {
        FontWeight::Regular
    };
    fonts::attrs(family, fonts::weight(FontRole::Mono, w), italic, 0.0)
}

fn build_row_buffer(
    fs: &mut FontSystem,
    mono: &FamilyOwned,
    row: &[menel_core::grid::RenderCell],
    fg_override: Option<(u16, Rgb)>,
    font_size: f32,
    cell: (f32, f32),
) -> Buffer {
    let mut buffer = Buffer::new(fs, Metrics::new(font_size, cell.1));
    buffer.set_wrap(Wrap::None);
    buffer.set_size(None, Some(cell.1));
    // Pin every glyph to the cell width so columns line up even when the cell width was rounded up.
    buffer.set_monospace_width(Some(cell.0));
    let spans = text_spans_with(row, fg_override);
    let rich: Vec<(&str, Attrs<'_>)> = spans
        .iter()
        .map(|(text, fg, bold, italic)| {
            (
                text.as_str(),
                mono_attrs(mono, *bold, *italic).color(Color::rgb(fg.r, fg.g, fg.b)),
            )
        })
        .collect();
    buffer.set_rich_text(
        rich,
        &mono_attrs(mono, false, false),
        Shaping::Advanced,
        None,
    );
    buffer.shape_until_scroll(fs, false);
    buffer
}

/// Rows of `layer` that intersect its clip rectangle.
fn visible_rows(layer: &GridLayer, ch: f32) -> Range<usize> {
    if ch <= 0.0 {
        return 0..0;
    }
    let rows = layer.grid.rows as usize;
    let first = ((layer.clip.y - layer.origin.1) / ch).floor().max(0.0) as usize;
    let last = ((layer.clip.y + layer.clip.h - layer.origin.1) / ch)
        .ceil()
        .max(0.0) as usize;
    first.min(rows)..last.min(rows)
}

fn clear_color(c: Rgba, srgb_target: bool) -> wgpu::Color {
    let conv = |v: u8| {
        let s = f64::from(v) / 255.0;
        if srgb_target {
            if s <= 0.04045 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        } else {
            s
        }
    };
    wgpu::Color {
        r: conv(c.r),
        g: conv(c.g),
        b: conv(c.b),
        a: f64::from(c.a) / 255.0,
    }
}

impl Engine {
    pub(crate) fn new(
        adapter: &wgpu::Adapter,
        format: wgpu::TextureFormat,
        size: (u32, u32),
    ) -> Result<Self, RenderError> {
        let info = adapter.get_info();
        let adapter_info = format!("{} ({:?})", info.name, info.backend);
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("menel"),
            required_limits: adapter.limits(),
            ..Default::default()
        }))
        .map_err(|e| RenderError::Device(e.to_string()))?;

        let font_system = fonts::new_font_system();
        let (mono, _) = pick_family(&font_system, None, &MONO_PREFERENCE, Family::Monospace);
        let (ui, _) = pick_family(&font_system, None, &UI_PREFERENCE, Family::SansSerif);
        let (brand, _) = pick_family(&font_system, None, &BRAND_PREFERENCE, Family::SansSerif);

        let cache = Cache::new(&device);
        let viewport = Viewport::new(&device, &cache);
        let mut atlas = TextAtlas::with_color_mode(&device, &queue, &cache, format, ColorMode::Web);
        let grid_text =
            TextRenderer::new(&mut atlas, &device, wgpu::MultisampleState::default(), None);
        let chrome_text =
            TextRenderer::new(&mut atlas, &device, wgpu::MultisampleState::default(), None);
        let rects = RectPipeline::new(&device, format);
        let icons = IconPipeline::new(&device, format);
        let popup_icons = IconPipeline::new(&device, format);
        let popup_text =
            TextRenderer::new(&mut atlas, &device, wgpu::MultisampleState::default(), None);

        Ok(Self {
            device,
            queue,
            adapter_info,
            format,
            size,
            rects,
            icons,
            popup_icons,
            font_system,
            swash: SwashCache::new(),
            viewport,
            atlas,
            grid_text,
            chrome_text,
            popup_text,
            mono,
            ui,
            brand,
            cell_sizes: HashMap::new(),
            grids: HashMap::new(),
            chrome: HashMap::new(),
        })
    }

    pub(crate) fn device(&self) -> &wgpu::Device {
        &self.device
    }

    pub(crate) fn queue(&self) -> &wgpu::Queue {
        &self.queue
    }

    pub(crate) fn adapter_info(&self) -> String {
        self.adapter_info.clone()
    }

    pub(crate) fn forget_grid(&mut self, id: u64) {
        self.grids.remove(&id);
    }

    /// Releases unused glyphs from the atlas; call after presenting.
    pub(crate) fn trim(&mut self) {
        self.atlas.trim();
    }

    /// Switches the monospace family. Returns `false` when `family` is not installed (the
    /// built-in preference is used instead). Everything shaped with the old family is dropped.
    pub(crate) fn set_mono_family(&mut self, family: Option<&str>) -> bool {
        let (mono, found) = pick_family(
            &self.font_system,
            family,
            &MONO_PREFERENCE,
            Family::Monospace,
        );
        self.mono = mono;
        self.cell_sizes.clear();
        self.grids.clear();
        self.chrome.clear();
        found
    }

    pub(crate) fn cell_size(&mut self, font_size: f32) -> (f32, f32) {
        if let Some(c) = self.cell_sizes.get(&font_size.to_bits()) {
            return *c;
        }
        let mut width = fonts::shaped_width(
            &mut self.font_system,
            &self.mono,
            "M",
            font_size,
            Weight::NORMAL,
            0.0,
        );
        if width <= 0.0 {
            // No usable font at all: fall back to a typical monospace advance.
            width = font_size * 0.6;
        }
        let cell = (width.ceil(), (font_size * LINE_HEIGHT).ceil());
        self.cell_sizes.insert(font_size.to_bits(), cell);
        cell
    }

    pub(crate) fn measure(
        &mut self,
        text: &str,
        size: f32,
        role: FontRole,
        weight: FontWeight,
        tracking: f32,
    ) -> f32 {
        let family = match role {
            FontRole::Mono => &self.mono,
            FontRole::Ui => &self.ui,
            FontRole::Brand => &self.brand,
        };
        fonts::shaped_width(
            &mut self.font_system,
            family,
            text,
            size,
            fonts::weight(role, weight),
            tracking,
        )
    }

    fn ensure_chrome(&mut self, frame: &Frame) {
        let runs = frame.texts.len() + frame.popup.texts.len();
        if self.chrome.len() + runs > CHROME_CACHE_LIMIT {
            self.chrome.clear();
        }
        for run in frame.texts.iter().chain(&frame.popup.texts) {
            let key = chrome_key(run);
            if self.chrome.contains_key(&key) {
                continue;
            }
            let family = match run.role {
                FontRole::Mono => &self.mono,
                FontRole::Ui => &self.ui,
                FontRole::Brand => &self.brand,
            };
            let weight = fonts::weight(run.role, run.weight);
            let text = match run.max_width {
                Some(max) => fit_with_ellipsis(&run.text, max, |s| {
                    fonts::shaped_width(
                        &mut self.font_system,
                        family,
                        s,
                        run.size,
                        weight,
                        run.tracking,
                    )
                }),
                None => run.text.clone(),
            };
            let buffer = fonts::shaped_buffer(
                &mut self.font_system,
                family,
                &text,
                run.size,
                weight,
                run.tracking,
            );
            self.chrome.insert(key, buffer);
        }
    }

    fn ensure_rows(&mut self, layer: &GridLayer, cell: (f32, f32)) {
        let grid = &layer.grid;
        let cols = grid.cols as usize;
        let cache = self.grids.entry(layer.id).or_default();
        let cell_bits = (cell.0.to_bits(), cell.1.to_bits());
        if cache.cols != grid.cols
            || cache.font_size != layer.font_size.to_bits()
            || cache.cell != cell_bits
            || cache.rows.len() != grid.rows as usize
        {
            cache.cols = grid.cols;
            cache.font_size = layer.font_size.to_bits();
            cache.cell = cell_bits;
            cache.rows.clear();
            cache.rows.resize_with(grid.rows as usize, || None);
        }
        let fg_override = cursor_fg_override(layer);
        for r in visible_rows(layer, cell.1) {
            let row = &grid.cells[r * cols..(r + 1) * cols];
            let over = fg_override
                .filter(|(cur_row, _, _)| *cur_row as usize == r)
                .map(|(_, col, rgb)| (col, rgb));
            let hash = row_hash(row, over);
            if matches!(&cache.rows[r], Some((h, _)) if *h == hash) {
                continue;
            }
            let buffer = build_row_buffer(
                &mut self.font_system,
                &self.mono,
                row,
                over,
                layer.font_size,
                cell,
            );
            cache.rows[r] = Some((hash, buffer));
        }
    }

    /// Prepares text and records the frame into a render pass over `view`. The caller submits
    /// the returned encoder (after adding its own commands) and then calls [`Engine::trim`].
    pub(crate) fn encode(
        &mut self,
        frame: &Frame,
        view: &wgpu::TextureView,
    ) -> Result<wgpu::CommandEncoder, RenderError> {
        let (w, h) = self.size;
        let cells: Vec<(f32, f32)> = frame
            .grids
            .iter()
            .map(|g| self.cell_size(g.font_size))
            .collect();

        // Rectangles: [chrome + grid backgrounds][grid decorations][overlay].
        let mut behind: Vec<RectInstance> = frame
            .rects
            .iter()
            .filter_map(RectInstance::from_prim)
            .collect();
        let mut above: Vec<RectInstance> = Vec::new();
        for (layer, cell) in frame.grids.iter().zip(&cells) {
            let g = grid_rects(layer, cell.0, cell.1);
            behind.extend(g.behind.iter().filter_map(RectInstance::from_prim));
            above.extend(g.above.iter().filter_map(RectInstance::from_prim));
        }
        let a_end = behind.len() as u32;
        let b_end = a_end + above.len() as u32;
        behind.extend(above);
        behind.extend(frame.overlay.iter().filter_map(RectInstance::from_prim));
        let c_end = behind.len() as u32;
        behind.extend(frame.popup.rects.iter().filter_map(RectInstance::from_prim));
        let d_end = behind.len() as u32;
        self.rects
            .upload(&self.device, &self.queue, (w, h), &behind);
        self.icons
            .prepare(&self.device, &self.queue, (w, h), &frame.icons);
        self.icons.trim();
        self.popup_icons
            .prepare(&self.device, &self.queue, (w, h), &frame.popup.icons);
        self.popup_icons.trim();

        // Text.
        for (layer, cell) in frame.grids.iter().zip(&cells) {
            self.ensure_rows(layer, *cell);
        }
        self.ensure_chrome(frame);
        self.viewport.update(
            &self.queue,
            Resolution {
                width: w,
                height: h,
            },
        );

        let mut grid_areas: Vec<TextArea<'_>> = Vec::new();
        for (layer, cell) in frame.grids.iter().zip(&cells) {
            let Some(cache) = self.grids.get(&layer.id) else {
                continue;
            };
            let clip = layer.clip;
            let bounds = TextBounds {
                left: clip.x.floor() as i32,
                top: clip.y.floor() as i32,
                right: (clip.x + clip.w).ceil() as i32,
                bottom: (clip.y + clip.h).ceil() as i32,
            };
            for r in visible_rows(layer, cell.1) {
                if let Some((_, buffer)) = &cache.rows[r] {
                    grid_areas.push(TextArea {
                        buffer,
                        left: layer.origin.0,
                        top: layer.origin.1 + r as f32 * cell.1,
                        scale: 1.0,
                        bounds,
                        default_color: Color::rgb(255, 255, 255),
                        custom_glyphs: &[],
                    });
                }
            }
        }
        let chrome_areas = text_areas(&self.chrome, &frame.texts);
        let popup_areas = text_areas(&self.chrome, &frame.popup.texts);
        self.grid_text
            .prepare(
                &self.device,
                &self.queue,
                &mut self.font_system,
                &mut self.atlas,
                &self.viewport,
                grid_areas,
                &mut self.swash,
            )
            .map_err(|e| RenderError::Device(e.to_string()))?;
        self.chrome_text
            .prepare(
                &self.device,
                &self.queue,
                &mut self.font_system,
                &mut self.atlas,
                &self.viewport,
                chrome_areas,
                &mut self.swash,
            )
            .map_err(|e| RenderError::Device(e.to_string()))?;
        self.popup_text
            .prepare(
                &self.device,
                &self.queue,
                &mut self.font_system,
                &mut self.atlas,
                &self.viewport,
                popup_areas,
                &mut self.swash,
            )
            .map_err(|e| RenderError::Device(e.to_string()))?;

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("menel frame"),
            });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("menel pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(clear_color(frame.clear, self.format.is_srgb())),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            self.rects.draw(&mut pass, 0..a_end);
            self.grid_text
                .render(&self.atlas, &self.viewport, &mut pass)
                .map_err(|e| RenderError::Device(e.to_string()))?;
            self.rects.draw(&mut pass, a_end..b_end);
            self.icons.render(&mut pass);
            self.chrome_text
                .render(&self.atlas, &self.viewport, &mut pass)
                .map_err(|e| RenderError::Device(e.to_string()))?;
            self.rects.draw(&mut pass, b_end..c_end);
            self.rects.draw(&mut pass, c_end..d_end);
            self.popup_icons.render(&mut pass);
            self.popup_text
                .render(&self.atlas, &self.viewport, &mut pass)
                .map_err(|e| RenderError::Device(e.to_string()))?;
        }
        Ok(encoder)
    }
}

fn chrome_key(run: &TextRun) -> ChromeKey {
    ChromeKey {
        text: run.text.clone(),
        size: run.size.to_bits(),
        role: run.role,
        weight: run.weight,
        tracking: run.tracking.to_bits(),
        max_width: run.max_width.map(f32::to_bits),
    }
}

/// Text areas of `runs` already shaped into `chrome` by `Engine::ensure_chrome`.
fn text_areas<'a>(chrome: &'a HashMap<ChromeKey, Buffer>, runs: &[TextRun]) -> Vec<TextArea<'a>> {
    runs.iter()
        .filter_map(|run| {
            let buffer = chrome.get(&chrome_key(run))?;
            Some(TextArea {
                buffer,
                left: run.x,
                top: run.y,
                scale: 1.0,
                bounds: TextBounds::default(),
                default_color: Color::rgba(run.color.r, run.color.g, run.color.b, run.color.a),
                custom_glyphs: &[],
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{BRAND_PREFERENCE, MONO_PREFERENCE, UI_PREFERENCE, choose_family, pick_family};
    use crate::fonts;
    use glyphon::Family;

    #[test]
    fn roles_resolve_to_bundled_families() {
        let fs = fonts::new_font_system();
        let name = |pref: &[&str]| match pick_family(&fs, None, pref, Family::SansSerif).0 {
            glyphon::FamilyOwned::Name(n) => n.to_string(),
            other => panic!("generic family {other:?}"),
        };
        assert_eq!(name(&MONO_PREFERENCE), "JetBrains Mono");
        assert_eq!(name(&UI_PREFERENCE), "Inter");
        assert_eq!(name(&BRAND_PREFERENCE), "Space Grotesk");
    }

    fn lookup(installed: &'static [&'static str]) -> impl Fn(&str) -> Option<String> {
        move |name| {
            installed
                .iter()
                .find(|n| n.eq_ignore_ascii_case(name))
                .map(|n| (*n).to_string())
        }
    }

    #[test]
    fn wanted_found_ignoring_case_returns_database_spelling() {
        let db = lookup(&["Fira Code", "Consolas"]);
        let got = choose_family(&db, Some("fira code"), &["Consolas"]);
        assert_eq!(got, (Some("Fira Code".to_string()), true));
    }

    #[test]
    fn wanted_missing_falls_back_and_reports_false() {
        let db = lookup(&["Consolas", "Menlo"]);
        let got = choose_family(&db, Some("Nope"), &["JetBrains Mono", "Consolas", "Menlo"]);
        assert_eq!(got, (Some("Consolas".to_string()), false));
    }

    #[test]
    fn none_uses_preference() {
        let db = lookup(&["Menlo"]);
        let got = choose_family(&db, None, &["Consolas", "Menlo"]);
        assert_eq!(got, (Some("Menlo".to_string()), true));
    }

    #[test]
    fn nothing_installed_gives_generic_fallback() {
        let db = lookup(&[]);
        assert_eq!(choose_family(&db, None, &["Consolas"]), (None, true));
        assert_eq!(choose_family(&db, Some("X"), &["Consolas"]), (None, false));
    }
}
