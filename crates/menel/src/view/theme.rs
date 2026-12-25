//! Design tokens of the MENEL identity (ADR-0009, values from ADR-0019, `docs/product/ui.md`). Every colour, size and
//! text style the view draws comes from here; components in `super::ui` combine them. Sizes are
//! logical pixels (the canvas scales them).

use menel_ipc::msg::{AttentionKind, ProjectColor};
use menel_render::{FontRole, FontWeight, Icon, Rgba};

use super::canvas::Style;
use super::vm::Dot;

/// Window background; the sidebar and the right column are drawn straight on it.
pub const VOID: Rgba = Rgba::hex(0x292929);
/// Surfaces: panes and the terminal in them, cards, the project block of the focused tab.
pub const OBSIDIAN: Rgba = Rgba::hex(0x303030);
/// What floats over the rest: palette, switcher, popovers, dropdowns, sheets.
pub const ELEVATED: Rgba = Rgba::hex(0x383838);
/// Hairlines, hover and selected rows, meter tracks, Secondary button fills.
pub const NEBULA: Rgba = Rgba::hex(0x444444);
/// The selected segment, tracks of switches, separators that must show on NEBULA.
pub const NEBULA_2: Rgba = Rgba::hex(0x4E4E4E);
/// Primary text (the brand's Starlight).
pub const STAR: Rgba = Rgba::hex(0xE3E3E3);
/// Secondary text.
pub const SILVER: Rgba = Rgba::hex(0xC0C0C0);
/// Ended sessions and other inactive marks; 4.5:1 on OBSIDIAN and ELEVATED, so still readable.
pub const DIM: Rgba = Rgba::hex(0xB2B2B2);
/// The functional accent: focus, the primary action, links, the symbol. Never decoration.
pub const CYAN: Rgba = Rgba::hex(0x8FBBC0);
pub const WORKING: Rgba = Rgba::hex(0x5DB5A8);
pub const WAITING: Rgba = Rgba::hex(0xCFAE74);
pub const DONE: Rgba = Rgba::hex(0x9DBD8E);
pub const FAILED: Rgba = Rgba::hex(0xE8A59E);
/// Hover fill of the title bar's close button: Windows' own close red, the one colour outside the
/// palette (ADR-0020).
pub const CAPTION_CLOSE: Rgba = Rgba::hex(0xC42B1C);
/// Idle reads as secondary text, so it follows SILVER.
pub const IDLE: Rgba = SILVER;
/// Project palette (ADR-0012 §5): identifies a project's monogram and pane edge. Each entry keeps
/// 30° of hue from CYAN and the status colours and 4.5:1 contrast on OBSIDIAN; a test checks it.
pub const PROJECT_PERIWINKLE: Rgba = Rgba::hex(0xA2B0F3);
pub const PROJECT_LILAC: Rgba = Rgba::hex(0xB7ABDD);
pub const PROJECT_VIOLET: Rgba = Rgba::hex(0xCDA2ED);
pub const PROJECT_ORCHID: Rgba = Rgba::hex(0xE899CF);
pub const PROJECT_LIME: Rgba = Rgba::hex(0xB4C266);
/// Alpha of a project colour used as a tint: the monogram's fill and the tree guides.
pub const PROJECT_TINT_ALPHA: u8 = 40;
/// Behind the palette: VOID at 55 %.
pub const SCRIM: Rgba = VOID.with_alpha(140);
/// The drop preview's fill: CYAN at about 19 %, so the pane under it still reads.
pub const DROP_FILL: Rgba = CYAN.with_alpha(48);
/// The focused pane's outline when several panes show: CYAN at about 60 %, a hint rather than a
/// frame (ADR-0019 §4).
pub const FOCUS_SOFT: Rgba = CYAN.with_alpha(150);
/// Chip fills: the status colour at about 15 % over OBSIDIAN, opaque so a chip reads the same on
/// any card. A test keeps the status colour at 4.5:1 on each.
pub const WAITING_FILL: Rgba = Rgba::hex(0x48433A);
pub const DONE_FILL: Rgba = Rgba::hex(0x40453E);
pub const FAILED_FILL: Rgba = Rgba::hex(0x4C4240);

pub mod space {
    pub const XS: f32 = 4.0;
    pub const S: f32 = 6.0;
    pub const M: f32 = 8.0;
    pub const L: f32 = 10.0;
    pub const XL: f32 = 16.0;
    pub const XXL: f32 = 24.0;
}

pub mod radius {
    /// Buttons, chips, kbd, rows, fields, attention items.
    pub const CONTROL: f32 = 6.0;
    /// Panes, cards and floating surfaces.
    pub const CARD: f32 = 8.0;
}

/// Fixed chrome sizes.
pub mod size {
    /// The band at the top of the sidebar with the lockup, the version mark and the workspace.
    pub const BRAND_H: f32 = 44.0;
    /// The integrated title bar: a full-width row at the top of the window (ADR-0020).
    pub const TITLE_BAR_H: f32 = 36.0;
    /// Free space of the title bar that always stays, so the window can be moved.
    pub const TITLE_DRAG_MIN: f32 = 48.0;
    /// A caption button (minimise, maximise, close); the height is the bar's.
    pub const CAPTION_BUTTON_W: f32 = 46.0;
    /// The glyph of a caption button.
    pub const CAPTION_GLYPH: f32 = 10.0;
    /// How far the back square of the restore glyph sticks out.
    pub const CAPTION_RESTORE_OFFSET: f32 = 2.0;
    /// The band along the window edge that resizes it; the app sends it to Windows.
    pub const RESIZE_BAND: f32 = 6.0;
    pub const SIDEBAR_W: f32 = 240.0;
    /// The compact sidebar: monograms and status marks only (ADR-0021).
    pub const SIDEBAR_COMPACT_W: f32 = 56.0;
    pub const RIGHT_W: f32 = 300.0;
    /// Between cards, and between cards and the window edge.
    pub const GAP: f32 = 8.0;
    /// The project tab bar above the panes.
    pub const TAB_BAR_H: f32 = 30.0;
    /// A tab's widest label box; longer names are ellipsized.
    pub const TAB_MAX_W: f32 = 180.0;
    /// A button of the segmented control, such as the layout preset switcher.
    pub const SEGMENT_H: f32 = 22.0;
    /// Between the segmented control's track and its segments.
    pub const SEGMENT_INSET: f32 = 2.0;
    pub const PANE_HEADER_H: f32 = 30.0;
    /// Between a pane's frame and its terminal cells.
    pub const PANE_INSET: f32 = 6.0;
    pub const SECTION_H: f32 = 34.0;
    pub const ROW_H: f32 = 44.0;
    pub const CONTROL_H: f32 = 26.0;
    pub const CHIP_H: f32 = 18.0;
    pub const BADGE: f32 = 16.0;
    /// The status summary line of an expanded project block.
    pub const SUMMARY_H: f32 = 20.0;
    pub const BORDER: f32 = 1.0;
    /// Underlines and rings that mark focus or a warning: the focused tab, a field's caret, the
    /// bell flash around a pane.
    pub const FOCUS_RING: f32 = 2.0;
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
    /// One icon segment of the layout presets.
    pub const ICON_SEGMENT_W: f32 = 30.0;
    /// The side of the box the drawn icons (presets, panel and sidebar toggles) fit in.
    pub const ICON_BOX: f32 = 14.0;
    pub const SEARCH_W: f32 = 340.0;
    /// An arrow button of the split direction picker.
    pub const PICKER_BTN: f32 = 28.0;
    /// The branch name of a Git chip; longer names are ellipsized.
    pub const GIT_LABEL_MAX_W: f32 = 140.0;
    /// Narrower than this, the search bar is not drawn.
    pub const SEARCH_MIN_W: f32 = 120.0;
    pub const PALETTE_TOP: f32 = 120.0;
    /// A text field, select or key/value row of a form.
    pub const FIELD_H: f32 = 28.0;
    /// A project colour swatch (and the height of the "Auto" one).
    pub const SWATCH: f32 = 18.0;
    /// Height of a line of form text: a label or one line of a hint.
    pub const FORM_LINE_H: f32 = 16.0;
    /// Indent of each level of a session tree row.
    pub const TREE_INDENT: f32 = 16.0;
    /// The name and shell columns of a session card, and the least its folder field gets before
    /// the shell and the folder move to a second row.
    pub const SESSION_NAME_W: f32 = 96.0;
    pub const SESSION_SHELL_W: f32 = 148.0;
    pub const SESSION_FOLDER_MIN_W: f32 = 84.0;
    /// The least width of the list of a card's shell select, so its options are not cut.
    pub const SESSION_SHELL_LIST_W: f32 = 200.0;
    /// The drag handle at the left of a tree row.
    pub const TREE_HANDLE_W: f32 = 18.0;
    /// A toggle switch: the track and its knob.
    pub const SWITCH_W: f32 = 32.0;
    pub const SWITCH_H: f32 = 18.0;
    pub const SWITCH_KNOB: f32 = 12.0;
    /// The update popover's card.
    pub const POPOVER_W: f32 = 320.0;
    /// The line-number column of the TOML panel.
    pub const TOML_GUTTER_W: f32 = 34.0;
    /// The tree column of the Settings tab.
    pub const SETTINGS_TREE_W: f32 = 260.0;
    /// The TOML column of the Settings tab at its widest, and the least it gets before it is
    /// hidden.
    pub const SETTINGS_TOML_W: f32 = 420.0;
    pub const SETTINGS_TOML_MIN_W: f32 = 260.0;
    /// The form is never narrower than this; the TOML column gives way first. It gets
    /// `SETTINGS_FORM_PREF_W` when there is room.
    pub const SETTINGS_FORM_MIN_W: f32 = 340.0;
    pub const SETTINGS_FORM_PREF_W: f32 = 460.0;
    /// A form this wide lays its fields out in two columns.
    pub const SETTINGS_PAIR_W: f32 = 520.0;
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
    /// Section titles of panels and forms, written as given, in sentence case (ADR-0019 §7).
    pub const SECTION: Style = Style::new(12.0, FontRole::Ui, FontWeight::Medium, SILVER);
    /// A short navigation label in capitals, tracked out: the palette's prompt.
    pub const PROMPT: Style =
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

pub fn project_color(c: ProjectColor) -> Rgba {
    match c {
        ProjectColor::Periwinkle => PROJECT_PERIWINKLE,
        ProjectColor::Lilac => PROJECT_LILAC,
        ProjectColor::Violet => PROJECT_VIOLET,
        ProjectColor::Orchid => PROJECT_ORCHID,
        ProjectColor::Lime => PROJECT_LIME,
    }
}

/// `color` at [`PROJECT_TINT_ALPHA`]: a project colour as a quiet fill or line.
pub fn project_tint(color: Rgba) -> Rgba {
    color.with_alpha(PROJECT_TINT_ALPHA)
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

/// CPU as `"12.3%"`. A sample just below zero (the difference of two readings) shows as `0.0%`,
/// never `-0.0%`.
pub fn format_cpu(pct: f32) -> String {
    let pct = if pct > 0.0 { pct } else { 0.0 };
    format!("{pct:.1}%")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hue(c: Rgba) -> f32 {
        let (r, g, b) = (f32::from(c.r), f32::from(c.g), f32::from(c.b));
        let (max, min) = (r.max(g).max(b), r.min(g).min(b));
        let d = max - min;
        if d == 0.0 {
            return 0.0;
        }
        let h = if max == r {
            ((g - b) / d).rem_euclid(6.0)
        } else if max == g {
            (b - r) / d + 2.0
        } else {
            (r - g) / d + 4.0
        };
        h * 60.0
    }

    fn luminance(c: Rgba) -> f32 {
        let lin = |v: u8| {
            let v = f32::from(v) / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b)
    }

    fn contrast(a: Rgba, b: Rgba) -> f32 {
        let (la, lb) = (luminance(a), luminance(b));
        (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
    }

    #[test]
    fn cpu_never_shows_a_negative_zero() {
        assert_eq!(format_cpu(-0.0), "0.0%");
        assert_eq!(format_cpu(-0.01), "0.0%");
        assert_eq!(format_cpu(12.34), "12.3%");
    }

    #[test]
    fn text_reads_on_every_surface() {
        for (name, ink) in [("STAR", STAR), ("SILVER", SILVER), ("DIM", DIM)] {
            for (surface, fill) in [
                ("VOID", VOID),
                ("OBSIDIAN", OBSIDIAN),
                ("ELEVATED", ELEVATED),
            ] {
                let ratio = contrast(ink, fill);
                assert!(ratio >= 4.5, "{name} on {surface} has contrast {ratio:.2}");
            }
        }
    }

    #[test]
    fn chip_text_reads_on_its_fill() {
        for (name, ink, fill) in [
            ("Accent", VOID, CYAN),
            ("Progress", CYAN, NEBULA),
            ("Warning", WAITING, WAITING_FILL),
            ("Done", DONE, DONE_FILL),
            ("Failed", FAILED, FAILED_FILL),
        ] {
            let ratio = contrast(ink, fill);
            assert!(ratio >= 4.5, "{name} chip has contrast {ratio:.2}");
        }
    }

    #[test]
    fn project_palette_keeps_clear_of_reserved_colours() {
        for pc in ProjectColor::ALL {
            let c = project_color(pc);
            for (name, reserved) in [
                ("CYAN", CYAN),
                ("WORKING", WORKING),
                ("WAITING", WAITING),
                ("DONE", DONE),
                ("FAILED", FAILED),
            ] {
                let diff = (hue(c) - hue(reserved)).abs();
                let diff = diff.min(360.0 - diff);
                assert!(diff >= 30.0, "{pc:?} is {diff:.0} deg from {name}");
            }
            let ratio = contrast(c, OBSIDIAN);
            assert!(ratio >= 4.5, "{pc:?} has contrast {ratio:.2} on OBSIDIAN");
        }
    }

    #[test]
    fn monogram_initials_read_on_their_tint() {
        for pc in ProjectColor::ALL {
            let c = project_color(pc);
            let a = f32::from(PROJECT_TINT_ALPHA) / 255.0;
            let mix = |over: u8, under: u8| {
                (f32::from(over) * a + f32::from(under) * (1.0 - a)).round() as u8
            };
            let fill = Rgba {
                r: mix(c.r, OBSIDIAN.r),
                g: mix(c.g, OBSIDIAN.g),
                b: mix(c.b, OBSIDIAN.b),
                ..OBSIDIAN
            };
            let ratio = contrast(c, fill);
            assert!(ratio >= 4.5, "{pc:?} has contrast {ratio:.2} on its tint");
        }
    }
}
