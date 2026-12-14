use super::*;
use crate::g2::doc_preview::selection::tests::mounted::{click_count, clipboard, drag_points, run};
use gpui::{Entity, Point, VisualTestContext};
use std::ops::Range;

#[test]
fn archive_drag_across_ellipsis_copies_the_entire_entry() {
    archive_elided_copy(true);
}

#[test]
fn r2_quick_look_archive_elided_title_copies_full_name() {
    archive_elided_copy(false);
}

fn archive_elided_copy(column: bool) {
    run_archive(
        format!("{}.zip", "long-filename-".repeat(16)),
        column,
        |view, name, cx| {
            let (from, to) = view.read_with(cx, |view, _| {
                assert!(view.drawn()[0].0.contains('\u{2026}'));
                let span = &view.selection.spans[0];
                let y = span.bounds.center().y;
                (
                    point(span.bounds.left(), y),
                    point(span.bounds.right() + px(1.), y),
                )
            });
            drag_points(from, to, cx);
            cx.simulate_keystrokes("ctrl-c");
            assert_eq!(clipboard(cx).as_deref(), Some(name));
            cx.simulate_keystrokes("ctrl-a ctrl-c");
            if column {
                assert_eq!(clipboard(cx), Some(format!("{name}\n")));
            } else {
                assert!(clipboard(cx).unwrap().starts_with(&format!("{name}\n")));
            }
            cx.simulate_keystrokes("escape");
            view.read_with(cx, |view, _| assert!(view.selection.range().is_none()));
        },
    );
}

fn run_archive(
    name: String,
    column: bool,
    test: impl FnOnce(Entity<ArchiveView>, &str, &mut VisualTestContext),
) {
    let path = if column {
        "/fixture/a.zip".into()
    } else {
        format!("/fixture/{name}")
    };
    run(
        |_, cx| {
            let theme = crate::palette::Theme::default();
            let mark = crate::row::marks::Mark::File.svg();
            let mut view = ArchiveView::new(
                Palette {
                    background: theme.background,
                    foreground: theme.foreground,
                    muted: theme.muted,
                    muted_frame: theme.muted_frame,
                },
                Metrics {
                    inset: 14.,
                    gap: 9.,
                    row: 22.,
                    glyph: 12.,
                    font: gpui::font("monospace"),
                    name: px(14.),
                    caption: px(12.),
                    more_opacity: 0.6,
                },
                mark.clone(),
                mark,
                crate::row::marks::Mark::Folder.svg(),
            );
            view.column = column;
            view.set_catalog(Arc::new(crate::test_catalogs::english()), cx);
            view.set_subject(&path, false, cx);
            view.answered(
                &path,
                Meta {
                    entries: 1,
                    names: vec![(name.clone(), false)],
                    ..Meta::default()
                },
                cx,
            );
            view
        },
        |view, cx| test(view, &name, cx),
    );
}

fn title_point(span: &super::super::selection::Span, drawn: usize) -> Point<Pixels> {
    point(
        span.bounds.left() + span.line.x_for_index(drawn),
        span.bounds.center().y,
    )
}

fn assert_title_drag(
    view: &Entity<ArchiveView>,
    drawn: Range<usize>,
    expected: &str,
    cx: &mut VisualTestContext,
) {
    let (from, to) = view.read_with(cx, |view, _| {
        let span = &view.selection.spans[0];
        (title_point(span, drawn.start), title_point(span, drawn.end))
    });
    drag_points(from, to, cx);
    cx.simulate_keystrokes("ctrl-c");
    assert_eq!(clipboard(cx).as_deref(), Some(expected));
    view.read_with(cx, |view, _| {
        let span = &view.selection.spans[0];
        assert_eq!(view.selection.span_part(span), Some(drawn));
    });
}

#[test]
fn middle_elided_archive_title_maps_ascii_suffix_and_crossing_drags() {
    run_archive(
        format!("{}-tailword.zip", "long-name-".repeat(16)),
        false,
        |view, name, cx| {
            let (cut, tail) = view.read_with(cx, |view, _| {
                view.selection.spans[0]
                    .middle_elision
                    .expect("middle elision")
            });
            let source = name.len() - "tailword.zip".len();
            assert!(source >= tail && cut > 2);
            let drawn = cut + 3 + (source - tail);
            assert_title_drag(&view, drawn..drawn + 4, "tail", cx);
            assert_title_drag(&view, 2..drawn + 4, &name[2..source + 4], cx);
        },
    );
}

#[test]
fn middle_elided_archive_title_maps_unicode_suffix_and_literal_ellipsis() {
    let word = "caf\u{e9}";
    let name = format!("a\u{2026}b{}-{word}-tail.zip", "\u{e9}\u{3b1}-".repeat(40));
    run_archive(name, false, |view, name, cx| {
        let (cut, tail, word_at, ellipsis_at) = view.read_with(cx, |view, _| {
            let span = &view.selection.spans[0];
            let (cut, tail) = span.middle_elision.expect("middle elision");
            let drawn = &view.frame.as_ref().unwrap().1.name.as_ref().unwrap().drawn;
            assert_ne!(drawn.find('\u{2026}'), Some(cut));
            assert_eq!(&drawn[cut..cut + 3], "\u{2026}");
            let word_at = drawn.rfind(word).expect("suffix word");
            (
                cut,
                tail,
                title_point(span, word_at + 1),
                title_point(span, cut),
            )
        });
        let source = name.rfind(word).unwrap();
        let drawn = cut + 3 + (source - tail);
        assert_title_drag(&view, drawn + 2..drawn + word.len(), "f\u{e9}", cx);
        click_count(word_at, 2, cx);
        cx.simulate_keystrokes("ctrl-c");
        assert_eq!(clipboard(cx).as_deref(), Some(word));
        click_count(ellipsis_at + point(px(0.25), px(0.)), 2, cx);
        view.read_with(cx, |view, _| assert!(view.selection.range().is_none()));
        click_count(word_at, 3, cx);
        cx.simulate_keystrokes("ctrl-c");
        assert_eq!(clipboard(cx).as_deref(), Some(name));
    });
}
