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
