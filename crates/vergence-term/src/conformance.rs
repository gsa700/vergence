//! What programs ask of a terminal and what they send it, checked against
//! the parser and the screen (terminal standards milestone 1, step 1). The
//! sequences are the ones Claude Code, Codex and curses programs use, and
//! the ones a terminal probe sends to learn what it can do: each answers as
//! xterm does, or is swallowed without printing anything.

use crate::grid::{Color, Colors, Grid, Underline, set_colors};
use crate::vt::Parser;

fn grid() -> Grid {
    Grid::new(40, 6)
}

fn feed(g: &mut Grid, s: &str) {
    Parser::new().advance(g, s.as_bytes());
}

/// What the terminal answered to `s`.
fn ask(g: &mut Grid, s: &str) -> String {
    g.out.clear();
    feed(g, s);
    String::from_utf8_lossy(&std::mem::take(&mut g.out)).into_owned()
}

/// The colors these tests expect programs to be told: set before any is asked.
fn theme() {
    let mut ansi = Colors::default().ansi;
    ansi[1] = (0xf3, 0x8b, 0xa8);
    set_colors(Colors { fg: (0xcd, 0xd6, 0xf4), bg: (0x1e, 0x1e, 0x2e), cursor: (0x89, 0xb4, 0xfa), ansi });
}

#[test]
fn who_the_terminal_is() {
    let mut g = grid();
    assert_eq!(ask(&mut g, "\x1b[c"), "\x1b[?62;22c", "DA1");
    assert_eq!(ask(&mut g, "\x1b[>c"), "\x1b[>1;10;0c", "DA2");
    assert_eq!(
        ask(&mut g, "\x1b[>q"),
        format!("\x1bP>|vergence-term {}\x1b\\", env!("CARGO_PKG_VERSION")),
        "XTVERSION"
    );
    assert_eq!(ask(&mut g, "\x1b[5n"), "\x1b[0n", "DSR");
    feed(&mut g, "\x1b[3;7H");
    assert_eq!(ask(&mut g, "\x1b[6n"), "\x1b[3;7R", "CPR");
}

#[test]
fn modes_are_reported() {
    let mut g = grid();
    let mode = |g: &mut Grid, m: u16| ask(g, &format!("\x1b[?{m}$p"));
    // On from the start: autowrap, the cursor shown, alternate scroll.
    for m in [7, 25, 1007] {
        assert_eq!(mode(&mut g, m), format!("\x1b[?{m};1$y"), "{m} starts on");
    }
    // Off from the start, and on once a program sets them.
    for m in [1, 1000, 1002, 1003, 1004, 1006, 1049, 2004, 2026] {
        assert_eq!(mode(&mut g, m), format!("\x1b[?{m};2$y"), "{m} starts off");
        feed(&mut g, &format!("\x1b[?{m}h"));
        assert_eq!(mode(&mut g, m), format!("\x1b[?{m};1$y"), "{m} set");
        feed(&mut g, &format!("\x1b[?{m}l"));
        assert_eq!(mode(&mut g, m), format!("\x1b[?{m};2$y"), "{m} reset");
    }
    // Modes the terminal does not have: "not recognized", never a guess.
    // Grapheme clusters: on from the start.
    assert_eq!(mode(&mut g, 2027), "\x1b[?2027;1$y");
    feed(&mut g, "\x1b[?2027l");
    assert_eq!(mode(&mut g, 2027), "\x1b[?2027;2$y");
    for m in [2031, 1005, 1015] {
        assert_eq!(mode(&mut g, m), format!("\x1b[?{m};0$y"), "{m}");
    }
    assert_eq!(ask(&mut g, "\x1b[4$p"), "\x1b[4;0$y", "an ANSI mode");
}

#[test]
fn colors_are_told() {
    theme();
    let mut g = grid();
    assert_eq!(ask(&mut g, "\x1b]10;?\x1b\\"), "\x1b]10;rgb:cdcd/d6d6/f4f4\x1b\\");
    assert_eq!(ask(&mut g, "\x1b]11;?\x07"), "\x1b]11;rgb:1e1e/1e1e/2e2e\x1b\\");
    assert_eq!(ask(&mut g, "\x1b]12;?\x1b\\"), "\x1b]12;rgb:8989/b4b4/fafa\x1b\\");
    assert_eq!(ask(&mut g, "\x1b]4;1;?\x1b\\"), "\x1b]4;1;rgb:f3f3/8b8b/a8a8\x1b\\");
    // Several at once; the cube and the grays as xterm has them.
    assert_eq!(
        ask(&mut g, "\x1b]4;16;?;231;?;244;?\x1b\\"),
        "\x1b]4;16;rgb:0000/0000/0000\x1b\\\x1b]4;231;rgb:ffff/ffff/ffff\x1b\\\x1b]4;244;rgb:8080/8080/8080\x1b\\"
    );
    assert_eq!(ask(&mut g, "\x1b[?996n"), "\x1b[?997;1n", "a dark theme");
    // Setting a color is not taken (yet), and answers nothing.
    assert_eq!(ask(&mut g, "\x1b]10;#ffffff\x1b\\\x1b]4;1;#000000\x1b\\\x1b]104\x1b\\"), "");
}

#[test]
fn styles_by_semicolons_and_colons() {
    let mut g = grid();
    let style = |g: &mut Grid, sgr: &str| {
        feed(g, &format!("\x1b[H\x1b[0m\x1b[{sgr}mx"));
        g.line(0)[0].style
    };
    let s = style(&mut g, "1;3;9;53;8;5");
    assert!(s.bold && s.italic && s.strike && s.overline && s.conceal && s.blink);
    assert_eq!(style(&mut g, "4").underline, Underline::Single);
    assert_eq!(style(&mut g, "21").underline, Underline::Double, "21 is a double underline");
    for (n, u) in [
        (0, Underline::None),
        (1, Underline::Single),
        (2, Underline::Double),
        (3, Underline::Curly),
        (4, Underline::Dotted),
        (5, Underline::Dashed),
    ] {
        assert_eq!(style(&mut g, &format!("4:{n}")).underline, u, "4:{n}");
    }
    // The probe's two: an underline colored by colons kept its underline,
    // and a sub-parameter is never read as a color of its own.
    let s = style(&mut g, "4;58:2::255:0:0");
    assert_eq!((s.underline, s.underline_color), (Underline::Single, Color::Rgb(255, 0, 0)));
    let s = style(&mut g, "4:3;58:5:33");
    assert_eq!((s.underline, s.underline_color, s.fg), (Underline::Curly, Color::Indexed(33), Color::Default));
    // Colors with colons, with and without the color space, and with semicolons.
    assert_eq!(style(&mut g, "38:2:1:2:3").fg, Color::Rgb(1, 2, 3));
    assert_eq!(style(&mut g, "38:2:0:1:2:3").fg, Color::Rgb(1, 2, 3));
    assert_eq!(style(&mut g, "48:5:200").bg, Color::Indexed(200));
    assert_eq!(style(&mut g, "38;2;9;8;7;1").fg, Color::Rgb(9, 8, 7));
    assert!(style(&mut g, "38;2;9;8;7;1").bold, "what follows a color is read too");
    assert_eq!(style(&mut g, "58;5;9").underline_color, Color::Indexed(9));
    // Each turned off by its own number.
    let s = style(&mut g, "1;3;4;5;8;9;53;58;5;9;22;23;24;25;28;29;55;59");
    assert_eq!(s, crate::grid::Style::default());
}

#[test]
fn cursor_movements_curses_sends() {
    let mut g = grid();
    // The probe's rows, in 0-based columns: REP, CHT, CBT, CHA, HPA, the saves.
    feed(&mut g, "\ra\x1b[3b");
    assert_eq!((g.text(), g.cx), ("aaaa".into(), 4), "REP");
    let col = |g: &mut Grid, s: &str| {
        feed(g, &format!("\x1b[2K\r{s}"));
        g.cx
    };
    assert_eq!(col(&mut g, "\x1b[2I"), 16, "CHT");
    assert_eq!(col(&mut g, "\x1b[20G\x1b[Z"), 16, "CBT");
    assert_eq!(col(&mut g, "\x1b[3Z"), 0, "CBT held at the edge");
    assert_eq!(col(&mut g, "\x1b[10G"), 9, "CHA");
    assert_eq!(col(&mut g, "\x1b[10`"), 9, "HPA");
    assert_eq!(col(&mut g, "ab\x1b7cdef\x1b8"), 2, "ESC 7, ESC 8");
    assert_eq!(col(&mut g, "ab\x1b[scdef\x1b[u"), 2, "CSI s, CSI u");
    assert_eq!(col(&mut g, "\t"), 8, "tab");
}

#[test]
fn widths() {
    let mut g = grid();
    for (text, cols) in [("abc", 3), ("e\u{301}", 1), ("\u{6f22}", 2), ("\u{1f600}", 2), ("\u{200b}", 0)] {
        feed(&mut g, "\x1b[2K\r");
        feed(&mut g, text);
        assert_eq!(g.cx, cols, "{text:?}");
    }
}

#[test]
fn what_it_does_not_know_is_swallowed() {
    let mut g = grid();
    for seq in [
        "\x1b]8;;https://example.com\x1b\\",
        "\x1b]8;;https://example.com\x07",
        "\x1b]9;a notification\x1b\\",
        "\x1b]9;4;1;50\x1b\\",
        "\x1b]99;i=1:d=0;x\x1b\\",
        "\x1b]777;notify;a;b\x1b\\",
        "\x1b]1337;SetMark\x1b\\",
        "\x1b]7501;anything\x1b\\",
        "\x1bPzzz\x1b\\",
        "\x1b_zzz\x1b\\",
        "\x1b^zzz\x1b\\",
        "\x1bXzzz\x1b\\",
        "\x1bP$qm\x1b\\",
        "\x1bP+q544e\x1b\\",
        "\x1b[>4;2m",
        "\x1b[=1;1u",
        "\x1b[2 q",
        "\x1b[?4m",
        "\x1b[?12345h",
    ] {
        assert_eq!(ask(&mut g, seq), "", "{seq:?} answered");
        assert_eq!((g.text(), g.cx, g.cy), (String::new(), 0, 0), "{seq:?} printed");
    }
}

#[test]
fn kitty_keyboard_flags() {
    let mut g = grid();
    assert_eq!(ask(&mut g, "\x1b[?u"), "\x1b[?0u", "none at first");
    feed(&mut g, "\x1b[>1u");
    assert_eq!((ask(&mut g, "\x1b[?u"), g.kitty_flags()), ("\x1b[?1u".into(), 1), "pushed");
    feed(&mut g, "\x1b[>31u");
    assert_eq!(g.kitty_flags(), 31);
    feed(&mut g, "\x1b[=4;3u");
    assert_eq!(g.kitty_flags(), 27, "set with mode 3 takes flags away");
    feed(&mut g, "\x1b[=4;2u");
    assert_eq!(g.kitty_flags(), 31, "mode 2 adds them");
    feed(&mut g, "\x1b[<u");
    assert_eq!(g.kitty_flags(), 1, "popped back to the first");
    // Flags it does not know are not kept.
    feed(&mut g, "\x1b[>255u");
    assert_eq!(g.kitty_flags(), 31);
    // Each screen has its own stack: a full-screen program's flags go with it.
    feed(&mut g, "\x1b[<9u\x1b[>1u\x1b[?1049h");
    assert_eq!(g.kitty_flags(), 0, "the alternate screen's own");
    feed(&mut g, "\x1b[>8u\x1b[?1049l");
    assert_eq!(g.kitty_flags(), 1, "the main screen's again");
    // Popping more than there are leaves none; a reset clears them.
    feed(&mut g, "\x1b[<5u");
    assert_eq!(g.kitty_flags(), 0);
    feed(&mut g, "\x1b[>1u\x1bc");
    assert_eq!(g.kitty_flags(), 0);
    // CSI u with no marker is still restore cursor.
    feed(&mut g, "\x1b[3;3H\x1b[s\x1b[H\x1b[u");
    assert_eq!((g.cx, g.cy), (2, 2));
}

#[test]
fn a_synchronized_update_shows_once_done() {
    let mut g = grid();
    feed(&mut g, "before");
    feed(&mut g, "\x1b[?2026h\x1b[2J\x1b[Hafter, half");
    // While held: the screen as it was, the cursor where it was.
    let shown = |g: &Grid| {
        let n = g.view_pushed();
        g.view_line(n).unwrap().iter().map(|c| c.c).collect::<String>().trim_end().to_string()
    };
    assert_eq!(shown(&g), "before");
    assert_eq!(g.view_cursor(), (6, 0, true));
    assert!(g.sync_left().is_some());
    feed(&mut g, "\x1b[?2026l");
    assert_eq!(shown(&g), "after, half");
    assert!(g.sync_left().is_none());
    // A resize lets go of a held screen drawn for the old size.
    feed(&mut g, "\x1b[?2026h");
    g.resize(30, 6);
    assert!(g.sync_left().is_none());
}

#[test]
fn a_held_screen_is_shown_after_the_most_a_program_may_hold_it() {
    let mut g = grid();
    feed(&mut g, "before\x1b[?2026h\x1b[2Jgone");
    std::thread::sleep(crate::grid::SYNC_MAX + std::time::Duration::from_millis(20));
    let n = g.view_pushed();
    assert!(g.view_line(n).unwrap().iter().all(|c| c.c == ' ' || "gone".contains(c.c)));
    assert!(g.sync_left().is_none());
}

#[test]
fn focus_scroll_and_bell_are_noted() {
    let mut g = grid();
    assert!(!g.focus_events && g.alt_scroll && !g.bell);
    feed(&mut g, "\x1b[?1004h\x1b[?1007l\x07");
    assert!(g.focus_events && !g.alt_scroll && g.bell);
    // A BEL that ends an OSC is not a bell.
    g.bell = false;
    feed(&mut g, "\x1b]0;title\x07");
    assert!(!g.bell);
}

#[test]
fn the_main_screen_comes_back_after_the_alternate_one() {
    // As the probe did it: text, 1049h, clear, home, something drawn, 1049l.
    let mut g = grid();
    feed(&mut g, "earlier text\r\nsecond line");
    feed(&mut g, "\x1b[?1049h\x1b[2J\x1b[Hfull screen");
    assert_eq!(g.text(), "full screen");
    feed(&mut g, "\x1b[?1049l");
    assert_eq!(g.text(), "earlier text\nsecond line");
    assert_eq!((g.cx, g.cy), (11, 1), "the cursor where it was");
}

#[test]
fn the_main_screen_comes_back_the_second_time_too() {
    // The probe used the alternate screen twice in one run, the second time
    // with the main screen scrolled: its text must come back each time.
    let mut g = grid();
    for i in 0..10 {
        feed(&mut g, &format!("line {i}\r\n"));
    }
    feed(&mut g, "\x1b[?1049h\x1b[?1000h\x1b[?1006hmouse\x1b[?1006l\x1b[?1000l\x1b[?1049l");
    feed(&mut g, "question? y\r\n");
    let before = g.text();
    feed(&mut g, "\x1b[?1049h\x1b[2J\x1b[Hanother? y\r\n\x1b[?1049l");
    assert_eq!(g.text(), before);
}

#[test]
fn cursor_shape_title_stack_and_sizes() {
    use crate::grid::CursorStyle;
    let mut g = grid();
    assert_eq!(g.cursor_style, None, "the setting's at first");
    for (n, want) in [
        (1, Some((CursorStyle::Block, true))),
        (2, Some((CursorStyle::Block, false))),
        (3, Some((CursorStyle::Underline, true))),
        (4, Some((CursorStyle::Underline, false))),
        (5, Some((CursorStyle::Bar, true))),
        (6, Some((CursorStyle::Bar, false))),
        (0, None),
    ] {
        feed(&mut g, &format!("\x1b[{n} q"));
        assert_eq!(g.cursor_style, want, "DECSCUSR {n}");
    }
    // The title saved and put back, as a program does around its run.
    feed(&mut g, "\x1b]2;shell\x07\x1b[22;0t\x1b]2;vim file\x07");
    assert_eq!(g.title, "vim file");
    feed(&mut g, "\x1b[23;0t");
    assert_eq!(g.title, "shell");
    assert_eq!(ask(&mut g, "\x1b[21t"), "", "the title is never read back");
    // Sizes: cells, a cell in pixels, the text area in pixels.
    g.cell_px = (9, 18);
    assert_eq!(ask(&mut g, "\x1b[18t"), "\x1b[8;6;40t");
    assert_eq!(ask(&mut g, "\x1b[16t"), "\x1b[6;18;9t");
    assert_eq!(ask(&mut g, "\x1b[14t"), "\x1b[4;108;360t");
    // Pixel mouse reports, a mode it has now.
    assert_eq!(ask(&mut g, "\x1b[?1016$p"), "\x1b[?1016;2$y");
    feed(&mut g, "\x1b[?1016h");
    assert!(g.mouse_pixels);
}
