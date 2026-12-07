//! Off-screen rendering check. Skips when the machine has no GPU adapter.

use std::sync::Arc;

use menel_core::grid::{CellFlags, GridSnapshot, RenderCell, Rgb};
use menel_render::{
    FontRole, FontWeight, Frame, GridLayer, OffscreenRenderer, Rect, RectPrim, RenderError, Rgba,
};

const W: u32 = 320;
const H: u32 = 120;

fn pixel(buf: &[u8], x: u32, y: u32) -> [u8; 3] {
    let i = ((y * W + x) * 4) as usize;
    [buf[i], buf[i + 1], buf[i + 2]]
}

fn near(p: [u8; 3], hex: u32) -> bool {
    let want = [(hex >> 16) as u8, (hex >> 8) as u8, hex as u8];
    p.iter().zip(want).all(|(a, b)| a.abs_diff(b) <= 2)
}

#[test]
fn draws_rect_grid_background_and_text() {
    let mut r = match OffscreenRenderer::new(W, H) {
        Ok(r) => r,
        Err(RenderError::NoAdapter(_)) => {
            println!("SKIP: no GPU adapter");
            return;
        }
        Err(e) => panic!("unexpected error: {e}"),
    };
    println!("adapter: {}", r.adapter_info());

    let bg = Rgb::hex(0x11151C);
    let fg = Rgb::hex(0xE8EDF5);
    let mut cells = vec![
        RenderCell {
            ch: ' ',
            fg,
            bg,
            flags: CellFlags::default(),
        };
        40
    ];
    for (i, ch) in "MENEL".chars().enumerate() {
        cells[i].ch = ch;
    }
    let grid = Arc::new(GridSnapshot {
        cols: 20,
        rows: 2,
        cells,
        cursor: None,
        display_offset: 0,
        history: 0,
        background: bg,
    });
    let font_size = 20.0;
    let (cw, ch) = r.cell_size(font_size);
    assert!(cw > 0.0 && ch >= font_size);
    let (ox, oy) = (60.0, 40.0);
    let frame = Frame {
        clear: Rgba::hex(0x090B10),
        rects: vec![RectPrim {
            rect: Rect {
                x: 10.0,
                y: 10.0,
                w: 20.0,
                h: 20.0,
            },
            color: Rgba::hex(0xE3B55B),
            radius: 0.0,
            border: None,
        }],
        grids: vec![GridLayer {
            id: 1,
            origin: (ox, oy),
            grid,
            font_size,
            focused: true,
            cursor_color: Rgba::hex(0x64C7D8),
            clip: Rect {
                x: 0.0,
                y: 0.0,
                w: W as f32,
                h: H as f32,
            },
        }],
        icons: vec![],
        texts: vec![],
        overlay: vec![],
        popup: Default::default(),
    };
    let buf = r.render_to_rgba(&frame).expect("render");
    assert_eq!(buf.len(), (W * H * 4) as usize);

    assert!(near(pixel(&buf, 5, 5), 0x090B10), "clear colour");
    assert!(near(pixel(&buf, 20, 20), 0xE3B55B), "rect colour");
    // Grid background, far right of the second row (no text there).
    let bx = (ox + 18.0 * cw) as u32;
    let by = (oy + ch + ch / 2.0) as u32;
    assert!(near(pixel(&buf, bx, by), 0x11151C), "grid background");

    if r.measure("M", font_size, FontRole::Mono, FontWeight::Regular, 0.0) <= 0.0 {
        println!("SKIP text: no font");
        return;
    }
    let mut found = false;
    for y in (oy as u32)..(oy + ch) as u32 {
        for x in (ox as u32)..(ox + 5.0 * cw) as u32 {
            let p = pixel(&buf, x, y);
            let d: i32 = p
                .iter()
                .zip([0x11u8, 0x15, 0x1C])
                .map(|(a, b)| i32::from(*a).abs_diff(i32::from(b)) as i32)
                .sum();
            if d > 120 {
                found = true;
            }
        }
    }
    assert!(found, "no text pixels found in the first row");
}
