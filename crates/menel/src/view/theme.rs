//! Design tokens of the MENEL identity (ADR-0009, `docs/product/ui.md`). Every colour, size and
//! text style the view draws comes from here; components in `super::ui` combine them. Sizes are
//! logical pixels (the canvas scales them).

use menel_ipc::msg::AttentionKind;
use menel_render::{FontRole, FontWeight, Icon, Rgba};

use super::canvas::Style;
use super::vm::Dot;

/// Window background and terminal background.
pub const VOID: Rgba = Rgba::hex(0x090B10);
/// Cards: sidebar, panes, right panel, palette.
pub const OBSIDIAN: Rgba = Rgba::hex(0x11151C);
/// Card borders, dividers, hover and selected rows, meter tracks.
pub const NEBULA: Rgba = Rgba::hex(0x1B2230);
/// Controls: button fill and border, chip border.
pub const NEBULA_2: Rgba = Rgba::hex(0x252E40);
/// Primary text (the brand's Starlight).
pub const STAR: Rgba = Rgba::hex(0xE8EDF5);
/// Secondary text.
pub const SILVER: Rgba = Rgba::hex(0x929DAC);
/// Ended sessions and other inactive marks.
pub const DIM: Rgba = Rgba::hex(0x5C6678);
/// The functional accent: focus, the primary action, links, the symbol. Never decoration.
pub const CYAN: Rgba = Rgba::hex(0x64C7D8);
pub const WORKING: Rgba = Rgba::hex(0x5DB5A8);
pub const WAITING: Rgba = Rgba::hex(0xE3B55B);
pub const DONE: Rgba = Rgba::hex(0x6CC28E);
pub const FAILED: Rgba = Rgba::hex(0xE0767A);
pub const IDLE: Rgba = Rgba::hex(0x929DAC);
/// Behind the palette: VOID at 55 %.
pub const SCRIM: Rgba = VOID.with_alpha(140);

pub mod space {
    pub const XS: f32 = 4.0;
    pub const S: f32 = 6.0;
    pub const M: f32 = 8.0;
    pub const L: f32 = 10.0;
    pub const XL: f32 = 16.0;
    pub const XXL: f32 = 24.0;
}

pub mod radius {
    /// Buttons, chips, kbd, rows, attention items.
    pub const CONTROL: f32 = 4.0;
    /// Cards.
    pub const CARD: f32 = 6.0;
}

/// Fixed chrome sizes.
pub mod size {
    /// The band at the top of the sidebar with the lockup, the version mark and the workspace.
    pub const BRAND_H: f32 = 44.0;
    /// The command line at the bottom of the window.
    pub const STATUS_H: f32 = 30.0;
    pub const SIDEBAR_W: f32 = 240.0;
    pub const RIGHT_W: f32 = 300.0;
    /// Between cards, and between cards and the window edge.
    pub const GAP: f32 = 8.0;
    pub const PANE_HEADER_H: f32 = 30.0;
    /// Between a pane's frame and its terminal cells.
    pub const PANE_INSET: f32 = 6.0;
    pub const SECTION_H: f32 = 34.0;
    pub const ROW_H: f32 = 44.0;
    pub const CONTROL_H: f32 = 26.0;
    pub const CHIP_H: f32 = 18.0;
    pub const BADGE: f32 = 16.0;
    pub const BORDER: f32 = 1.0;
    /// The focused pane's outline.
    pub const FOCUS_RING: f32 = 2.0;
    /// The selected row's left edge.
    pub const ROW_EDGE: f32 = 2.0;
    /// The attention item's left bar.
    pub const ACCENT_BAR: f32 = 3.0;
    pub const STATUS_MARK: f32 = 7.0;
    pub const SYMBOL: f32 = 22.0;
    pub const METER_H: f32 = 4.0;
    pub const SPARK_W: f32 = 44.0;
    pub const SPARK_H: f32 = 14.0;
    pub const PALETTE_W: f32 = 560.0;
    /// The update dialog's card.
    pub const DIALOG_W: f32 = 440.0;
    /// The command button at the left of the command line.
    pub const COMMAND_W: f32 = 260.0;
    pub const SEARCH_W: f32 = 340.0;
    /// Narrower than this, the search bar is not drawn.
    pub const SEARCH_MIN_W: f32 = 120.0;
    pub const PALETTE_TOP: f32 = 120.0;
}

/// Text roles. Pick one and change only its colour (`Style::color`) when a state needs it.
pub mod text {
    use super::*;

    /// The wordmark: Space Grotesk, tracked out.
    pub const BRAND: Style =
        Style::new(15.0, FontRole::Brand, FontWeight::Bold, STAR).tracked(0.14);
    /// Item titles: attention cards, the pane name, the palette prompt.
    pub const TITLE: Style = Style::new(13.0, FontRole::Ui, FontWeight::Semibold, STAR);
    pub const BODY: Style = Style::new(13.0, FontRole::Ui, FontWeight::Regular, STAR);
    /// Session names, button labels.
    pub const LABEL: Style = Style::new(12.0, FontRole::Ui, FontWeight::Medium, STAR);
    /// Secondary lines: kinds, ages, hints.
    pub const META: Style = Style::new(11.0, FontRole::Ui, FontWeight::Regular, SILVER);
    /// Card section titles; components write them in capitals.
    pub const SECTION: Style =
        Style::new(11.0, FontRole::Ui, FontWeight::Semibold, SILVER).tracked(0.06);
    /// Numbers and identifiers: CPU, memory, counts, shells, paths, shortcuts.
    pub const DATA: Style = Style::new(11.0, FontRole::Mono, FontWeight::Regular, STAR);
}

pub fn status_color(dot: Dot) -> Rgba {
    match dot {
        Dot::Starting | Dot::Shell => CYAN,
        Dot::Working => WORKING,
        Dot::Waiting => WAITING,
        Dot::Idle => IDLE,
        Dot::Done => DONE,
        Dot::Failed => FAILED,
        Dot::Ended => DIM,
    }
}

/// The shape that tells a status apart without its colour (brand rule: it must read in black and
/// white). The shell dot is drawn smaller by the status mark.
pub fn status_icon(dot: Dot) -> Icon {
    match dot {
        Dot::Starting | Dot::Idle => Icon::Ring,
        Dot::Working | Dot::Done | Dot::Shell => Icon::Dot,
        Dot::Waiting => Icon::Square,
        Dot::Failed => Icon::Triangle,
        Dot::Ended => Icon::OpenSquare,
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
