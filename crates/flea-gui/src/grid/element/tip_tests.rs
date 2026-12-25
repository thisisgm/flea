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
        pitch: 0.,
        washes: None,
        tile: None,
        image: None,
        plugin_icon: None,
        emblems: [None, None],
        clip: None,
        language: None,
        bold: false,
        jump_hit: false,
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

#[path = "tip_suffix_tests.rs"]
mod suffix;

#[test]
fn issue_719_grid_caption_wraps_logical_graphemes_and_shapes_the_rtl_ellipsis() {
    use crate::row::filename::{self, tests::*};

    with_window(|window| {
        let shaping = crate::grid::tile::Shaping {
            listing: 1,
            font: gpui::font("JetBrains Mono"),
            size: px(13.),
            scale: window.scale_factor(),
        };
        for name in REPROS {
            let row = flea::protocol::RowFacts {
                name: name.to_owned(),
                ..Default::default()
            };
            let tile = crate::grid::tile::prepare(&row, 12, 2, &shaping, window);
            assert_eq!(tile.lines.len(), 2);
            assert!(tile.elided);
            let logical: String = tile.caption.lines().collect();
            let (head, tail) = logical.split_once('\u{2026}').unwrap();
            assert!(name.starts_with(head));
            assert!(name.ends_with(tail));
            for byte in [head.len(), name.len() - tail.len()] {
                assert!(name.grapheme_indices(true).any(|(index, _)| index == byte));
            }
            let suffix = filename::extension(name).unwrap();
            let last = &tile.lines[1];
            let text = tile.caption[last.range.clone()].trim_end();
            assert_extension(last.run.line(), text, suffix);
            let (first, ellipsis) = tile
                .lines
                .iter()
                .find_map(|line| {
                    let text = tile.caption[line.range.clone()].trim_end();
                    text.find('\u{2026}').map(|at| (line, at))
                })
                .unwrap();
            let text = tile.caption[first.range.clone()].trim_end();
            let (_, indices) = filename::display_with_suffix(text, true, Some(suffix));
            let mark = indices.span((ellipsis, ellipsis + '\u{2026}'.len_utf8())).0;
            if ellipsis == 0 {
                let after = indices
                    .span((ellipsis + '\u{2026}'.len_utf8(), text.len()))
                    .0;
                assert!(glyph_x(first.run.line(), after) < glyph_x(first.run.line(), mark));
            } else {
                let before = indices.span((0, ellipsis)).0;
                assert!(glyph_x(first.run.line(), mark) < glyph_x(first.run.line(), before));
            }
        }
    });
}

#[test]
fn issue_719_grid_tip_aligns_rtl_lines_and_keeps_the_dot_before_the_extension() {
    use crate::row::filename::{self, tests::*};

    with_window(|window| {
        let mut metrics = Metrics::board();
        metrics.min_cell = 74.;
        let font = gpui::font("JetBrains Mono");
        let view = (340., 500.);
        for name in REPROS.into_iter().chain([DATED_NAME, "report.pdf"]) {
            let tip = prepare(None, &hovered_tile(), name, &metrics, view, &font, window);
            let rtl = filename::is_rtl(name);
            let last = tip.lines.last().unwrap();
            if rtl {
                let suffix = filename::extension(name).unwrap();
                let suffix = filename::suffix_with_token(name, suffix);
                let byte = last.line().len - '\u{2069}'.len_utf8() - suffix.len();
                assert!((byte..byte + suffix.len() - 1)
                    .all(|at| glyph_x(last.line(), at) < glyph_x(last.line(), at + 1)));
                let right = tip.line_x(last, metrics.gap) + f32::from(last.line().width);
                assert!((right - (tip.rect.width - metrics.gap)).abs() <= WIDTH_TOLERANCE_PX);
            } else {
                assert_eq!(last.line().len, name.len());
                assert_eq!(tip.line_x(last, metrics.gap), metrics.gap);
            }
            assert_eq!(tip.name, name);
        }
        let size = px(metrics.caption);
        let isolated = run("\u{200f}\u{2066}.mkv\u{2069}", &font, size, window);
        let plain = run(".mkv", &font, size, window);
        assert!(f32::from((isolated.line().width - plain.line().width).abs()) < 0.01);
    });
}

#[test]
fn issue_719_grid_tip_wraps_an_overlong_extension_inside_the_plate() {
    with_window(|window| {
        let mut metrics = Metrics::board();
        metrics.min_cell = 74.;
        let font = gpui::font("JetBrains Mono");
        let name = format!("\u{5d0}.{}", "w".repeat(80));
        let tip = prepare(
            None,
            &hovered_tile(),
            &name,
            &metrics,
            (340., 500.),
            &font,
            window,
        );
        let room = tip.rect.width - 2. * metrics.gap;
        assert!(tip.lines.len() > 2);
        for line in &tip.lines {
            let width = f32::from(line.line().width);
            assert!(width <= room + WIDTH_TOLERANCE_PX, "{width} > {room}");
            let right = tip.line_x(line, metrics.gap) + width;
            assert!((right - (tip.rect.width - metrics.gap)).abs() <= WIDTH_TOLERANCE_PX);
        }
    });
}

#[test]
fn issue_719_grid_rtl_washes_and_bold_mark_the_same_glyphs() {
    use crate::{
        grid::{captions, tile},
        row::filename::tests::*,
    };

    with_window(|window| {
        let shaping = tile::Shaping {
            listing: 1,
            font: gpui::font("DejaVu Sans"),
            size: px(14.),
            scale: window.scale_factor(),
        };
        let facts = flea::protocol::RowFacts {
            name: format!("folder/{MATCH_NAME}"),
            ..Default::default()
        };
        let overlay = super::super::Overlay {
            leaf: true,
            ..Default::default()
        };
        let tile = tile::prepare_for(&overlay, &facts, 32, 2, &shaping, window);
        assert_eq!(tile.caption, MATCH_NAME);
        let marks = captions::caption_marks(&tile.caption, MATCH_QUERY);
        let label_width = tile.lines[0].centred;
        let washes = tile::washes(&tile, &marks, label_width, 16.);
        let intervals: Vec<_> = washes
            .iter()
            .map(|rect| (px(rect.x), px(rect.x + rect.width)))
            .collect();
        let bold = tile::bold(&tile, &marks, &shaping, window);
        assert_cross_suffix_match(
            tile.lines[0].run.line(),
            bold[0].as_ref().unwrap().run.line(),
            &intervals,
            (&shaping.font, shaping.size),
            window,
        );
    });
}
