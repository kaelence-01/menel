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
use crate::layout::{
    RowSegment, cursor_fg_override, fit_with_ellipsis, grid_rects, row_hash, row_segments,
};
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
/// Cached [`glyph_fits`] answers are dropped all at once past this many entries.
const FITS_CACHE_LIMIT: usize = 8192;

/// Terminal cell of one monospace font size.
#[derive(Debug, Clone, Copy, PartialEq)]
struct CellMetrics {
    /// `(width, height)` in whole pixels.
    cell: (f32, f32),
    /// Natural advance of the monospace font, `<= cell.0`.
    advance: f32,
    font_size: f32,
}

impl CellMetrics {
    /// Letter spacing (em) that stretches the natural advance to exactly one cell.
    ///
    /// cosmic-text's `set_monospace_width` cannot do this: without its `monospace_fallback`
    /// feature it never resizes glyphs, and its final rounding divides pixels by em, so glyphs
    /// drifted up to 0.64 px per column away from the cursor and the cell backgrounds.
    fn tracking(&self) -> f32 {
        (self.cell.0 - self.advance) / self.font_size
    }

    /// Offset that centres a stretched glyph in its cell.
    fn pad(&self) -> f32 {
        (self.cell.0 - self.advance) / 2.0
    }
}

/// Shaped text of one row: buffers with their x offset from the grid origin.
type ShapedRow = Vec<(f32, Buffer)>;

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
    rows: Vec<Option<(u64, ShapedRow)>>,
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
    cell_sizes: HashMap<u32, CellMetrics>,
    /// [`glyph_fits`] by `(character, font size bits)`.
    fits: HashMap<(char, u32), bool>,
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

fn mono_attrs(family: &FamilyOwned, bold: bool, italic: bool, tracking: f32) -> Attrs<'_> {
    let w = if bold {
        FontWeight::Bold
    } else {
        FontWeight::Regular
    };
    fonts::attrs(family, fonts::weight(FontRole::Mono, w), italic, tracking)
}

fn cell_metrics(fs: &mut FontSystem, mono: &FamilyOwned, font_size: f32) -> CellMetrics {
    let mut advance = fonts::shaped_width(fs, mono, "M", font_size, Weight::NORMAL, 0.0);
    if advance <= 0.0 {
        // No usable font at all: fall back to a typical monospace advance.
        advance = font_size * 0.6;
    }
    CellMetrics {
        cell: (advance.ceil(), (font_size * LINE_HEIGHT).ceil()),
        advance,
        font_size,
    }
}

/// Whether `c` shaped alone with the cell tracking advances exactly one cell.
fn glyph_fits(fs: &mut FontSystem, mono: &FamilyOwned, c: char, m: CellMetrics) -> bool {
    let mut buffer = Buffer::new(fs, Metrics::new(m.font_size, m.cell.1));
    buffer.set_wrap(Wrap::None);
    buffer.set_size(None, None);
    let mut s = [0u8; 4];
    buffer.set_text(
        c.encode_utf8(&mut s),
        &mono_attrs(mono, false, false, m.tracking()),
        Shaping::Advanced,
        None,
    );
    buffer.shape_until_scroll(fs, false);
    let mut glyphs = buffer.layout_runs().flat_map(|r| r.glyphs.iter());
    match (glyphs.next(), glyphs.next()) {
        (Some(g), None) => (g.w - m.cell.0).abs() < 0.01,
        _ => false,
    }
}

fn shape_segment(
    fs: &mut FontSystem,
    mono: &FamilyOwned,
    spans: &[(String, Rgb, bool, bool)],
    m: CellMetrics,
    tracking: f32,
) -> Buffer {
    let mut buffer = Buffer::new(fs, Metrics::new(m.font_size, m.cell.1));
    buffer.set_wrap(Wrap::None);
    buffer.set_size(None, Some(m.cell.1));
    let rich: Vec<(&str, Attrs<'_>)> = spans
        .iter()
        .map(|(text, fg, bold, italic)| {
            (
                text.as_str(),
                mono_attrs(mono, *bold, *italic, tracking).color(Color::rgb(fg.r, fg.g, fg.b)),
            )
        })
        .collect();
    buffer.set_rich_text(
        rich,
        &mono_attrs(mono, false, false, tracking),
        Shaping::Advanced,
        None,
    );
    buffer.shape_until_scroll(fs, false);
    buffer
}

/// Shapes one grid row so that the text of column `n` starts at `n × cell width`.
fn shape_row(
    fs: &mut FontSystem,
    mono: &FamilyOwned,
    fits: &mut HashMap<(char, u32), bool>,
    row: &[menel_core::grid::RenderCell],
    fg_override: Option<(u16, Rgb)>,
    m: CellMetrics,
) -> ShapedRow {
    if fits.len() > FITS_CACHE_LIMIT {
        fits.clear();
    }
    let size_bits = m.font_size.to_bits();
    let segs = row_segments(row, fg_override, |c| {
        *fits
            .entry((c, size_bits))
            .or_insert_with(|| glyph_fits(fs, mono, c, m))
    });
    segs.iter()
        .map(|seg: &RowSegment| {
            let x = f32::from(seg.col) * m.cell.0;
            if seg.fitted {
                let buffer = shape_segment(fs, mono, &seg.spans, m, m.tracking());
                (x + m.pad(), buffer)
            } else {
                let buffer = shape_segment(fs, mono, &seg.spans, m, 0.0);
                let w = buffer.layout_runs().map(|r| r.line_w).fold(0.0, f32::max);
                let room = f32::from(seg.cells) * m.cell.0;
                (x + ((room - w) / 2.0).max(0.0), buffer)
            }
        })
        .collect()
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
            fits: HashMap::new(),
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
        self.fits.clear();
        self.grids.clear();
        self.chrome.clear();
        found
    }

    pub(crate) fn cell_size(&mut self, font_size: f32) -> (f32, f32) {
        self.metrics(font_size).cell
    }

    fn metrics(&mut self, font_size: f32) -> CellMetrics {
        if let Some(m) = self.cell_sizes.get(&font_size.to_bits()) {
            return *m;
        }
        let m = cell_metrics(&mut self.font_system, &self.mono, font_size);
        self.cell_sizes.insert(font_size.to_bits(), m);
        m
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

    fn ensure_rows(&mut self, layer: &GridLayer) {
        let m = self.metrics(layer.font_size);
        let cell = m.cell;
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
            let shaped = shape_row(
                &mut self.font_system,
                &self.mono,
                &mut self.fits,
                row,
                over,
                m,
            );
            cache.rows[r] = Some((hash, shaped));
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
        for layer in &frame.grids {
            self.ensure_rows(layer);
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
                let Some((_, shaped)) = &cache.rows[r] else {
                    continue;
                };
                for (x, buffer) in shaped {
                    grid_areas.push(TextArea {
                        buffer,
                        left: layer.origin.0 + x,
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
    use super::{
        BRAND_PREFERENCE, MONO_PREFERENCE, UI_PREFERENCE, cell_metrics, choose_family, pick_family,
        shape_row,
    };
    use crate::fonts;
    use glyphon::Family;
    use menel_core::grid::{CellFlags, RenderCell, Rgb};
    use std::collections::HashMap;

    fn row(text: &str) -> Vec<RenderCell> {
        let mut cells = Vec::new();
        for ch in text.chars() {
            let wide = ch == '世';
            cells.push(RenderCell {
                ch,
                fg: Rgb::hex(0xFFFFFF),
                bg: Rgb::hex(0),
                flags: CellFlags(if wide { CellFlags::WIDE } else { 0 }),
            });
            if wide {
                cells.push(RenderCell {
                    ch: ' ',
                    fg: Rgb::hex(0xFFFFFF),
                    bg: Rgb::hex(0),
                    flags: CellFlags(CellFlags::SPACER),
                });
            }
        }
        cells
    }

    /// Left edge of every shaped glyph that starts a column, as `(column, x)`. Segments hold no
    /// spacer, so a glyph's column is its char index plus the wide characters before it.
    fn glyph_columns(text: &str, font_size: f32) -> (Vec<(usize, char, f32)>, f32, f32) {
        let mut fs = fonts::new_font_system();
        let (mono, _) = pick_family(&fs, None, &MONO_PREFERENCE, Family::Monospace);
        let m = cell_metrics(&mut fs, &mono, font_size);
        let cells = row(text);
        let shaped = shape_row(&mut fs, &mono, &mut HashMap::new(), &cells, None, m);
        let mut cols = Vec::new();
        for (x, buffer) in &shaped {
            let seg_col = (x / m.cell.0).floor() as usize;
            for run in buffer.layout_runs() {
                for g in run.glyphs {
                    let before = &run.text[..g.start];
                    let col = seg_col
                        + before
                            .chars()
                            .map(|c| if c == '世' { 2 } else { 1 })
                            .sum::<usize>();
                    let ch = run.text[g.start..].chars().next().unwrap_or(' ');
                    cols.push((col, ch, x + g.x));
                }
            }
        }
        (cols, m.cell.0, m.pad())
    }

    #[test]
    fn glyphs_start_on_their_cell_at_common_scales() {
        // 14 px at Windows scales of 100, 125 and 150 %: the natural advance is fractional and
        // the cell is rounded up, which is where the old layout drifted from the cursor.
        let line: String = "fn main() { let x = 1 -> != == ; } ".repeat(4);
        let last = line.chars().count() - 1;
        for size in [14.0, 17.5, 21.0] {
            let (cols, cw, pad) = glyph_columns(&line, size);
            assert!(cols.iter().any(|(c, ..)| *c == last), "size {size}");
            for (col, _, x) in cols {
                let want = col as f32 * cw + pad;
                assert!(
                    (x - want).abs() < 0.05,
                    "size {size} col {col}: x {x} want {want}"
                );
            }
        }
    }

    #[test]
    fn a_wide_character_does_not_shift_the_columns_after_it() {
        let (cols, cw, pad) = glyph_columns("ab世cd", 17.5);
        let narrow: Vec<_> = cols.into_iter().filter(|(_, ch, _)| *ch != '世').collect();
        assert_eq!(
            narrow.iter().map(|(c, ..)| *c).collect::<Vec<_>>(),
            [0, 1, 4, 5]
        );
        for (col, _, x) in narrow {
            let want = col as f32 * cw + pad;
            assert!((x - want).abs() < 0.05, "col {col}: x {x} want {want}");
        }
    }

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
