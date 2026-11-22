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
