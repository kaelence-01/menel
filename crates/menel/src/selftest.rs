//! `menel --selftest`: renders one frame off-screen and checks that text reached the pixels.
//! No window and no host.

use std::process::ExitCode;
use std::sync::Arc;

use menel_core::{AlacrittyEngine, TerminalEngine, Theme};
use menel_render::{Frame, GridLayer, OffscreenRenderer, Rect, RectPrim, RenderError, Rgba};

const WIDTH: u32 = 800;
const HEIGHT: u32 = 480;
const FONT_PX: f32 = 14.0;
const BG: u32 = 0x090B10;

/// Runs the self-test and returns the exit code.
pub fn run() -> ExitCode {
    let mut r = match OffscreenRenderer::new(WIDTH, HEIGHT) {
        Ok(r) => r,
        Err(RenderError::NoAdapter(m)) => {
            println!("selftest: failed: no GPU adapter ({m})");
            return ExitCode::FAILURE;
        }
        Err(e) => {
            println!("selftest: failed: {e}");
            return ExitCode::FAILURE;
        }
    };
    println!("adapter: {}", r.adapter_info());
    match check(&mut r) {
        Ok(()) => {
            println!("selftest: ok");
            ExitCode::SUCCESS
        }
        Err(m) => {
            println!("selftest: failed: {m}");
            ExitCode::FAILURE
        }
    }
}

fn check(r: &mut OffscreenRenderer) -> Result<(), String> {
    let mut engine = AlacrittyEngine::new(40, 5);
    engine.feed(b"MENEL selftest \x1b[32mOK\x1b[0m");
    let grid = Arc::new(engine.grid(&Theme::menel()));
    let cell = r.cell_size(FONT_PX);
    let origin = (24.0_f32, 120.0_f32);
    let area = Rect {
        x: origin.0,
        y: origin.1,
        w: cell.0 * 40.0,
        h: cell.1 * 5.0,
    };
    let frame = Frame {
        clear: Rgba::hex(BG),
        rects: vec![RectPrim {
            rect: Rect {
                x: 8.0,
                y: 8.0,
                w: 200.0,
                h: 40.0,
            },
            color: Rgba::hex(0xE3B55B),
            radius: 6.0,
            border: None,
        }],
        grids: vec![GridLayer {
            id: 1,
            origin,
            grid,
            font_size: FONT_PX,
            focused: true,
            cursor_color: Rgba::hex(0xE3B55B),
            clip: area,
        }],
        ..Frame::default()
    };
    let px = r.render_to_rgba(&frame).map_err(|e| e.to_string())?;
    if px.len() != (WIDTH * HEIGHT * 4) as usize {
        return Err(format!("unexpected readback size {}", px.len()));
    }
    let at = |x: u32, y: u32| -> [u8; 3] {
        let i = ((y * WIDTH + x) * 4) as usize;
        [px[i], px[i + 1], px[i + 2]]
    };
    // The rectangle is drawn over the clear colour.
    if at(100, 28) == at(790, 470) {
        return Err("the test rectangle was not drawn".into());
    }
    // Text row: some pixels differ from the empty cell at the end of the row.
    let (x0, x1) = (origin.0 as u32, (origin.0 + cell.0 * 20.0) as u32);
    let (y0, y1) = (origin.1 as u32, (origin.1 + cell.1) as u32);
    let reference = at((origin.0 + cell.0 * 39.0) as u32, y0 + 1);
    let lit = (y0..y1)
        .flat_map(|y| (x0..x1).map(move |x| (x, y)))
        .filter(|&(x, y)| at(x, y) != reference)
        .count();
    if lit < 20 {
        return Err(format!("no text pixels in the grid row ({lit} differ)"));
    }
    Ok(())
}
