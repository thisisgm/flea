use super::*;
use crate::g2::doc_preview::selection::tests::mounted::{clipboard, drag_points, run};

#[test]
fn archive_drag_across_ellipsis_copies_the_entire_entry() {
    archive_elided_copy(true);
}

#[test]
fn r2_quick_look_archive_elided_title_copies_full_name() {
    archive_elided_copy(false);
}

fn archive_elided_copy(column: bool) {
    let name = format!("{}.zip", "long-filename-".repeat(16));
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
        |view, cx| {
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
            assert_eq!(clipboard(cx).as_deref(), Some(name.as_str()));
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
