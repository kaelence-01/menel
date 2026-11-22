//! Colour palette of the MENEL identity and status colours.

use menel_ipc::msg::AttentionKind;
use menel_render::Rgba;

use super::vm::Dot;

/// Window background.
pub const VOID: Rgba = Rgba::hex(0x090B10);
/// Terminal pane background.
pub const OBSIDIAN: Rgba = Rgba::hex(0x11151C);
/// Surfaces: sidebar, right panel, headers.
pub const NEBULA: Rgba = Rgba::hex(0x1B2230);
/// Hover, selection, borders and meter tracks.
pub const NEBULA_2: Rgba = Rgba::hex(0x252E40);
/// Primary text.
pub const STAR: Rgba = Rgba::hex(0xE8EDF5);
/// Secondary text.
pub const SILVER: Rgba = Rgba::hex(0x929DAC);
/// Accent: focus, wordmark, primary button.
pub const CYAN: Rgba = Rgba::hex(0x64C7D8);
/// Agent working.
pub const WORKING: Rgba = Rgba::hex(0x5DB5A8);
/// Agent waiting for the user.
pub const WAITING: Rgba = Rgba::hex(0xE3B55B);
/// Agent finished.
pub const DONE: Rgba = Rgba::hex(0x6CC28E);
/// Agent or session failed.
pub const FAILED: Rgba = Rgba::hex(0xE0767A);
/// Agent idle.
pub const IDLE: Rgba = Rgba::hex(0x929DAC);

/// Colour of a status dot.
pub fn dot_color(dot: Dot) -> Rgba {
    match dot {
        Dot::Starting | Dot::Working => WORKING,
        Dot::Waiting => WAITING,
        Dot::Idle => IDLE,
        Dot::Done => DONE,
        Dot::Failed => FAILED,
        Dot::Shell => CYAN,
        Dot::Ended => NEBULA_2,
    }
}

/// Colour of an attention item's left bar.
pub fn attention_color(kind: AttentionKind) -> Rgba {
    match kind {
        AttentionKind::WaitingForInput | AttentionKind::BudgetNear | AttentionKind::BudgetOver => {
            WAITING
        }
        AttentionKind::Done => DONE,
        AttentionKind::Failed => FAILED,
        AttentionKind::SessionExited => IDLE,
    }
}

/// Memory as `"145 MB"` or `"1.2 GB"` (base 1024); below 1 MB shows KB.
pub fn format_mem(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    let b = bytes as f64;
    if b >= KB * KB * KB {
        format!("{:.1} GB", b / (KB * KB * KB))
    } else if b >= KB * KB {
        format!("{:.0} MB", b / (KB * KB))
    } else {
        format!("{:.0} KB", b / KB)
    }
}

/// CPU as `"12.3%"`.
pub fn format_cpu(pct: f32) -> String {
    format!("{pct:.1}%")
}
