use super::*;

fn engine(cols: u16, rows: u16, input: &str) -> AlacrittyEngine {
    let mut e = AlacrittyEngine::new(cols, rows);
    e.feed(input.as_bytes());
    e
}

fn cursor_visible(e: &AlacrittyEngine) -> bool {
    e.term.mode().contains(TermMode::SHOW_CURSOR)
}

/// Replays `a`'s VT snapshot into a fresh engine and asserts it matches `a` cell by cell.
fn assert_round_trip(a: &AlacrittyEngine) -> AlacrittyEngine {
    let (cols, rows) = a.size();
    let mut b = AlacrittyEngine::new(cols, rows);
    b.feed(&a.snapshot_vt());
    assert_eq!(b.snapshot_text(), a.snapshot_text());
    assert_eq!(b.cursor(), a.cursor());
    assert_eq!(b.alt_screen(), a.alt_screen());
    assert_eq!(cursor_visible(&b), cursor_visible(a));
    for row in 0..usize::from(rows) {
        for col in 0..usize::from(cols) {
            assert_eq!(
                b.cell_for_test(row, col),
                a.cell_for_test(row, col),
                "cell ({row},{col})"
            );
        }
    }
    b
}

#[test]
fn plain_text_and_trailing_spaces() {
    let e = engine(10, 3, "hi   \r\nthere  ");
    assert_eq!(e.snapshot_text(), ["hi", "there", ""]);
    assert_eq!(e.cursor(), (7, 1));
    assert_eq!(e.size(), (10, 3));
}

#[test]
fn wrapping_and_scrolling() {
    let e = engine(5, 3, "abcdefgh");
    assert_eq!(e.snapshot_text(), ["abcde", "fgh", ""]);
    let e = engine(5, 3, "1\r\n2\r\n3\r\n4\r\n5");
    assert_eq!(e.snapshot_text(), ["3", "4", "5"]);
    assert_eq!(e.cursor(), (1, 2));
}

#[test]
fn colors_and_attributes_are_tracked() {
    let e = engine(
        20,
        2,
        "\x1b[1;3;4;9mA\x1b[0m\x1b[31;42mB\x1b[0m\x1b[38;5;200mC\x1b[48;2;1;2;3mD\x1b[0;7;2mE",
    );
    let (c, _, fg, bg, fl) = e.cell_for_test(0, 0);
    assert_eq!(c, 'A');
    assert_eq!(fg, Color::Named(NamedColor::Foreground));
    assert_eq!(bg, Color::Named(NamedColor::Background));
    assert!(fl.contains(Flags::BOLD | Flags::ITALIC | Flags::UNDERLINE | Flags::STRIKEOUT));
    let (_, _, fg, bg, _) = e.cell_for_test(0, 1);
    assert_eq!(fg, Color::Named(NamedColor::Red));
    assert_eq!(bg, Color::Named(NamedColor::Green));
    assert_eq!(e.cell_for_test(0, 2).2, Color::Indexed(200));
    assert!(matches!(e.cell_for_test(0, 3).3, Color::Spec(_)));
    assert!(
        e.cell_for_test(0, 4)
            .4
            .contains(Flags::INVERSE | Flags::DIM)
    );
}

#[test]
fn snapshot_vt_round_trip_with_styles_wide_chars_and_cursor() {
    let mut a = AlacrittyEngine::new(12, 5);
    a.feed(
        "\x1b[1;31mred bold\x1b[0m \x1b[48;2;10;20;30m  \x1b[0m\r\n\
         \x1b[38;5;99;4mindexed\x1b[0m \x1b[3;7mit\x1b[0m\r\n\
         日本語 \u{1f600}x\r\n\
         \x1b[2;9;53mdim\x1b[0m e\u{301}\r\n\
         \x1b[4;5Hcursor here"
            .as_bytes(),
    );
    a.feed(b"\x1b[3;2H");
    let b = assert_round_trip(&a);
    assert_eq!(b.snapshot_text()[2], "日本語 \u{1f600}x");
    assert_eq!(b.cursor(), (1, 2));
}

#[test]
fn snapshot_vt_round_trip_hidden_cursor_and_empty_screen() {
    let a = AlacrittyEngine::new(8, 3);
    assert_round_trip(&a);
    let a = engine(8, 3, "x\x1b[?25l");
    assert!(!cursor_visible(&a));
    assert_round_trip(&a);
}

#[test]
fn snapshot_vt_round_trip_wide_char_at_line_end() {
    // The wide char does not fit in the last column and wraps to the next row.
    let a = engine(5, 3, "abcd日x");
    assert_eq!(a.snapshot_text(), ["abcd", "日x", ""]);
    assert_round_trip(&a);
}

#[test]
fn snapshot_vt_round_trip_alt_screen() {
    let mut a = AlacrittyEngine::new(12, 4);
    a.feed(b"main screen\r\n");
    a.feed(b"\x1b[?1049h\x1b[2J\x1b[H\x1b[44malt\x1b[0m\x1b[3;3Hhere");
    assert!(a.alt_screen());
    let b = assert_round_trip(&a);
    assert!(b.alt_screen());
    assert_eq!(b.snapshot_text(), ["alt", "", "  here", ""]);

    a.feed(b"\x1b[?1049l");
    assert!(!a.alt_screen());
    let b = assert_round_trip(&a);
    assert_eq!(b.snapshot_text()[0], "main screen");
}

#[test]
fn title_and_bell_events() {
    let mut e = AlacrittyEngine::new(10, 2);
    assert_eq!(e.title(), None);
    e.feed(b"\x1b]0;first\x07\x07\x1b]2;second\x1b\\");
    assert_eq!(e.title().as_deref(), Some("second"));
    assert_eq!(
        e.drain_events(),
        [
            EngineEvent::Title("first".into()),
            EngineEvent::Bell,
            EngineEvent::Title("second".into()),
        ]
    );
    assert!(e.drain_events().is_empty());
    // Title stack pop restores the original (no) title.
    e.feed(b"\x1b[22t\x1b]0;x\x07\x1b[23t");
    let events = e.drain_events();
    assert_eq!(events.first(), Some(&EngineEvent::Title("x".into())));
    assert!(events.len() >= 2);
}

#[test]
fn osc7_split_across_feeds_emits_one_working_dir() {
    let mut e = AlacrittyEngine::new(20, 2);
    e.feed(b"\x1b]7;file://host/ho");
    assert!(e.drain_events().is_empty());
    e.feed(b"me/a%20b\x07");
    assert_eq!(
        e.drain_events(),
        [EngineEvent::WorkingDir("/home/a b".into())]
    );
    assert_eq!(e.snapshot_text()[0], "");
}

#[test]
fn osc7_terminator_is_not_a_bell_but_plain_bel_is() {
    let mut e = AlacrittyEngine::new(20, 2);
    e.feed(b"\x1b]7;file:///tmp\x07");
    assert_eq!(e.drain_events(), [EngineEvent::WorkingDir("/tmp".into())]);
    e.feed(b"\x07");
    assert_eq!(e.drain_events(), [EngineEvent::Bell]);
}

#[test]
fn osc9_9_emits_working_dir() {
    let mut e = AlacrittyEngine::new(20, 2);
    e.feed(b"\x1b]9;9;\"C:\\work\"\x1b\\");
    assert_eq!(
        e.drain_events(),
        [EngineEvent::WorkingDir("C:\\work".into())]
    );
    assert_eq!(e.snapshot_text()[0], "");
}

#[test]
fn osc_title_split_across_feeds() {
    let mut e = AlacrittyEngine::new(10, 2);
    e.feed(b"\x1b]0;spl");
    e.feed(b"it\x07");
    assert_eq!(e.title().as_deref(), Some("split"));
}

#[test]
fn resize_keeps_content_and_clamps() {
    let mut e = engine(10, 4, "one\r\ntwo");
    e.resize(20, 6);
    assert_eq!(e.size(), (20, 6));
    assert_eq!(e.snapshot_text().len(), 6);
    assert_eq!(&e.snapshot_text()[..2], ["one", "two"]);
    e.resize(0, 0);
    assert_eq!(e.size(), (MIN_COLS, MIN_ROWS));
    assert_eq!(e.snapshot_text().len(), 1);
    e.resize(30, 3);
    e.feed(b"\x1b[2J\x1b[Hok");
    assert_round_trip(&e);
}

#[test]
fn scrollback_is_configurable_and_excluded_from_snapshot() {
    let mut e = AlacrittyEngine::with_scrollback(10, 2, 50);
    for i in 0..100 {
        e.feed(format!("line{i}\r\n").as_bytes());
    }
    assert_eq!(e.snapshot_text(), ["line99", ""]);
    let vt = String::from_utf8(e.snapshot_vt()).unwrap();
    assert!(!vt.contains("line98\x1b") && !vt.contains("line50"));
}

#[test]
fn tui_redraw_fixture() {
    let mut e = AlacrittyEngine::new(30, 6);
    // First frame, cursor-addressed full-screen paint.
    let frame = |n: u32| {
        let mut s = String::from("\x1b[H");
        s.push_str(&format!("\x1b[1;7m status {n} \x1b[0m"));
        for r in 2..=5 {
            s.push_str(&format!("\x1b[{r};1H\x1b[2K row {r} frame {n}"));
        }
        s.push_str("\x1b[6;1H\x1b[2K> prompt");
        s
    };
    e.feed(b"\x1b[?1049h\x1b[2J");
    e.feed(frame(1).as_bytes());
    e.feed(frame(2).as_bytes());
    e.feed(b"\x1b[3;1H\x1b[2K\x1b[31m changed\x1b[0m");
    assert_eq!(
        e.snapshot_text(),
        [
            " status 2",
            " row 2 frame 2",
            " changed",
            " row 4 frame 2",
            " row 5 frame 2",
            "> prompt"
        ]
    );
    assert_eq!(e.cursor(), (8, 2));
    assert!(
        e.cell_for_test(0, 1)
            .4
            .contains(Flags::BOLD | Flags::INVERSE)
    );
    let b = assert_round_trip(&e);
    // The reattached screen keeps repainting correctly with live output.
    let mut live = e;
    let mut after = b;
    live.feed(frame(3).as_bytes());
    after.feed(frame(3).as_bytes());
    assert_eq!(after.snapshot_text(), live.snapshot_text());
}

fn replies(e: &mut AlacrittyEngine) -> Vec<String> {
    e.drain_events()
        .into_iter()
        .filter_map(|ev| match ev {
            EngineEvent::Reply(b) => Some(String::from_utf8(b).unwrap()),
            _ => None,
        })
        .collect()
}

#[test]
fn terminal_queries_produce_replies() {
    let mut e = AlacrittyEngine::new(80, 24);
    e.feed(b"\x1b[c");
    assert_eq!(replies(&mut e), ["\x1b[?6c"]);
    e.feed(b"\x1b[5;10H\x1b[6n");
    assert_eq!(replies(&mut e), ["\x1b[5;10R"]);
    e.feed(b"\x1b[5n");
    assert_eq!(replies(&mut e), ["\x1b[0n"]);
    e.feed(b"\x1b[18t");
    assert_eq!(replies(&mut e), ["\x1b[8;24;80t"]);
    e.feed(b"\x1b[14t");
    assert_eq!(replies(&mut e), ["\x1b[4;384;640t"]);
}

#[test]
fn color_queries_use_defaults_then_overrides() {
    let mut e = AlacrittyEngine::new(80, 24);
    e.feed(b"\x1b]10;?\x07\x1b]11;?\x1b\\\x1b]4;1;?\x07");
    assert_eq!(
        replies(&mut e),
        [
            "\x1b]10;rgb:e5e5/e5e5/e5e5\x07",
            "\x1b]11;rgb:0000/0000/0000\x1b\\",
            "\x1b]4;1;rgb:cdcd/0000/0000\x07",
        ]
    );
    e.feed(b"\x1b]11;rgb:12/34/56\x07\x1b]11;?\x07");
    assert_eq!(replies(&mut e), ["\x1b]11;rgb:1212/3434/5656\x07"]);
}

#[test]
fn replies_keep_order_with_other_events() {
    let mut e = AlacrittyEngine::new(80, 24);
    e.feed(b"\x07\x1b[c\x1b]0;t\x07");
    assert_eq!(
        e.drain_events(),
        [
            EngineEvent::Bell,
            EngineEvent::Reply(b"\x1b[?6c".to_vec()),
            EngineEvent::Title("t".into()),
        ]
    );
}

mod render_tests {
    use super::*;
    use crate::grid::{CellFlags, CursorShape, Rgb as GRgb, Theme};

    fn th() -> Theme {
        Theme::menel()
    }

    #[test]
    fn grid_simple_text() {
        let t = th();
        let g = engine(10, 3, "hello").grid(&t);
        assert_eq!(g.cells.len(), 30);
        assert_eq!(g.row_text(0), "hello");
        let c = g.cursor.unwrap();
        assert_eq!((c.col, c.row, c.shape), (5, 0, CursorShape::Block));
        assert_eq!(g.cells[0].fg, t.foreground);
        assert_eq!(g.cells[0].bg, t.background);
        assert_eq!(g.background, t.background);
    }

    #[test]
    fn grid_sgr_colors_and_flags() {
        let t = th();
        let g = engine(
            20,
            1,
            "\x1b[31mR\x1b[0m\x1b[1;31mB\x1b[0m\x1b[38;5;196mX\x1b[0m\x1b[38;2;1;2;3mY\x1b[0m\
             \x1b[7mI\x1b[0m\x1b[8mH\x1b[0m\x1b[4mU\x1b[0m\x1b[9mS",
        )
        .grid(&t);
        let c = &g.cells;
        assert_eq!(c[0].fg, t.ansi[1]);
        assert_eq!(c[1].fg, t.ansi[9]);
        assert!(c[1].flags.has(CellFlags::BOLD));
        assert_eq!(c[2].fg, GRgb { r: 255, g: 0, b: 0 });
        assert_eq!(c[3].fg, GRgb { r: 1, g: 2, b: 3 });
        assert_eq!((c[4].fg, c[4].bg), (t.background, t.foreground));
        assert_eq!(c[5].fg, c[5].bg);
        assert!(c[6].flags.has(CellFlags::UNDERLINE));
        assert!(c[7].flags.has(CellFlags::STRIKEOUT));
    }

    #[test]
    fn grid_gray_ramp_and_dim() {
        let t = th();
        let g = engine(5, 1, "\x1b[38;5;240mG\x1b[0m\x1b[2mD").grid(&t);
        assert_eq!(
            g.cells[0].fg,
            GRgb {
                r: 88,
                g: 88,
                b: 88
            }
        );
        assert_ne!(g.cells[1].fg, t.foreground);
        assert!(g.cells[1].fg.r < t.foreground.r);
    }

    #[test]
    fn grid_osc4_overrides_index() {
        let t = th();
        let g = engine(5, 1, "\x1b]4;1;rgb:12/34/56\x07\x1b[31mR").grid(&t);
        assert_eq!(
            g.cells[0].fg,
            GRgb {
                r: 0x12,
                g: 0x34,
                b: 0x56
            }
        );
    }

    #[test]
    fn grid_wide_char() {
        let g = engine(6, 1, "界").grid(&th());
        assert!(g.cells[0].flags.has(CellFlags::WIDE));
        assert!(g.cells[1].flags.has(CellFlags::SPACER));
        assert_eq!(g.row_text(0), "界");
    }

    #[test]
    fn grid_cursor_visibility_and_shape() {
        let t = th();
        assert!(engine(5, 2, "\x1b[?25l").grid(&t).cursor.is_none());
        let c = engine(5, 2, "\x1b[6 q").grid(&t).cursor.unwrap();
        assert_eq!(c.shape, CursorShape::Beam);
    }

    #[test]
    fn grid_scroll_display() {
        let t = th();
        let mut e = AlacrittyEngine::with_scrollback(10, 3, 100);
        for i in 0..10 {
            e.feed(format!("line{i}\r\n").as_bytes());
        }
        let live = e.grid(&t);
        assert!(live.history >= 7);
        assert_eq!(live.display_offset, 0);
        assert!(live.cursor.is_some());
        e.scroll_display(2);
        let g = e.grid(&t);
        assert_eq!(g.display_offset, 2);
        assert_eq!(g.row_text(0), "line6");
        assert_eq!(g.row_text(2), "line8");
        assert!(g.cursor.is_none());
        e.scroll_display(-1);
        assert_eq!(e.grid(&t).display_offset, 1);
        e.scroll_to_bottom();
        assert_eq!(e.grid(&t).display_offset, 0);
    }

    #[test]
    fn modes_are_reported() {
        assert_eq!(engine(5, 2, "").modes(), Modes::default());
        assert!(engine(5, 2, "\x1b[?1h").modes().app_cursor);
        assert!(engine(5, 2, "\x1b=").modes().app_keypad);
        assert!(engine(5, 2, "\x1b[?2004h").modes().bracketed_paste);
        assert!(engine(5, 2, "\x1b[?1049h").modes().alt_screen);
        let m = engine(5, 2, "\x1b[?1000h\x1b[?1006h").modes();
        assert!(m.mouse_reporting && m.sgr_mouse);
        assert!(engine(5, 2, "\x1b[?1004h").modes().focus_reporting);
    }

    #[test]
    fn dirty_flag() {
        let mut e = AlacrittyEngine::new(5, 2);
        assert!(e.take_dirty());
        assert!(!e.take_dirty());
        e.feed(b"x");
        assert!(e.take_dirty());
        e.feed(b"");
        assert!(!e.take_dirty());
        e.resize(6, 3);
        assert!(e.take_dirty());
        e.scroll_display(1);
        assert!(e.take_dirty());
    }

    #[test]
    fn grid_large_screen_repeated() {
        let t = th();
        let mut e = AlacrittyEngine::new(200, 60);
        for r in 0..60 {
            e.feed(format!("\x1b[{}m{}\x1b[0m\r\n", 31 + r % 7, "x".repeat(199)).as_bytes());
        }
        for _ in 0..100 {
            let g = e.grid(&t);
            assert_eq!(g.cells.len(), 200 * 60);
        }
    }
}

#[test]
fn mouse_drag_and_motion_modes_are_distinct() {
    let mut e = engine(5, 2, "\x1b[?1002h");
    let m = e.modes();
    assert!(m.mouse_reporting && m.mouse_drag && !m.mouse_motion);
    e.feed(b"\x1b[?1003h");
    let m = e.modes();
    assert!(m.mouse_reporting && m.mouse_motion);
    e.feed(b"\x1b[?1003l\x1b[?1002l");
    let m = e.modes();
    assert!(!m.mouse_reporting && !m.mouse_drag && !m.mouse_motion);
}

/// Ten numbered lines on a 3-row screen: `l0`..`l9`, the screen shows `l7`..`l9`.
fn numbered() -> AlacrittyEngine {
    let text: Vec<String> = (0..10).map(|i| format!("l{i}")).collect();
    engine(10, 3, &text.join("\r\n"))
}

#[test]
fn text_range_spans_scrollback_and_screen() {
    let mut e = numbered();
    // Screen row 0 is `l7`; line -2 is `l5`.
    let expected = "5\nl6\nl7\nl8";
    assert_eq!(e.text_range((1, -2), (1, 1)), expected);
    e.scroll_display(2);
    assert_eq!(e.text_range((1, -2), (1, 1)), expected);
    assert_eq!(e.text_range((1, 1), (1, -2)), expected);
}

#[test]
fn text_range_soft_wrap_is_one_line() {
    let e = engine(5, 3, "abcdefgh  \r\nx");
    assert_eq!(e.text_range((0, 0), (4, 1)), "abcdefgh");
    assert_eq!(e.text_range((0, 0), (4, 2)), "abcdefgh\nx");
}

#[test]
fn text_range_wide_char_has_no_spacer() {
    let e = engine(6, 1, "a漢b");
    assert_eq!(e.text_range((0, 0), (5, 0)), "a漢b");
}

#[test]
fn text_range_clamps_columns_and_skips_outside_lines() {
    let e = numbered();
    assert_eq!(e.text_range((0, 0), (500, 0)), "l7");
    assert_eq!(e.text_range((0, 100), (3, 200)), "");
    assert_eq!(e.text_range((0, -500), (3, -400)), "");
}

fn found(e: &AlacrittyEngine, query: &str) -> Vec<((u16, i64), (u16, i64))> {
    e.search(query).iter().map(|m| (m.start, m.end)).collect()
}

#[test]
fn search_finds_match_on_screen() {
    let e = engine(20, 3, "hello world");
    assert_eq!(found(&e, "world"), [((6, 0), (10, 0))]);
    assert_eq!(found(&e, "lo wo"), [((3, 0), (7, 0))]);
    assert!(found(&e, "absent").is_empty());
}

#[test]
fn search_finds_match_in_scrollback_regardless_of_display_offset() {
    let mut e = numbered();
    e.scroll_display(3);
    assert_eq!(found(&e, "l2"), [((0, -5), (1, -5))]);
    assert_eq!(e.search("l").len(), 10);
    assert_eq!(e.search("l")[0].start, (0, -7));
}

#[test]
fn search_smart_case() {
    let e = engine(20, 3, "Foo foo FOO");
    assert_eq!(found(&e, "foo").len(), 3);
    assert_eq!(found(&e, "Foo"), [((0, 0), (2, 0))]);
    assert_eq!(found(&e, "FOO"), [((8, 0), (10, 0))]);
}

#[test]
fn search_crosses_soft_wrap() {
    let e = engine(5, 3, "abcdefgh");
    assert_eq!(found(&e, "cdef"), [((2, 0), (0, 1))]);
}

#[test]
fn search_does_not_cross_hard_line_end() {
    let e = engine(5, 3, "abc\r\ndef");
    assert!(found(&e, "cd").is_empty());
    let e = engine(5, 3, "abcde\r\nfgh");
    assert!(found(&e, "ef").is_empty());
}

#[test]
fn search_wide_chars_keep_columns() {
    let e = engine(10, 2, "日本 foo bar");
    assert_eq!(found(&e, "foo"), [((5, 0), (7, 0))]);
    assert_eq!(found(&e, "foo bar"), [((5, 0), (1, 1))]);
    assert_eq!(found(&e, "日本"), [((0, 0), (2, 0))]);
}

#[test]
fn search_matches_do_not_overlap() {
    let e = engine(10, 2, "aaaa");
    assert_eq!(found(&e, "aa"), [((0, 0), (1, 0)), ((2, 0), (3, 0))]);
}

#[test]
fn search_empty_query_finds_nothing() {
    let e = engine(10, 2, "abc");
    assert!(e.search("").is_empty());
}

#[test]
fn search_caps_to_newest_matches() {
    let n = crate::MAX_SEARCH_MATCHES + 5;
    let e = engine(100, 2, &"x".repeat(n));
    let hits = e.search("x");
    assert_eq!(hits.len(), crate::MAX_SEARCH_MATCHES);
    assert_eq!(hits.last().unwrap().start, (4, 1));
}

type LinkParts = (String, (u16, i64), (u16, i64));

fn link(e: &AlacrittyEngine, at: (u16, i64)) -> Option<LinkParts> {
    e.link_at(at).map(|l| (l.uri, l.start, l.end))
}

#[test]
fn link_at_finds_url_from_first_middle_and_last_cell() {
    let e = engine(20, 2, "go https://a.io/x ok");
    let expected = Some(("https://a.io/x".to_string(), (3, 0), (16, 0)));
    for col in [3, 9, 16] {
        assert_eq!(link(&e, (col, 0)), expected, "col {col}");
    }
}

#[test]
fn link_at_cells_next_to_the_url_are_none() {
    let e = engine(20, 2, "go https://a.io/x ok");
    assert_eq!(link(&e, (2, 0)), None);
    assert_eq!(link(&e, (17, 0)), None);
    assert_eq!(link(&e, (0, 0)), None);
    assert_eq!(link(&e, (5, 1)), None);
}

#[test]
fn link_at_excludes_trailing_punctuation() {
    let e = engine(30, 2, "(see https://a.io/x).");
    assert_eq!(
        link(&e, (6, 0)),
        Some(("https://a.io/x".to_string(), (5, 0), (18, 0)))
    );
    assert_eq!(link(&e, (19, 0)), None);
}

#[test]
fn link_at_crosses_soft_wrap() {
    let e = engine(12, 4, "see https://example.com/path end");
    let expected = Some(("https://example.com/path".to_string(), (4, 0), (3, 2)));
    for at in [(4, 0), (11, 0), (0, 1), (11, 1), (3, 2)] {
        assert_eq!(link(&e, at), expected, "{at:?}");
    }
    assert_eq!(link(&e, (5, 2)), None);
}

#[test]
fn link_at_does_not_cross_hard_line_end() {
    let e = engine(12, 3, "https://a.io\r\nb.io/x");
    assert_eq!(
        link(&e, (0, 0)),
        Some(("https://a.io".to_string(), (0, 0), (11, 0)))
    );
    assert_eq!(link(&e, (0, 1)), None);
}

#[test]
fn link_at_finds_url_in_scrollback() {
    let mut e = engine(30, 2, "https://a.io/x\r\n1\r\n2\r\n3");
    let expected = Some(("https://a.io/x".to_string(), (0, -2), (13, -2)));
    assert_eq!(link(&e, (5, -2)), expected);
    e.scroll_display(2);
    assert_eq!(link(&e, (5, -2)), expected);
}

#[test]
fn link_at_osc8_covers_the_linked_cells() {
    let e = engine(
        20,
        2,
        "\x1b]8;;https://example.com\x1b\\link\x1b]8;;\x1b\\ x",
    );
    let expected = Some(("https://example.com".to_string(), (0, 0), (3, 0)));
    for col in 0..4 {
        assert_eq!(link(&e, (col, 0)), expected, "col {col}");
    }
    assert_eq!(link(&e, (4, 0)), None);
}

#[test]
fn link_at_osc8_wins_over_url_in_text() {
    let e = engine(
        40,
        2,
        "\x1b]8;;https://example.com\x1b\\see https://other.io\x1b]8;;\x1b\\",
    );
    assert_eq!(
        link(&e, (10, 0)),
        Some(("https://example.com".to_string(), (0, 0), (19, 0)))
    );
}

#[test]
fn link_at_osc8_follows_soft_wrap() {
    let e = engine(
        6,
        3,
        "\x1b]8;;https://example.com\x1b\\abcdefgh\x1b]8;;\x1b\\",
    );
    let expected = Some(("https://example.com".to_string(), (0, 0), (1, 1)));
    assert_eq!(link(&e, (5, 0)), expected);
    assert_eq!(link(&e, (1, 1)), expected);
    assert_eq!(link(&e, (2, 1)), None);
}

#[test]
fn link_at_out_of_range_is_none() {
    let e = engine(20, 3, "https://a.io/x");
    assert_eq!(link(&e, (0, 3)), None);
    assert_eq!(link(&e, (0, -1)), None);
    assert_eq!(link(&e, (20, 0)), None);
    assert_eq!(link(&e, (u16::MAX, i64::MAX)), None);
    assert_eq!(link(&e, (0, i64::MIN)), None);
}

#[test]
fn link_at_wide_char_before_url_keeps_columns() {
    let e = engine(30, 2, "日 https://a.io/x");
    let expected = Some(("https://a.io/x".to_string(), (3, 0), (16, 0)));
    assert_eq!(link(&e, (3, 0)), expected);
    assert_eq!(link(&e, (16, 0)), expected);
    assert_eq!(link(&e, (0, 0)), None);
    assert_eq!(link(&e, (1, 0)), None);
}

#[test]
fn link_at_wide_char_inside_url_resolves_spacer_cell() {
    let e = engine(30, 2, "https://a.io/日x");
    let expected = Some(("https://a.io/日x".to_string(), (0, 0), (15, 0)));
    assert_eq!(link(&e, (13, 0)), expected);
    assert_eq!(link(&e, (14, 0)), expected);
}

fn clipboard_stores(e: &mut AlacrittyEngine) -> Vec<String> {
    e.drain_events()
        .into_iter()
        .filter_map(|ev| match ev {
            EngineEvent::ClipboardStore(t) => Some(t),
            _ => None,
        })
        .collect()
}

#[test]
fn osc52_copy_emits_clipboard_store() {
    let mut e = engine(10, 2, "\x1b]52;c;aG9sYQ==\x07");
    assert_eq!(clipboard_stores(&mut e), ["hola"]);
    e.feed(b"\x1b]52;p;aG9sYQ==\x1b\\");
    assert_eq!(clipboard_stores(&mut e), ["hola"]);
}

#[test]
fn osc52_read_produces_no_event_and_no_reply() {
    let mut e = engine(10, 2, "\x1b]52;c;?\x07");
    assert!(e.drain_events().is_empty());
}

#[test]
fn osc52_copy_over_the_limit_is_dropped() {
    // "QUFB" decodes to "AAA".
    let payload = "QUFB".repeat(MAX_CLIPBOARD_BYTES / 3 + 1);
    let mut e = engine(10, 2, &format!("\x1b]52;c;{payload}\x07"));
    assert!(e.drain_events().is_empty());
    let payload = "QUFB".repeat(MAX_CLIPBOARD_BYTES / 3);
    e.feed(format!("\x1b]52;c;{payload}\x07").as_bytes());
    assert_eq!(clipboard_stores(&mut e).len(), 1);
}

#[test]
fn tail_text_reaches_into_the_scrollback() {
    let mut e = AlacrittyEngine::new(20, 3);
    e.feed(b"one\r\ntwo\r\n\x1b[31mthree\x1b[0m  \r\nfour\r\na\tb");
    assert_eq!(e.tail_text(2), ["four", "a       b"]);
    assert_eq!(e.tail_text(4), ["two", "three", "four", "a       b"]);
    assert_eq!(e.tail_text(99).len(), 5);
    assert!(e.tail_text(0).is_empty());
    e.scroll_display(2);
    assert_eq!(e.tail_text(1), ["a       b"]);
}
