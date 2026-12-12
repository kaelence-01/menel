//! Tests of the design-system components with a fake text measure.

use menel_render::{FontRole, FontWeight, Icon, Rect};

use super::*;
use crate::view::canvas::Canvas;
use crate::view::theme::{self, DONE};

fn measure(t: &str, s: f32, _: FontRole, _: FontWeight, tracking: f32) -> f32 {
    t.chars().count() as f32 * s * 0.6 * (1.0 + tracking)
}

const ALL_DOTS: [Dot; 8] = [
    Dot::Starting,
    Dot::Working,
    Dot::Waiting,
    Dot::Idle,
    Dot::Done,
    Dot::Failed,
    Dot::Shell,
    Dot::Ended,
];

fn area(w: f32, h: f32) -> Rect {
    rect(0.0, 0.0, w, h)
}

#[test]
fn card_has_a_nebula_border() {
    let mut m = measure;
    let mut c = Canvas::new(1.0, VOID, &mut m);
    card(&mut c, area(100.0, 80.0));
    let r = &c.frame.rects[0];
    assert_eq!(r.color, OBSIDIAN);
    assert_eq!(r.border.map(|b| b.color), Some(NEBULA));
    assert_eq!(r.radius, 6.0);
}

#[test]
fn section_heading_is_uppercase_with_divider() {
    let mut m = measure;
    let mut c = Canvas::new(1.0, VOID, &mut m);
    let band = section_heading(&mut c, area(300.0, 200.0), "Sessions");
    assert_eq!(band.h, size::SECTION_H);
    assert_eq!(c.frame.texts[0].text, "SESSIONS");
    assert!(c.frame.rects.iter().any(|r| r.color == NEBULA));
}

#[test]
fn chip_pushes_status_shape_and_label() {
    for dot in ALL_DOTS {
        let mut m = measure;
        let mut c = Canvas::new(1.0, VOID, &mut m);
        let r = status_chip(&mut c, 10.0, 50.0, dot, "label");
        assert_eq!(r.h, size::CHIP_H);
        assert_eq!(c.frame.icons.len(), 1);
        assert_eq!(c.frame.icons[0].icon, theme::status_icon(dot));
        assert_eq!(c.frame.icons[0].color, theme::status_color(dot));
        assert_eq!(c.frame.texts[0].text, "label");
        assert_eq!(c.frame.rects[0].border.map(|b| b.color), Some(NEBULA_2));
        let want = if matches!(dot, Dot::Shell | Dot::Ended) {
            SILVER
        } else {
            theme::status_color(dot)
        };
        assert_eq!(c.frame.texts[0].color, want);
    }
}

#[test]
fn chip_grows_with_its_label() {
    let mut m = measure;
    let mut c = Canvas::new(1.0, VOID, &mut m);
    let short = status_chip(&mut c, 0.0, 20.0, Dot::Done, "ok");
    let long = status_chip(&mut c, 0.0, 20.0, Dot::Done, "completed");
    assert!(long.w > short.w);
}

#[test]
fn shell_mark_is_smaller() {
    let mut m = measure;
    let mut c = Canvas::new(1.0, VOID, &mut m);
    status_mark(&mut c, 20.0, 20.0, Dot::Shell);
    status_mark(&mut c, 20.0, 20.0, Dot::Working);
    assert!(c.frame.icons[0].rect.w < c.frame.icons[1].rect.w);
    assert_eq!(c.frame.icons[1].rect.w, size::STATUS_MARK);
}

#[test]
fn primary_button_is_cyan_and_secondary_is_not() {
    let mut m = measure;
    let mut c = Canvas::new(1.0, VOID, &mut m);
    let p = button(&mut c, 200.0, 10.0, "Open", ButtonKind::Primary);
    assert_eq!(c.frame.rects[0].color, CYAN);
    assert_eq!(c.frame.texts[0].color, VOID);
    assert_eq!(p.x + p.w, 200.0);
    assert_eq!(p.h, size::CONTROL_H);
    button(&mut c, 200.0, 50.0, "Dismiss", ButtonKind::Secondary);
    assert_eq!(c.frame.rects[1].color, NEBULA);
    assert_eq!(c.frame.rects[1].border.map(|b| b.color), Some(NEBULA_2));
    assert_eq!(c.frame.texts[1].color, STAR);
}

#[test]
fn badge_shows_the_count() {
    let mut m = measure;
    let mut c = Canvas::new(1.0, VOID, &mut m);
    let r = badge(&mut c, 100.0, 20.0, 7, WAITING);
    assert_eq!(c.frame.texts[0].text, "7");
    assert_eq!(c.frame.rects[0].color, WAITING);
    assert!(r.w >= size::BADGE);
    assert_eq!(r.x + r.w, 100.0);
}

#[test]
fn kbd_draws_its_keys() {
    let mut m = measure;
    let mut c = Canvas::new(1.0, VOID, &mut m);
    let r = kbd(&mut c, 10.0, 20.0, "Ctrl+K");
    assert_eq!(c.frame.texts[0].text, "Ctrl+K");
    assert_eq!(c.frame.rects[0].border.map(|b| b.color), Some(NEBULA_2));
    assert_eq!(r.x, 10.0);
}

fn meter_fill_colour(fraction: f32) -> (menel_render::Rgba, f32) {
    let mut m = measure;
    let mut c = Canvas::new(1.0, VOID, &mut m);
    meter(&mut c, area(100.0, 10.0), fraction);
    let fill = &c.frame.rects[1];
    (fill.color, fill.rect.w)
}

#[test]
fn meter_colours_follow_the_unclamped_fraction() {
    assert_eq!(meter_fill_colour(0.5).0, WORKING);
    assert_eq!(meter_fill_colour(0.85).0, WAITING);
    assert_eq!(meter_fill_colour(1.2).0, FAILED);
}

#[test]
fn meter_fill_is_clamped() {
    assert_eq!(meter_fill_colour(1.2).1, 100.0);
    assert_eq!(meter_fill_colour(0.5).1, 50.0);
    let mut m = measure;
    let mut c = Canvas::new(1.0, VOID, &mut m);
    meter(&mut c, area(100.0, 10.0), -1.0);
    assert_eq!(c.frame.rects.len(), 1);
}

#[test]
fn sparkline_scales_bars_to_the_max() {
    let mut m = measure;
    let mut c = Canvas::new(1.0, VOID, &mut m);
    sparkline(&mut c, area(44.0, 14.0), &[1.0, 2.0, 4.0, 0.0], DONE);
    let bars = &c.frame.rects;
    assert_eq!(bars.len(), 3);
    assert_eq!(bars[2].rect.h, 14.0);
    assert_eq!(bars[1].rect.h, 7.0);
    assert!(bars.iter().all(|b| b.color == DONE));
    assert!(bars[0].rect.x < bars[2].rect.x);
}

#[test]
fn sparkline_keeps_the_newest_samples() {
    let mut m = measure;
    let mut c = Canvas::new(1.0, VOID, &mut m);
    let samples: Vec<f32> = (1..=100).map(|v| v as f32).collect();
    sparkline(&mut c, area(20.0, 10.0), &samples, DONE);
    assert_eq!(c.frame.rects.len(), 10);
    assert_eq!(c.frame.rects[9].rect.h, 10.0);
}

#[test]
fn sparkline_draws_nothing_without_data() {
    let mut m = measure;
    let mut c = Canvas::new(1.0, VOID, &mut m);
    sparkline(&mut c, area(44.0, 14.0), &[], DONE);
    sparkline(&mut c, area(44.0, 14.0), &[0.0, 0.0], DONE);
    assert!(c.frame.rects.is_empty());
}

#[test]
fn selected_row_has_a_cyan_edge() {
    let mut m = measure;
    let mut c = Canvas::new(1.0, VOID, &mut m);
    list_row(&mut c, area(200.0, 44.0), true);
    assert_eq!(c.frame.rects[0].color, NEBULA);
    let edge = &c.frame.rects[1];
    assert_eq!(edge.color, CYAN);
    assert_eq!(edge.rect.w, size::ROW_EDGE);
}

#[test]
fn plain_row_draws_nothing() {
    let mut m = measure;
    let mut c = Canvas::new(1.0, VOID, &mut m);
    list_row(&mut c, area(200.0, 44.0), false);
    assert!(c.frame.rects.is_empty());
}

#[test]
fn lockup_has_symbol_and_wordmark() {
    let mut m = measure;
    let mut c = Canvas::new(1.0, VOID, &mut m);
    let r = lockup(&mut c, 10.0, 30.0);
    assert_eq!(c.frame.icons[0].icon, Icon::Symbol);
    assert_eq!(c.frame.icons[0].color, CYAN);
    assert_eq!(c.frame.texts[0].text, "MENEL");
    assert_eq!(c.frame.texts[0].role, FontRole::Brand);
    assert!(r.w > size::SYMBOL);
}

#[test]
fn monogram_tints_with_the_project_colour_and_is_neutral_without() {
    let mut m = measure;
    let mut c = Canvas::new(1.0, VOID, &mut m);
    let r = monogram(
        &mut c,
        10.0,
        30.0,
        size::SYMBOL,
        "AF",
        Some(theme::PROJECT_LIME),
    );
    assert_eq!((r.w, r.h), (size::SYMBOL, size::SYMBOL));
    assert_eq!(c.frame.rects[0].color, project_tint(theme::PROJECT_LIME));
    assert_eq!(c.frame.texts[0].text, "AF");
    assert_eq!(c.frame.texts[0].color, theme::PROJECT_LIME);

    let mut c = Canvas::new(1.0, VOID, &mut m);
    monogram(&mut c, 10.0, 30.0, size::BADGE, "SE", None);
    assert_eq!(c.frame.rects[0].color, NEBULA_2);
    assert_eq!(c.frame.texts[0].color, STAR);
}

#[test]
fn icon_button_is_a_square_ending_at_right() {
    let mut m = measure;
    let mut c = Canvas::new(1.0, VOID, &mut m);
    let r = icon_button(&mut c, 100.0, 30.0, "+");
    assert_eq!((r.x + r.w, r.w, r.h), (100.0, size::SYMBOL, size::SYMBOL));
    assert_eq!(c.frame.texts[0].text, "+");
}

#[test]
fn components_scale_with_the_canvas() {
    let mut m = measure;
    let mut c = Canvas::new(2.0, VOID, &mut m);
    let r = button(&mut c, 400.0, 0.0, "Open", ButtonKind::Primary);
    assert_eq!(r.h, size::CONTROL_H * 2.0);
}

#[test]
fn catalogue_survives_any_size() {
    for (w, h) in [(1440.0, 1100.0), (200.0, 100.0), (0.0, 0.0)] {
        let mut m = measure;
        let mut c = Canvas::new(1.0, VOID, &mut m);
        catalogue(&mut c, area(w, h));
        assert!(!c.frame.rects.is_empty());
    }
}

#[test]
fn catalogue_shows_every_status_and_role() {
    let mut m = measure;
    let mut c = Canvas::new(1.0, VOID, &mut m);
    catalogue(&mut c, area(1440.0, 1100.0));
    for dot in ALL_DOTS {
        assert!(
            c.frame
                .icons
                .iter()
                .any(|i| i.icon == theme::status_icon(dot) && i.color == theme::status_color(dot)),
            "{dot:?}"
        );
    }
    for label in [
        "Working", "Waiting", "Failed", "Ended", "MENEL", "STATUS", "AF",
    ] {
        assert!(c.frame.texts.iter().any(|t| t.text == label), "{label}");
    }
}

#[test]
fn tab_marks_focus_with_a_cyan_underline_and_star_text() {
    let mut m = measure;
    let mut c = Canvas::new(1.0, VOID, &mut m);
    let r = tab(&mut c, 10.0, 50.0, "main", Dot::Working, 0, false, true);
    assert_eq!(r.h, size::TAB_BAR_H);
    let ring = c.frame.rects.iter().find(|p| p.color == CYAN).unwrap();
    assert_eq!(ring.rect.h, size::FOCUS_RING);
    assert_eq!((ring.rect.x, ring.rect.w), (r.x, r.w));
    assert_eq!(c.frame.texts[0].color, STAR);
    assert_eq!(c.frame.icons[0].color, theme::status_color(Dot::Working));
}

#[test]
fn unfocused_tab_is_silver_without_an_underline() {
    let mut m = measure;
    let mut c = Canvas::new(1.0, VOID, &mut m);
    tab(&mut c, 0.0, 20.0, "main", Dot::Done, 0, false, false);
    assert!(c.frame.rects.is_empty());
    assert_eq!(c.frame.texts[0].color, SILVER);
}

#[test]
fn sub_agent_tab_has_an_arrow_and_hidden_tab_is_dim_with_its_shape() {
    let mut m = measure;
    let mut c = Canvas::new(1.0, VOID, &mut m);
    tab(&mut c, 0.0, 20.0, "sub", Dot::Failed, 1, true, false);
    assert_eq!(c.frame.texts[0].text, "↳ sub");
    assert_eq!(c.frame.texts[0].color, DIM);
    assert_eq!(c.frame.icons[0].icon, theme::status_icon(Dot::Failed));
    assert_eq!(c.frame.icons[0].color, DIM);
}

#[test]
fn tab_width_matches_the_drawn_tab_and_is_capped() {
    let mut m = measure;
    let mut c = Canvas::new(1.0, VOID, &mut m);
    let r = tab(&mut c, 0.0, 20.0, "main", Dot::Idle, 0, false, false);
    assert_eq!(r.w, tab_width(&mut c, "main", 0));
    let long = "x".repeat(200);
    assert_eq!(tab_width(&mut c, &long, 0), size::TAB_MAX_W);
}

#[test]
fn segmented_returns_ordered_buttons_ending_at_right_with_one_selected() {
    let mut m = measure;
    let mut c = Canvas::new(1.0, VOID, &mut m);
    let rs = segmented(&mut c, 400.0, 20.0, &["Focus", "Grid", "Columns"], Some(1));
    assert_eq!(rs.len(), 3);
    assert!(rs[0].x < rs[1].x && rs[1].x < rs[2].x);
    assert_eq!(rs[2].x + rs[2].w, 400.0);
    assert!(rs.iter().all(|r| r.h == size::SEGMENT_H));
    let cyan = c
        .frame
        .rects
        .iter()
        .filter(|p| p.border.map(|b| b.color) == Some(CYAN))
        .count();
    assert_eq!(cyan, 1);
    assert!(segmented(&mut c, 10.0, 5.0, &[], None).is_empty());
}

#[test]
fn drop_preview_is_a_cyan_tint_with_a_cyan_ring() {
    let mut m = measure;
    let mut c = Canvas::new(1.0, VOID, &mut m);
    let r = rect(10.0, 20.0, 200.0, 100.0);
    c.set_popup(true);
    drop_preview(&mut c, r);
    assert_eq!(c.frame.popup.rects.len(), 1);
    let fill = &c.frame.popup.rects[0];
    assert_eq!((fill.rect, fill.color), (r, theme::DROP_FILL));
    assert_eq!(fill.color.r, CYAN.r);
    assert!(fill.color.a > 0 && fill.color.a < 128);
    let ring = &c.frame.overlay[0];
    assert_eq!(ring.rect, r);
    let border = ring.border.unwrap();
    assert_eq!((border.color, border.width), (CYAN, size::FOCUS_RING));
}

#[test]
fn direction_picker_lays_a_pad_of_four_arrows_around_an_empty_centre() {
    let mut m = measure;
    let mut c = Canvas::new(1.0, VOID, &mut m);
    let pane = rect(0.0, 0.0, 400.0, 240.0);
    c.set_popup(true);
    let arrows = direction_picker(&mut c, pane);
    let at = |side| arrows.iter().find(|(s, _)| *s == side).unwrap().1;
    let (up, left, right, down) = (
        at(Side::Up),
        at(Side::Left),
        at(Side::Right),
        at(Side::Down),
    );
    for r in [up, left, right, down] {
        assert_eq!((r.w, r.h), (size::PICKER_BTN, size::PICKER_BTN));
    }
    assert_eq!(up.x, down.x);
    assert_eq!(left.y, right.y);
    assert!(left.x < up.x && up.x < right.x && up.y < left.y && left.y < down.y);
    // The centre cell is empty: Left and Right are two buttons apart.
    assert!(right.x - left.x > 2.0 * size::PICKER_BTN);
    assert_eq!(c.frame.popup.rects[0].color, theme::SCRIM);
    let glyphs: Vec<&str> = c
        .frame
        .popup
        .texts
        .iter()
        .map(|t| t.text.as_str())
        .collect();
    for g in ["↑", "←", "→", "↓"] {
        assert!(glyphs.contains(&g), "{g}");
    }
    assert!(glyphs.contains(&PICKER_HINT));
}

#[test]
fn direction_picker_splits_the_hint_in_a_narrow_pane() {
    let mut m = measure;
    let mut c = Canvas::new(1.0, VOID, &mut m);
    c.set_popup(true);
    direction_picker(&mut c, rect(0.0, 0.0, 200.0, 240.0));
    let texts: Vec<&str> = c
        .frame
        .popup
        .texts
        .iter()
        .map(|t| t.text.as_str())
        .collect();
    assert!(texts.iter().any(|t| t.starts_with("Arrow keys")));
    assert!(texts.contains(&"Esc cancels"));
    assert!(!texts.contains(&PICKER_HINT));
}

fn chip(label: &str, changed: u32, ahead: u32, behind: u32) -> GitChip {
    GitChip {
        label: label.into(),
        changed,
        ahead,
        behind,
    }
}

#[test]
fn git_chip_shows_the_branch_and_only_the_counters_that_are_not_zero() {
    let mut m = measure;
    let mut c = Canvas::new(1.0, VOID, &mut m);
    let r = git_chip(&mut c, 10.0, 50.0, &chip("develop", 3, 1, 0));
    let texts: Vec<_> = c.frame.texts.iter().map(|t| t.text.as_str()).collect();
    assert_eq!(texts, ["⎇", "develop", "●3", "↑1"]);
    let color = |s: &str| c.frame.texts.iter().find(|t| t.text == s).unwrap().color;
    assert_eq!(color("●3"), WAITING);
    assert_eq!(
        (color("⎇"), color("develop"), color("↑1")),
        (SILVER, SILVER, SILVER)
    );
    assert_eq!((r.x, r.h), (10.0, size::CHIP_H));

    let mut c = Canvas::new(1.0, VOID, &mut m);
    git_chip(&mut c, 0.0, 50.0, &chip("main", 0, 0, 0));
    assert_eq!(c.frame.texts.len(), 2);
    let mut c = Canvas::new(1.0, VOID, &mut m);
    git_chip(&mut c, 0.0, 50.0, &chip("main", 0, 0, 2));
    assert_eq!(c.frame.texts.last().unwrap().text, "↓2");
}

#[test]
fn git_chip_width_matches_the_drawn_chip_and_the_label_is_capped() {
    let mut m = measure;
    let mut c = Canvas::new(1.0, VOID, &mut m);
    for g in [chip("a", 0, 0, 0), chip("develop", 12, 3, 4)] {
        let w = git_chip_width(&mut c, &g);
        assert_eq!(git_chip(&mut c, 0.0, 0.0, &g).w, w);
    }
    let long = chip(
        "feature/a-very-long-branch-name-that-keeps-going-and-going",
        0,
        0,
        0,
    );
    let w = git_chip_width(&mut c, &long);
    let glyph = c.width("⎇", text::META);
    assert!(w <= glyph + space::XS + size::GIT_LABEL_MAX_W + 0.01, "{w}");
    git_chip(&mut c, 0.0, 0.0, &long);
    let drawn = c
        .frame
        .texts
        .iter()
        .find(|t| t.text.contains('…'))
        .is_some();
    assert!(drawn);
}

#[test]
fn wrap_lines_breaks_at_spaces_and_newlines_and_keeps_long_words_whole() {
    let mut m = measure;
    let mut c = Canvas::new(1.0, VOID, &mut m);
    let st = text::BODY;
    let one = c.width("aaa bbb", st);
    assert_eq!(wrap_lines(&mut c, "aaa bbb", st, one), ["aaa bbb"]);
    assert_eq!(wrap_lines(&mut c, "aaa bbb", st, one - 1.0), ["aaa", "bbb"]);
    assert_eq!(wrap_lines(&mut c, "a\nb", st, 1000.0), ["a", "b"]);
    assert_eq!(
        wrap_lines(&mut c, "x unbreakable", st, 20.0),
        ["x", "unbreakable"]
    );
    assert!(wrap_lines(&mut c, "", st, 100.0).is_empty());
}

#[test]
fn error_block_is_failed_on_void_and_as_tall_as_it_says() {
    let mut m = measure;
    let mut c = Canvas::new(1.0, VOID, &mut m);
    let message = "3 uncommitted changes in this folder. MENEL does not stash them.";
    let r = error_block(&mut c, 10.0, 20.0, 400.0, message);
    assert_eq!((r.x, r.y, r.w), (10.0, 20.0, 400.0));
    assert_eq!(r.h, error_block_height(&mut c, 400.0, message));
    let fill = &c.frame.rects[0];
    assert_eq!(fill.color, VOID);
    assert_eq!(fill.border.map(|b| b.color), Some(FAILED));
    assert_eq!(c.frame.icons.len(), 1);
    assert_eq!(c.frame.icons[0].icon, theme::status_icon(Dot::Failed));
    assert!(c.frame.texts.iter().all(|t| t.color == FAILED));
}

#[test]
fn error_block_wraps_when_narrow_and_stops_at_four_lines() {
    let mut m = measure;
    let mut c = Canvas::new(1.0, VOID, &mut m);
    let message = "word ".repeat(60);
    let wide = error_block_height(&mut c, 2000.0, &message);
    let narrow = error_block_height(&mut c, 200.0, &message);
    assert!(narrow > wide);
    assert_eq!(
        narrow,
        2.0 * space::M + 4.0 * space::XL,
        "at most four lines"
    );
    let mut c = Canvas::new(1.0, VOID, &mut m);
    error_block(&mut c, 0.0, 0.0, 200.0, &message);
    assert_eq!(c.frame.texts.len(), 4);
    assert!(c.frame.texts.last().unwrap().text.ends_with('…'));
}

fn border_of(c: &Canvas<'_>, i: usize) -> Option<Rgba> {
    c.frame.rects[i].border.map(|b| b.color)
}

#[test]
fn text_field_border_follows_its_state() {
    for (focused, error, want) in [
        (false, false, NEBULA),
        (true, false, CYAN),
        (false, true, FAILED),
        (true, true, FAILED),
    ] {
        let mut m = measure;
        let mut c = Canvas::new(1.0, VOID, &mut m);
        let r = text_field(
            &mut c,
            rect(10.0, 10.0, 200.0, size::FIELD_H),
            "x",
            "",
            focused,
            error,
        );
        assert_eq!(border_of(&c, 0), Some(want), "{focused} {error}");
        assert_eq!((r.w, r.h), (200.0, size::FIELD_H));
        assert_eq!(c.frame.rects[0].color, VOID);
    }
}

#[test]
fn text_field_shows_the_value_or_the_placeholder_and_a_caret_only_when_focused() {
    let r = rect(0.0, 0.0, 200.0, size::FIELD_H);
    let mut m = measure;
    let mut c = Canvas::new(1.0, VOID, &mut m);
    text_field(&mut c, r, "", "my-project", false, false);
    assert_eq!(c.frame.texts[0].text, "my-project");
    assert_eq!(c.frame.texts[0].color, SILVER);
    assert_eq!(c.frame.rects.len(), 1, "no caret");

    let mut m = measure;
    let mut c = Canvas::new(1.0, VOID, &mut m);
    text_field(&mut c, r, "api", "my-project", true, false);
    assert_eq!(c.frame.texts[0].text, "api");
    assert_eq!(c.frame.texts[0].color, STAR);
    let caret = c.frame.rects.last().unwrap();
    assert_eq!(caret.color, CYAN);
    let text_end = c.frame.texts[0].x
        + measure(
            "api",
            text::BODY.size,
            FontRole::Ui,
            FontWeight::Regular,
            0.0,
        );
    assert_eq!(caret.rect.x, text_end);

    let mut m = measure;
    let mut c = Canvas::new(1.0, VOID, &mut m);
    text_field(&mut c, r, "", "my-project", true, false);
    assert_eq!(
        c.frame.texts[0].text, "my-project",
        "the placeholder stays under the caret"
    );
    assert_eq!(c.frame.rects.last().unwrap().color, CYAN);
}

#[test]
fn text_field_clips_a_long_value_inside_its_box() {
    let long = "C:\\a\\very\\long\\path\\that\\does\\not\\fit\\in\\the\\box";
    let r = rect(0.0, 0.0, 120.0, size::FIELD_H);
    let inner = r.w - 2.0 * space::M;
    for focused in [false, true] {
        let mut m = measure;
        let mut c = Canvas::new(1.0, VOID, &mut m);
        text_field(&mut c, r, long, "", focused, false);
        let t = &c.frame.texts[0];
        assert!(t.text.contains('…'), "{}", t.text);
        let w = measure(&t.text, t.size, FontRole::Ui, FontWeight::Regular, 0.0);
        assert!(w <= inner, "{w} > {inner}");
        // A focused field keeps the end of the value, an unfocused one the start.
        assert_eq!(t.text.ends_with(&long[long.len() - 4..]), focused);
        if focused {
            let caret = c.frame.rects.last().unwrap();
            assert!(caret.rect.x + caret.rect.w <= r.x + r.w - space::M + 0.01);
        }
    }
}

#[test]
fn field_label_and_hint_use_the_form_roles() {
    let mut m = measure;
    let mut c = Canvas::new(1.0, VOID, &mut m);
    let l = field_label(&mut c, 10.0, 20.0, "Name");
    assert_eq!((l.x, l.y, l.h), (10.0, 20.0, size::FORM_LINE_H));
    assert_eq!(c.frame.texts[0].size, text::LABEL.size);

    let h = field_hint(
        &mut c,
        10.0,
        50.0,
        90.0,
        "one two three four five six seven",
    );
    assert!(h.h >= 2.0 * size::FORM_LINE_H, "wrapped in a narrow width");
    assert_eq!(h.h % size::FORM_LINE_H, 0.0);
    assert!(c.frame.texts[1..].iter().all(|t| t.color == SILVER));

    let e = field_error(&mut c, 10.0, 200.0, 400.0, "Bad name");
    assert_eq!(e.h, size::FORM_LINE_H);
    assert_eq!(c.frame.texts.last().unwrap().color, FAILED);
}

#[test]
fn select_shows_the_value_and_an_arrow_at_the_right() {
    let mut m = measure;
    let mut c = Canvas::new(1.0, VOID, &mut m);
    let r = rect(0.0, 0.0, 200.0, size::FIELD_H);
    select(&mut c, r, "wsl:Ubuntu", true);
    assert_eq!(border_of(&c, 0), Some(CYAN));
    assert_eq!(c.frame.texts[0].text, "▾");
    let arrow = &c.frame.texts[0];
    assert!(arrow.x > r.x + r.w / 2.0);
    let w = measure("▾", arrow.size, FontRole::Ui, FontWeight::Regular, 0.0);
    assert!((arrow.x + w - (r.x + r.w - space::M)).abs() < 0.01);
    assert_eq!(c.frame.texts[1].text, "wsl:Ubuntu");
    assert!(c.frame.texts[1].x + c.frame.texts[1].max_width.unwrap() <= arrow.x);

    let mut m = measure;
    let mut c = Canvas::new(1.0, VOID, &mut m);
    select(&mut c, r, "pwsh", false);
    assert_eq!(border_of(&c, 0), Some(NEBULA));
}

#[test]
fn swatches_offer_auto_and_every_project_colour_with_one_ringed() {
    let mut m = measure;
    let mut c = Canvas::new(1.0, VOID, &mut m);
    let out = swatches(&mut c, 10.0, 40.0, Some(ProjectColor::Lilac));
    assert_eq!(out.len(), 1 + ProjectColor::ALL.len());
    assert_eq!(out[0].0, None);
    let colours: Vec<_> = out[1..].iter().map(|(p, _)| p.unwrap()).collect();
    assert_eq!(colours, ProjectColor::ALL);
    for pair in out.windows(2) {
        assert!(
            pair[1].1.x >= pair[0].1.x + pair[0].1.w,
            "ordered, no overlap"
        );
    }
    for (p, r) in &out[1..] {
        assert_eq!((r.w, r.h), (size::SWATCH, size::SWATCH));
        assert!(
            c.frame
                .rects
                .iter()
                .any(|f| f.rect == *r && f.color == theme::project_color(p.unwrap()))
        );
    }
    let rings: Vec<_> = c
        .frame
        .rects
        .iter()
        .filter(|r| r.border.map(|b| b.color) == Some(CYAN))
        .collect();
    assert_eq!(rings.len(), 1);
    let lilac = out
        .iter()
        .find(|(p, _)| *p == Some(ProjectColor::Lilac))
        .unwrap()
        .1;
    assert!(rings[0].rect.x < lilac.x && rings[0].rect.w > lilac.w);
}

#[test]
fn swatches_ring_auto_when_nothing_is_chosen() {
    let mut m = measure;
    let mut c = Canvas::new(1.0, VOID, &mut m);
    let out = swatches(&mut c, 0.0, 20.0, None);
    let auto = out[0].1;
    let ringed: Vec<_> = c
        .frame
        .rects
        .iter()
        .filter(|r| r.border.map(|b| b.color) == Some(CYAN))
        .collect();
    assert_eq!(ringed.len(), 1);
    assert_eq!(ringed[0].rect, auto);
    assert_eq!(c.frame.texts[0].text, "Auto");
    assert_eq!(c.frame.texts[0].color, STAR);
}

#[test]
fn swatch_hits_are_found_by_point() {
    let mut m = measure;
    let mut c = Canvas::new(1.0, VOID, &mut m);
    let out = swatches(&mut c, 10.0, 40.0, None);
    let at = |x: f32, y: f32| {
        out.iter()
            .find(|(_, r)| x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h)
            .map(|(p, _)| *p)
    };
    for (p, r) in &out {
        assert_eq!(at(r.x + r.w / 2.0, r.y + r.h / 2.0), Some(*p));
    }
    assert_eq!(at(0.0, 0.0), None);
}

#[test]
fn key_value_row_lays_two_fields_and_a_remove_button() {
    let mut m = measure;
    let mut c = Canvas::new(1.0, VOID, &mut m);
    let row = rect(10.0, 10.0, 400.0, size::FIELD_H);
    let (k, v, x) = key_value_row(&mut c, row, "RUST_LOG", "debug", Some(1));
    assert_eq!((k.x, k.y, k.h), (row.x, row.y, row.h));
    assert!(v.x >= k.x + k.w, "value after key");
    assert_eq!(k.w, v.w);
    assert_eq!(x.x + x.w, row.x + row.w);
    assert!(v.x + v.w <= x.x);
    assert_eq!((x.w, x.h), (size::SYMBOL, size::SYMBOL));
    assert!((x.y + x.h / 2.0 - (row.y + row.h / 2.0)).abs() < 0.01);
    assert!(c.frame.texts.iter().any(|t| t.text == "×"));
    let borders: Vec<_> = c
        .frame
        .rects
        .iter()
        .filter(|r| r.rect == k || r.rect == v)
        .map(|r| r.border.map(|b| b.color))
        .collect();
    assert_eq!(borders, [Some(NEBULA), Some(CYAN)]);
}

#[test]
fn key_value_row_survives_a_tiny_row() {
    let mut m = measure;
    let mut c = Canvas::new(1.0, VOID, &mut m);
    let (k, v, _) = key_value_row(&mut c, rect(0.0, 0.0, 10.0, size::FIELD_H), "a", "b", None);
    assert!(k.w >= 0.0 && v.w >= 0.0);
}

#[test]
fn sheet_dims_the_area_and_returns_its_card_content() {
    let mut m = measure;
    let mut c = Canvas::new(1.0, VOID, &mut m);
    let a = rect(100.0, 50.0, 800.0, 500.0);
    let content = sheet(&mut c, a);
    assert_eq!((c.frame.rects[0].rect, c.frame.rects[0].color), (a, SCRIM));
    let frame = c.frame.rects[1].rect;
    assert_eq!(c.frame.rects[1].color, OBSIDIAN);
    assert_eq!(
        frame,
        rect(
            a.x + space::XXL,
            a.y + space::XXL,
            a.w - 2.0 * space::XXL,
            a.h - 2.0 * space::XXL
        )
    );
    assert_eq!(
        content,
        rect(
            frame.x + space::XL,
            frame.y + space::XL,
            frame.w - 2.0 * space::XL,
            frame.h - 2.0 * space::XL
        )
    );

    let mut m = measure;
    let mut c = Canvas::new(1.0, VOID, &mut m);
    let tiny = sheet(&mut c, rect(0.0, 0.0, 10.0, 10.0));
    assert_eq!((tiny.w, tiny.h), (0.0, 0.0));
}

#[test]
fn form_components_scale_with_the_canvas() {
    let mut m = measure;
    let mut c = Canvas::new(2.0, VOID, &mut m);
    let h = c.px(size::FIELD_H);
    let r = text_field(&mut c, rect(0.0, 0.0, 300.0, h), "a", "", false, false);
    assert_eq!(r.h, size::FIELD_H * 2.0);
    let out = swatches(&mut c, 0.0, 100.0, None);
    assert_eq!(out[1].1.w, size::SWATCH * 2.0);
}

#[test]
fn catalogue_has_a_form_card() {
    let mut m = measure;
    let mut c = Canvas::new(1.0, VOID, &mut m);
    catalogue(&mut c, area(1440.0, 1420.0));
    for label in ["FORM", "Name", "my-project", "Auto", "▾", "×"] {
        assert!(c.frame.texts.iter().any(|t| t.text == label), "{label}");
    }
    assert!(
        c.frame
            .rects
            .iter()
            .any(|r| r.border.map(|b| b.color) == Some(FAILED) && r.color == VOID)
    );
}
