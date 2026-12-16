//! Grid tooltip wrapping with the native text system and its RTL shaping.
use super::super::Drawn;
use super::{prepare, run, wrap, Metrics};
use gpui::{px, AppContext, Font, LineLayout, Pixels, TestAppContext, TestDispatcher, Window};
use std::borrow::Cow;
use unicode_segmentation::UnicodeSegmentation;

const WIDTH_TOLERANCE_PX: f32 = 0.5;

// The grid board's width with a short pane, so the bottom row's tips must turn upward.
const BOARD_VIEW: (f32, f32) = (908., 600.);

const ISSUE_640_NAME: &str = concat!(
    "demo #\u{645}\u{631}\u{62d}\u{628}\u{627}_",
    "\u{628}\u{627}\u{644}\u{639}\u{627}\u{644}\u{645}_",
    "\u{627}\u{62e}\u{62a}\u{628}\u{627}\u{631}_",
    "\u{646}\u{635}_",
    "\u{637}\u{648}\u{64a}\u{644}_",
    "\u{62c}\u{62f}\u{627}_",
    "\u{628}\u{627}\u{644}\u{639}\u{631}\u{628}\u{64a}\u{629}_",
    "\u{645}\u{639}_",
    "\u{646}\u{635}_",
    "\u{644}\u{627}\u{62a}\u{64a}\u{646}\u{64a}_",
    "1234567890.txt",
);

fn with_window(test: impl FnOnce(&Window)) {
    let mut cx = TestAppContext::build_with_text_system(
        TestDispatcher::new(0),
        None,
        gpui_platform::current_platform(true).text_system(),
    );
    cx.text_system()
        .add_fonts(vec![Cow::Borrowed(include_bytes!(
            "../../../tests/fonts/JetBrainsMono-Regular.ttf"
        ))])
        .unwrap();
    let handle = cx.add_window(|_, _| gpui::Empty);
    cx.update_window(handle.into(), |_, window, _| test(window))
        .unwrap();
}

fn hovered_tile() -> Drawn {
    Drawn {
        view: 0,
        listing: 0,
        cell: Default::default(),
        slot: Default::default(),
        caption: Default::default(),
        painted: Default::default(),
        picture: None,
        decoded: None,
        kind: None,
        cursor: false,
        selected: false,
        hovered: true,
        editing: false,
        drop: None,
        lines: 2,
        washes: [None; 2],
        tile: None,
        image: None,
        plugin_icon: None,
        clip: None,
        language: None,
        bold: false,
        painted_mark: Default::default(),
    }
}

#[test]
fn grid_tip_wrap_issue_640() {
    with_window(|window| {
        let metrics = Metrics::board();
        let font = gpui::font("JetBrains Mono");
        let size = px(metrics.caption);
        let width = metrics.min_cell * 2. - 2. * metrics.gap;
        assert!(f32::from(run(ISSUE_640_NAME, &font, size, window).line().width) > width);
        let expected: Vec<_> = wrapped_at(ISSUE_640_NAME, size, width, window)
            .into_iter()
            .map(str::trim_end)
            .filter(|text| !text.is_empty())
            .collect();
        assert!(expected.len() > 1);
        assert!(expected.concat().ends_with(".txt"));

        let tip = prepare(
            None,
            &hovered_tile(),
            ISSUE_640_NAME,
            &metrics,
            BOARD_VIEW,
            &font,
            window,
        );
        assert_eq!(tip.name, ISSUE_640_NAME);
        assert_eq!(tip.lines.len(), expected.len());
        let glyphs = |line: &LineLayout| {
            line.runs
                .iter()
                .flat_map(|run| {
                    run.glyphs.iter().map(|glyph| {
                        (
                            run.font_id,
                            glyph.id,
                            glyph.position,
                            glyph.index,
                            glyph.is_emoji,
                        )
                    })
                })
                .collect::<Vec<_>>()
        };
        for (actual, text) in tip.lines.iter().zip(expected) {
            let expected = run(text, &font, size, window);
            assert_eq!(actual.line().len, expected.line().len, "{text:?}");
            assert_eq!(actual.line().width, expected.line().width, "{text:?}");
            assert_eq!(glyphs(actual.line()), glyphs(expected.line()), "{text:?}");
        }
    });
}

#[test]
fn grid_tip_prepare_trims_trailing_whitespace_and_skips_blank_runs() {
    with_window(|window| {
        let drawn = hovered_tile();
        let metrics = Metrics::board();
        let font = gpui::font("JetBrains Mono");
        let cases: [(&str, &[usize]); 4] = [
            ("", &[]),
            (" \t\n", &[]),
            (" alpha \t\n", &[" alpha".len()]),
            ("alpha\nbeta\n", &[5, 4]),
        ];
        for (name, expected_lengths) in cases {
            let tip = prepare(None, &drawn, name, &metrics, BOARD_VIEW, &font, window);
            let lengths: Vec<_> = tip.lines.iter().map(|run| run.line().len).collect();
            assert_eq!(lengths, expected_lengths, "{name:?}");
            assert_eq!(tip.name, name);
        }
    });
}

fn line_fits(line: &str, size: Pixels, width: f32, font: &Font, window: &Window) -> bool {
    let text = line.trim_end();
    if text.is_empty() {
        return true;
    }
    let shaped_width = f32::from(run(text, font, size, window).line().width);
    shaped_width <= width + WIDTH_TOLERANCE_PX
        || (shaped_width > width && text.graphemes(true).count() == 1)
}

fn wrapped<'a>(name: &'a str, width: f32, window: &Window) -> Vec<&'a str> {
    wrapped_at(name, px(12.), width, window)
}

fn wrapped_at<'a>(name: &'a str, size: Pixels, width: f32, window: &Window) -> Vec<&'a str> {
    let font = gpui::font("JetBrains Mono");
    let ranges = wrap(name, &font, size, width, window);
    let mut start = 0;
    let mut lines = Vec::new();
    for range in ranges {
        assert_eq!(range.start, start, "{name:?}");
        assert!(range.end > start, "{name:?}: {range:?}");
        assert!(name.is_char_boundary(range.end), "{name:?}: {range:?}");
        start = range.end;
        let line = &name[range];
        assert!(
            line_fits(line, size, width, &font, window),
            "{line:?} exceeds {width} px"
        );
        lines.push(line);
    }
    assert_eq!(start, name.len(), "{name:?}");
    assert_eq!(lines.concat(), name);
    lines
}

#[test]
fn grid_tip_wrap_keeps_rtl_and_mixed_names_in_logical_order() {
    with_window(|window| {
        let width = 36.;
        let size = px(12.);
        let font = gpui::font("JetBrains Mono");
        let (prefix, suffix) = ISSUE_640_NAME.split_at("demo ".len());
        assert!(line_fits(prefix, size, width, &font, window));
        assert!(!line_fits(suffix, size, width, &font, window));
        for name in [
            ISSUE_640_NAME,
            "\u{645}\u{631}\u{62d}\u{628}\u{627} \
             \u{628}\u{627}\u{644}\u{639}\u{627}\u{644}\u{645} \
             \u{628}\u{627}\u{644}\u{639}\u{631}\u{628}\u{64a}\u{629}",
            "\u{5e9}\u{5dc}\u{5d5}\u{5dd} \u{5e2}\u{5d5}\u{5dc}\u{5dd} \
             \u{5d1}\u{5e2}\u{5d1}\u{5e8}\u{5d9}\u{5ea}",
            "plan \u{5e9}\u{5dc}\u{5d5}\u{5dd} 123 \u{645}\u{631}\u{62d}\u{628}\u{627}\u{2003}draft.txt",
        ] {
            assert!(wrapped(name, width, window).len() > 1, "{name:?}");
        }
    });
}

#[test]
fn grid_tip_wrap_prefers_words_and_splits_long_tokens() {
    with_window(|window| {
        let font = gpui::font("JetBrains Mono");
        let width = f32::from(run("a", &font, px(12.), window).line().width) * 7.25;
        let spaced = wrapped("alpha beta delta.txt", width, window);
        assert!(spaced.starts_with(&["alpha ", "beta "]), "{spaced:?}");
        assert_eq!(
            wrapped("abcdefghijklmnop", width, window),
            ["abcdefg", "hijklmn", "op"]
        );
    });
}

#[test]
fn grid_tip_wrap_handles_empty_names_and_graphemes_at_zero_width() {
    with_window(|window| {
        assert!(wrapped("", 0., window).is_empty());
        assert_eq!(wrapped("\u{754c}", 1., window), ["\u{754c}"]);
        let name = "a\u{301}\u{1f469}\u{200d}\u{1f4bb}\u{754c}\u{5e9}";
        let clusters = [
            "a\u{301}",
            "\u{1f469}\u{200d}\u{1f4bb}",
            "\u{754c}",
            "\u{5e9}",
        ];
        assert_eq!(wrapped(name, 0., window), clusters);
    });
}

#[path = "tip_view_tests.rs"]
mod view;
