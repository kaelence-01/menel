//! Vector icons rasterised with `tiny-skia` (ADR-0009). Shapes are defined on a 24×24 design
//! grid and scaled, so they stay sharp at any scale factor; the renderer caches each
//! `(icon, size, colour)` it draws.

use tiny_skia::{FillRule, IntSize, LineCap, Paint, Path, PathBuilder, Pixmap, Stroke, Transform};

use crate::types::{Icon, Rgba};

const GRID: f32 = 24.0;
const CENTER: f32 = 12.0;
const SYMBOL_STROKE: f32 = 1.8;
const SYMBOL_EXTENT: f32 = 16.0;
/// Thinner strokes alias away at 16 px (the brand asks to validate 16×16).
const MIN_STROKE_PX: f32 = 1.5;

const OBSIDIAN: Rgba = Rgba::hex(0x11151C);
const CELESTIAL_CYAN: Rgba = Rgba::hex(0x64C7D8);

/// RGBA8 pixels (straight alpha, row-major, `size * size * 4` bytes) of `icon` filled with
/// `color`, centred in a `size`×`size` square, transparent elsewhere. `size` 0 gives no bytes.
pub fn rasterize(icon: Icon, size: u32, color: Rgba) -> Vec<u8> {
    let Some(mut pixmap) = Pixmap::new(size, size) else {
        return Vec::new();
    };
    let scale = size as f32 / GRID;
    let transform = Transform::from_scale(scale, scale);
    let paint = paint(color);
    match icon {
        Icon::Symbol => draw_symbol(&mut pixmap, transform, scale, &paint),
        Icon::Dot => fill(&mut pixmap, circle(7.0), &paint, transform),
        Icon::Ring => stroke(&mut pixmap, circle(7.0 - 1.25), 2.5, &paint, transform),
        Icon::Square => fill(&mut pixmap, rounded_rect(12.0, 1.5), &paint, transform),
        Icon::OpenSquare => stroke(
            &mut pixmap,
            square_outline(12.0 - 2.5),
            2.5,
            &paint,
            transform,
        ),
        Icon::Triangle => fill(&mut pixmap, triangle(), &paint, transform),
    }
    straight_rgba(&pixmap)
}

/// Image sizes in the Windows icon: 16–64 cover lists, shortcuts and the taskbar from 100 % to
/// 400 % scaling; 128 and 256 cover the large Explorer views.
pub const APP_ICON_SIZES: [u32; 9] = [16, 20, 24, 32, 40, 48, 64, 128, 256];

/// The application icon (window, taskbar): the symbol in Celestial Cyan on an Obsidian rounded
/// square, `size`×`size` RGBA8 like [`rasterize`].
pub fn app_icon(size: u32) -> Vec<u8> {
    app_icon_pixmap(size)
        .map(|p| straight_rgba(&p))
        .unwrap_or_default()
}

/// Windows `.ico` file bytes of [`app_icon`] at every [`APP_ICON_SIZES`] size, each image stored
/// as PNG (accepted by Windows Vista and later, and by `windres`/`rc`).
pub fn app_icon_ico() -> Result<Vec<u8>, String> {
    const HEADER: usize = 6;
    const ENTRY: usize = 16;
    let images = APP_ICON_SIZES
        .iter()
        .map(|&size| {
            let pixmap = app_icon_pixmap(size).ok_or("icon size must be non-zero")?;
            let png = pixmap.encode_png().map_err(|e| e.to_string())?;
            Ok((size, png))
        })
        .collect::<Result<Vec<_>, String>>()?;

    let mut out = Vec::new();
    out.extend(0u16.to_le_bytes());
    out.extend(1u16.to_le_bytes()); // 1 = icon (2 would be a cursor)
    out.extend((images.len() as u16).to_le_bytes());
    let mut offset = HEADER + ENTRY * images.len();
    for (size, png) in &images {
        // One byte per dimension: 0 stands for 256.
        let side = if *size >= 256 { 0 } else { *size as u8 };
        out.extend([side, side, 0, 0]);
        out.extend(1u16.to_le_bytes()); // colour planes
        out.extend(32u16.to_le_bytes()); // bits per pixel
        out.extend((png.len() as u32).to_le_bytes());
        out.extend((offset as u32).to_le_bytes());
        offset += png.len();
    }
    for (_, png) in &images {
        out.extend_from_slice(png);
    }
    Ok(out)
}

fn app_icon_pixmap(size: u32) -> Option<Pixmap> {
    let mut pixmap = Pixmap::new(size, size)?;
    let s = size as f32;
    let background = rounded_rect_at(0.0, 0.0, s, s, s * 0.22);
    fill(
        &mut pixmap,
        background,
        &paint(OBSIDIAN),
        Transform::identity(),
    );

    // The glyph spans 16 of the 24 grid units, centred on (12, 12).
    let scale = s * 0.70 / SYMBOL_EXTENT;
    let offset = s / 2.0 - CENTER * scale;
    let transform = Transform::from_row(scale, 0.0, 0.0, scale, offset, offset);
    draw_symbol(&mut pixmap, transform, scale, &paint(CELESTIAL_CYAN));
    Some(pixmap)
}

/// PNG file bytes of an RGBA8 image (straight alpha, rows without padding), for the UI gallery.
pub fn encode_png(rgba: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
    let expected = width as usize * height as usize * 4;
    if rgba.len() != expected {
        return Err(format!(
            "pixel buffer has {} bytes, {width}x{height} needs {expected}",
            rgba.len()
        ));
    }
    let size = IntSize::from_wh(width, height).ok_or("image dimensions must be non-zero")?;
    let mut data = Vec::with_capacity(rgba.len());
    for px in rgba.chunks_exact(4) {
        let p = tiny_skia::ColorU8::from_rgba(px[0], px[1], px[2], px[3]).premultiply();
        data.extend_from_slice(&[p.red(), p.green(), p.blue(), p.alpha()]);
    }
    let pixmap = Pixmap::from_vec(data, size).ok_or("could not build the pixmap")?;
    pixmap.encode_png().map_err(|e| e.to_string())
}

fn paint(color: Rgba) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color_rgba8(color.r, color.g, color.b, color.a);
    p.anti_alias = true;
    p
}

fn fill(pixmap: &mut Pixmap, path: Option<Path>, paint: &Paint, transform: Transform) {
    if let Some(path) = path {
        pixmap.fill_path(&path, paint, FillRule::Winding, transform, None);
    }
}

fn stroke(
    pixmap: &mut Pixmap,
    path: Option<Path>,
    width: f32,
    paint: &Paint,
    transform: Transform,
) {
    if let Some(path) = path {
        let stroke = Stroke {
            width,
            ..Stroke::default()
        };
        pixmap.stroke_path(&path, paint, &stroke, transform, None);
    }
}

fn straight_rgba(pixmap: &Pixmap) -> Vec<u8> {
    let mut out = Vec::with_capacity(pixmap.data().len());
    for px in pixmap.pixels() {
        let c = px.demultiply();
        out.extend_from_slice(&[c.red(), c.green(), c.blue(), c.alpha()]);
    }
    out
}

fn circle(radius: f32) -> Option<Path> {
    PathBuilder::from_circle(CENTER, CENTER, radius)
}

fn rounded_rect(side: f32, radius: f32) -> Option<Path> {
    let o = CENTER - side / 2.0;
    rounded_rect_at(o, o, side, side, radius)
}

fn square_outline(side: f32) -> Option<Path> {
    rounded_rect(side, 0.0)
}

fn rounded_rect_at(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
    // Cubic approximation of a quarter circle.
    const K: f32 = 0.552_284_8;
    let r = r.clamp(0.0, w.min(h) / 2.0);
    let c = r * K;
    let (r_, b) = (x + w, y + h);
    let mut p = PathBuilder::new();
    p.move_to(x + r, y);
    p.line_to(r_ - r, y);
    p.cubic_to(r_ - r + c, y, r_, y + r - c, r_, y + r);
    p.line_to(r_, b - r);
    p.cubic_to(r_, b - r + c, r_ - r + c, b, r_ - r, b);
    p.line_to(x + r, b);
    p.cubic_to(x + r - c, b, x, b - r + c, x, b - r);
    p.line_to(x, y + r);
    p.cubic_to(x, y + r - c, x + r - c, y, x + r, y);
    p.close();
    p.finish()
}

fn triangle() -> Option<Path> {
    let (half_w, h) = (7.0, 12.5);
    let top = CENTER - h / 2.0;
    let mut p = PathBuilder::new();
    p.move_to(CENTER, top);
    p.line_to(CENTER + half_w, top + h);
    p.line_to(CENTER - half_w, top + h);
    p.close();
    p.finish()
}

/// Draws the brand symbol on the 24-grid under `transform`; `scale` is the grid-to-pixel factor
/// of that transform, used to keep the arc at least [`MIN_STROKE_PX`] thick.
fn draw_symbol(pixmap: &mut Pixmap, transform: Transform, scale: f32, paint: &Paint) {
    let width = SYMBOL_STROKE.max(MIN_STROKE_PX / scale);
    let arc = Stroke {
        width,
        line_cap: LineCap::Round,
        ..Stroke::default()
    };
    pixmap.stroke_path(&orbital_arc(), paint, &arc, transform, None);

    let mut star = PathBuilder::new();
    for (i, (x, y)) in [
        (12.0, 7.5),
        (13.2, 10.8),
        (16.5, 12.0),
        (13.2, 13.2),
        (12.0, 16.5),
        (10.8, 13.2),
        (7.5, 12.0),
        (10.8, 10.8),
    ]
    .into_iter()
    .enumerate()
    {
        if i == 0 {
            star.move_to(x, y);
        } else {
            star.line_to(x, y);
        }
    }
    star.close();
    fill(pixmap, star.finish(), paint, transform);
}

/// SVG `M20 12a8 8 0 1 1-3.1-6.3`: tiny-skia has no arc command, so the long way round from
/// (20, 12) clockwise to (16.9, 5.7) is split into quarter-or-smaller cubic Béziers.
fn orbital_arc() -> Path {
    let r = 8.0f32;
    let end = (5.7f32 - CENTER).atan2(16.9 - CENTER);
    let sweep = if end <= 0.0 {
        end + std::f32::consts::TAU
    } else {
        end
    };
    let segments = 4;
    let step = sweep / segments as f32;
    let k = 4.0 / 3.0 * (step / 4.0).tan();
    let point = |a: f32| (CENTER + r * a.cos(), CENTER + r * a.sin());

    let mut p = PathBuilder::new();
    let (x0, y0) = point(0.0);
    p.move_to(x0, y0);
    for i in 0..segments {
        let (a0, a1) = (step * i as f32, step * (i + 1) as f32);
        let (x0, y0) = point(a0);
        let (x1, y1) = point(a1);
        p.cubic_to(
            x0 - k * r * a0.sin(),
            y0 + k * r * a0.cos(),
            x1 + k * r * a1.sin(),
            y1 - k * r * a1.cos(),
            x1,
            y1,
        );
    }
    p.finish().expect("arc has finite points")
}

#[cfg(test)]
mod tests {
    use super::*;

    const CYAN: Rgba = Rgba::hex(0x64C7D8);

    fn px(buf: &[u8], size: u32, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * size + x) * 4) as usize;
        [buf[i], buf[i + 1], buf[i + 2], buf[i + 3]]
    }

    fn color(c: Rgba) -> [u8; 4] {
        [c.r, c.g, c.b, c.a]
    }

    const ALL: [Icon; 6] = [
        Icon::Symbol,
        Icon::Dot,
        Icon::Ring,
        Icon::Square,
        Icon::OpenSquare,
        Icon::Triangle,
    ];

    #[test]
    fn output_length_and_zero_size() {
        for icon in ALL {
            assert_eq!(rasterize(icon, 20, CYAN).len(), 20 * 20 * 4);
            assert!(rasterize(icon, 0, CYAN).is_empty());
        }
        assert!(app_icon(0).is_empty());
    }

    #[test]
    fn dot_has_transparent_corners_and_solid_centre() {
        let buf = rasterize(Icon::Dot, 32, CYAN);
        assert_eq!(px(&buf, 32, 0, 0)[3], 0);
        assert_eq!(px(&buf, 32, 31, 31)[3], 0);
        assert_eq!(px(&buf, 32, 16, 16), color(CYAN));
    }

    #[test]
    fn filled_shapes_have_solid_centre() {
        for icon in [Icon::Square, Icon::Triangle, Icon::Symbol] {
            let buf = rasterize(icon, 32, CYAN);
            assert_eq!(px(&buf, 32, 16, 16), color(CYAN), "{icon:?}");
        }
    }

    #[test]
    fn open_shapes_have_transparent_centre() {
        for icon in [Icon::Ring, Icon::OpenSquare] {
            let buf = rasterize(icon, 32, CYAN);
            assert_eq!(px(&buf, 32, 16, 16)[3], 0, "{icon:?}");
            assert!(buf.chunks_exact(4).any(|p| p[3] == 255), "{icon:?}");
        }
    }

    #[test]
    fn symbol_arc_survives_at_16px() {
        let buf = rasterize(Icon::Symbol, 16, CYAN);
        // Left-most point of the arc, away from the star in the middle.
        let on_arc = (0..16).any(|y| (0..5).any(|x| px(&buf, 16, x, y)[3] >= 250));
        assert!(on_arc);
    }

    #[test]
    fn symbol_arc_is_open_at_the_top_right() {
        let buf = rasterize(Icon::Symbol, 64, CYAN);
        // Design point (19.3, 7.5) lies on the circle inside the gap.
        let s = 64.0 / GRID;
        let (x, y) = ((19.3 * s) as u32, (7.5 * s) as u32);
        assert_eq!(px(&buf, 64, x, y)[3], 0);
    }

    #[test]
    fn app_icon_is_a_rounded_square_with_a_symbol() {
        let buf = app_icon(64);
        assert_eq!(px(&buf, 64, 0, 0)[3], 0);
        assert_eq!(px(&buf, 64, 63, 63)[3], 0);
        assert_eq!(px(&buf, 64, 3, 32), color(OBSIDIAN));
        assert_eq!(px(&buf, 64, 32, 32), color(CELESTIAL_CYAN));
    }

    fn ico_images(ico: &[u8]) -> Vec<(u8, Pixmap)> {
        assert_eq!(&ico[..4], &[0, 0, 1, 0], "not an .ico file");
        let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
        (0..count)
            .map(|i| {
                let e = &ico[6 + 16 * i..6 + 16 * (i + 1)];
                let len = u32::from_le_bytes([e[8], e[9], e[10], e[11]]) as usize;
                let at = u32::from_le_bytes([e[12], e[13], e[14], e[15]]) as usize;
                let png = Pixmap::decode_png(&ico[at..at + len]).expect("entry is a PNG");
                (e[0], png)
            })
            .collect()
    }

    #[test]
    fn ico_holds_every_size() {
        let images = ico_images(&app_icon_ico().unwrap());
        assert_eq!(images.len(), APP_ICON_SIZES.len());
        for ((side, png), size) in images.iter().zip(APP_ICON_SIZES) {
            assert_eq!((png.width(), png.height()), (size, size));
            assert_eq!(u32::from(*side), size % 256);
        }
    }

    /// The `.ico` embedded in `menel.exe` is committed; it must still be this drawing. Compared
    /// with a small tolerance because anti-aliasing may differ by a step between CPUs.
    #[test]
    fn committed_windows_icon_matches_app_icon() {
        const STALE: &str = "crates/menel/assets/menel.ico is out of date: run `make icon`";
        let images = ico_images(include_bytes!("../../menel/assets/menel.ico"));
        assert_eq!(images.len(), APP_ICON_SIZES.len(), "{STALE}");
        for ((_, png), size) in images.iter().zip(APP_ICON_SIZES) {
            let want = app_icon_pixmap(size).unwrap();
            assert_eq!((png.width(), png.height()), (size, size), "{STALE}");
            let worst = png
                .data()
                .iter()
                .zip(want.data())
                .map(|(a, b)| a.abs_diff(*b))
                .max()
                .unwrap_or(0);
            assert!(worst <= 4, "{size} px differs by {worst}: {STALE}");
        }
    }

    #[test]
    fn png_has_signature_and_rejects_bad_sizes() {
        let rgba = rasterize(Icon::Dot, 8, CYAN);
        let png = encode_png(&rgba, 8, 8).unwrap();
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        assert!(encode_png(&rgba, 9, 8).is_err());
        assert!(encode_png(&[], 0, 0).is_err());
    }
}
