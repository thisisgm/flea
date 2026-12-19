use super::*;
use crate::{list::bench::bench_typeface, palette::hidden_name_ink, row::marks::Mark as FileMark};
use gpui::{AppContext, TestAppContext};
use std::cell::RefCell;

thread_local! {
    static INKS: RefCell<Option<Vec<Hsla>>> = const { RefCell::new(None) };
}

pub(super) fn record(ink: Hsla) {
    INKS.with_borrow_mut(|inks| {
        if let Some(inks) = inks {
            inks.push(ink);
        }
    });
}

pub(crate) fn capture_inks(draw: impl FnOnce()) -> Vec<Hsla> {
    INKS.with_borrow_mut(|inks| *inks = Some(Vec::new()));
    draw();
    INKS.with_borrow_mut(|inks| inks.take().unwrap())
}

#[gpui::test]
fn archive_hidden_heading_and_entries_use_the_archive_ground(cx: &mut TestAppContext) {
    let theme = crate::palette::Theme::default();
    let palette = Palette {
        background: theme.surface,
        foreground: theme.foreground,
        muted: theme.muted,
        muted_frame: theme.muted_frame,
    };
    let metrics = Metrics {
        inset: 14.,
        gap: 9.,
        row: 22.,
        glyph: 12.,
        font: bench_typeface().font,
        name: px(14.),
        caption: px(12.),
    };
    let mark = FileMark::File.svg();
    let window = cx.add_window(|_, cx| {
        let mut view =
            ArchiveView::new(palette, metrics, mark.clone(), mark, FileMark::Folder.svg());
        view.set_catalog(Arc::new(crate::test_catalogs::english()), cx);
        view.set_subject("/docs/archive.zip", false, cx);
        assert!(view.answered(
            "/docs/archive.zip",
            Meta {
                entries: 3,
                names: vec![
                    ("nested/.secret".into(), false),
                    ("nested/readme".into(), false)
                ],
                ..Meta::default()
            },
            cx,
        ));
        view
    });
    let quiet = hidden_name_ink(palette.muted, palette.background);
    assert_ne!(quiet, palette.muted);
    assert_ne!(quiet, palette.foreground);
    for (hidden, heading) in [(false, palette.foreground), (true, quiet)] {
        window
            .update(cx, |view, _, cx| {
                view.set_subject("/docs/archive.zip", hidden, cx)
            })
            .unwrap();
        let inks = cx
            .update_window(window.into(), |_, window, cx| {
                window.refresh();
                capture_inks(|| window.draw(cx).clear(cx))
            })
            .unwrap();
        assert_eq!(
            inks,
            [
                heading,
                palette.muted,
                quiet,
                palette.muted,
                crate::palette::small_label(palette.background, palette.muted)
            ]
        );
        let more = inks.last().unwrap();
        assert_eq!(more.a, 1.);
        assert!(
            flea::theme::ratio(
                crate::palette::color(*more),
                crate::palette::color(palette.background)
            ) >= 5.5
        );
    }
}
