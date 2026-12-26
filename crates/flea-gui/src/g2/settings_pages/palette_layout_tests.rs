//! Exercise the palette's rendered layout on the same text system that lays out the shortcut sheet.
use super::SheetView;
use crate::g2::settings_pages::{
    scroll_tests::{draw, notch},
    sheet::{Sheet, Sources},
    tests::english,
};
use crate::list::Typeface;
use flea::ui_logic_settings_pages::{palette::Eligibility, sheet::MenuEntry, Text};
use gpui::{
    font, px, size, Bounds, Entity, Pixels, TestAppContext, TestDispatcher, VisualTestContext,
};
use std::borrow::Cow;

fn test_app() -> TestAppContext {
    let platform = gpui_platform::current_platform(true).text_system();
    let app = TestAppContext::build_with_text_system(TestDispatcher::new(0), None, platform);
    app.update(|cx| {
        cx.text_system()
            .add_fonts(vec![Cow::Borrowed(
                include_bytes!("../../../tests/fonts/JetBrainsMono-Regular.ttf").as_slice(),
            )])
            .unwrap();
    });
    app
}

fn mounted(
    app: &mut TestAppContext,
    sheet: Sheet,
    width: f32,
    height: f32,
    base: u32,
) -> (Entity<SheetView>, &mut VisualTestContext) {
    let (view, cx) = app.add_window_view(|window, cx| {
        let mut view = SheetView::new(sheet, cx);
        view.typeface = Typeface {
            font: font("JetBrains Mono"),
            ..Typeface::omarchy_default().at_base(base)
        };
        window.focus(&view.focus, cx);
        view
    });
    cx.simulate_resize(size(px(width), px(height)));
    draw(cx);
    (view, cx)
}

fn palette() -> Sheet {
    let menus = [
        "Make Executable",
        "Sprocket large",
        "Sprocket medium",
        "Sprocket small",
    ]
    .into_iter()
    .enumerate()
    .map(|(i, label)| MenuEntry {
        action: format!("fixture{i}"),
        label: Text::data(label.to_owned()),
        ..Default::default()
    })
    .collect();
    let sources = Sources {
        menus,
        ..Sources::default()
    };
    Sheet::new_palette("default", english(), sources, Eligibility::default())
}

fn get(cx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing {selector}"))
}

fn query(view: &Entity<SheetView>, cx: &mut VisualTestContext, text: &str) {
    view.update(cx, |view, cx| {
        view.sheet.query_changed(text.to_owned());
        cx.notify();
    });
    draw(cx);
}

#[test]
fn palette_layout_hugs_filtered_results_and_keeps_the_search_at_one_height() {
    for width in [1280., 560.] {
        let mut app = test_app();
        let (view, cx) = mounted(&mut app, palette(), width, 800., 14);
        let full = get(cx, "sheet-card");
        let search = get(cx, "palette-search");
        assert_eq!(full.size.width, px(540.));
        assert_eq!(full.size.height, px(460.));
        assert_eq!(full.top(), px(96.));
        assert_eq!(search.left() - full.left(), px(16.));
        assert_eq!(full.right() - search.right(), px(16.));
        assert_eq!(get(cx, "sheet-title").left(), search.left());
        assert_eq!(get(cx, "palette-label-0").left(), search.left());
        assert_eq!(
            view.read_with(cx, |view, _| view
                .probe
                .bounds("palette-heading-ink")
                .unwrap()
                .left()),
            search.left()
        );
        assert!(cx.debug_bounds("sheet-query-clear").is_none());

        let count = view.read_with(cx, |view, _| view.sheet.ranked.len());
        println!(
            "{width}x800 full {count} rows: width {} height {} top {} inset {}",
            full.size.width,
            full.size.height,
            full.top(),
            search.left() - full.left()
        );
        for (text, count, delta) in [
            ("make executable", 1, 0.),
            ("sprocket", 3, 64.),
            ("zzzzzzzzzz", 0, 0.),
        ] {
            query(&view, cx, text);
            let card = get(cx, "sheet-card");
            assert_eq!(get(cx, "palette-search"), search);
            assert_eq!(card.top(), full.top());
            assert_eq!(card.size.width, full.size.width);
            assert_eq!(
                view.read_with(cx, |view, _| view.sheet.ranked.len()),
                count,
                "{text}"
            );
            assert_eq!(card.size.height, px(131. + delta));
            let (body, content) = view.read_with(cx, |view, _| {
                (
                    view.probe.bounds("body").unwrap(),
                    view.probe.bounds("content").unwrap(),
                )
            });
            assert_eq!(body, content);
            assert_eq!(card.bottom() - body.bottom(), px(11.));
            assert!(cx.debug_bounds("sheet-query-clear").is_some());
            if count == 1 {
                assert_eq!(
                    get(cx, "palette-action-fixture0").left(),
                    full.left() + px(1.)
                );
            }
            if count == 0 {
                assert_eq!(get(cx, "palette-empty").left(), search.left());
            }
            println!(
                "{width}x800 {count} rows: width {} height {} top {} inset {}",
                card.size.width,
                card.size.height,
                card.top(),
                search.left() - full.left()
            );
        }
    }
}

#[test]
fn palette_layout_at_narrow_large_text_fits_the_disabled_row_and_scrolls_to_its_end() {
    let mut app = test_app();
    let (view, cx) = mounted(&mut app, palette(), 560., 510., 20);
    let card = get(cx, "sheet-card");
    let search = get(cx, "palette-search");
    assert_eq!(card.left(), px(8.));
    assert_eq!(card.right(), px(552.));
    assert_eq!(card.bottom(), px(502.));
    let body = view.read_with(cx, |view, _| view.probe.bounds("body").unwrap());
    assert_eq!(card.bottom() - body.bottom(), px(11.));
    assert_eq!(get(cx, "sheet-fade-0").bottom(), body.bottom());

    notch(cx, body.center(), 1.);
    draw(cx);
    let first = view.read_with(cx, |view, _| view.sheet.scroll);
    assert!(first > 0.);
    notch(cx, body.center(), 1000.);
    draw(cx);
    view.read_with(cx, |view, _| {
        assert!(view.sheet.scroll > first);
        let content = view.probe.bounds("content").unwrap();
        assert_eq!(content.bottom(), body.bottom());
    });
    assert!(cx.debug_bounds("sheet-fade-0").is_none());

    query(&view, cx, "focus the preview");
    let label = get(cx, "palette-label-0");
    let reason = get(cx, "palette-reason-0");
    let keys = get(cx, "palette-keys-0");
    let ink = view.read_with(cx, |view, _| {
        view.probe.bounds("palette-label-ink").unwrap()
    });
    assert_eq!(ink.left(), search.left());
    assert!(ink.right() <= label.right());
    assert_eq!(keys.right(), search.right());
    assert!(reason.left() > label.right() && keys.left() > reason.right());
    assert!(
        reason.size.width >= px(160.),
        "disabled explanation has room: {reason:?}"
    );
    assert!((keys.center().y - reason.center().y).abs() <= px(0.5));
    assert_eq!(get(cx, "palette-search"), search);
}

#[test]
fn palette_layout_keeps_the_legacy_shortcut_card_geometry() {
    let mut app = test_app();
    let sheet = Sheet::new("default", english(), Sources::default());
    let (_, cx) = mounted(&mut app, sheet, 1280., 800., 14);
    let card = get(cx, "sheet-card");
    assert_eq!((card.left(), card.top()), (px(326.), px(58.)));
    assert_eq!(card.size, size(px(628.), px(684.)));
}
