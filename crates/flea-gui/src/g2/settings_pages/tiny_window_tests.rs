//! S1A-6: in a window too small for a row's controls, every Settings label elides on one line and never vanishes.
use super::geometry as g;
use super::tests::panel;
use super::view::SettingsView;
use flea::ui_logic_settings_pages::rows::Kind;
use gpui::{px, size, TestAppContext};

#[gpui::test]
fn s1a6_labels_elide_and_never_vanish_in_a_tiny_window(cx: &mut TestAppContext) {
    let (view, mut cx) = cx.add_window_view(|_, cx| SettingsView::new(panel("{}"), cx));
    for (width, height) in [(320., 200.), (360., 240.), (400., 260.)] {
        cx.simulate_resize(size(px(width), px(height)));
        view.update(&mut cx, |view, cx| {
            view.panel.show_section("view");
            cx.notify();
        });
        cx.update(|window, cx| window.draw(cx));
        let (rows, heights, floor, line) = view.read_with(&cx, |view, _| {
            (
                view.panel.rows.clone(),
                view.panel.heights(),
                f32::from(view.typeface.body) * super::geometry::LABEL_FLOOR,
                view.panel.scale.row,
            )
        });
        let mut drawn = 0;
        for (at, row) in rows.iter().enumerate() {
            if !matches!(
                row.kind,
                Kind::Fact | Kind::Lock | Kind::Check | Kind::Choice | Kind::Action
            ) {
                continue;
            }
            assert!(
                heights[at] < 3. * line,
                "at {width}x{height} {} stacks {}px tall",
                row.id,
                heights[at]
            );
            let selector: &'static str =
                Box::leak(format!("settings-label-{}", row.id).into_boxed_str());
            let Some(label) = cx.debug_bounds(selector) else {
                continue;
            };
            drawn += 1;
            assert!(
                f32::from(label.size.width) >= floor - 0.5,
                "at {width}x{height} the {} label is {}px wide",
                row.id,
                f32::from(label.size.width)
            );
        }
        assert!(drawn > 0, "no View label was drawn at {width}x{height}");
    }
    // A hypothetical pane below the card's width floor still keeps the label renderer's one-line cap.
    cx.simulate_resize(size(px(320.), px(200.)));
    cx.update(|window, cx| {
        let view = view.read(cx);
        let row = view
            .panel
            .rows
            .iter()
            .find(|row| row.id == "wrapCursor")
            .expect("View lists wrapCursor");
        let s = g::Scale::at(&view.typeface);
        let width = g::pane_size(320. - 2. * g::CLAMP, 0., s).0;
        let label = row.label.resolve(&view.panel.catalog);
        let room = view.room(row, false, width, window).label;
        assert!(room > 0.);
        assert!(view.shaped(label, view.typeface.body, window) > room);
        assert_eq!(
            view.label_lines(row, None, width, window),
            1,
            "a label past two lines keeps one elided line"
        );
    });
}

fn assert_compact_320x200_single_line(
    app: &mut TestAppContext,
    base: u32,
    section: &'static str,
    row_ids: &[&str],
) {
    use crate::list::bench;

    let (view, mut cx) = app.add_window_view(|window, cx| {
        window.activate_window();
        let mut p = panel("{}");
        p.show_section(section);
        let mut view = SettingsView::new(p, cx);
        view.typeface = bench::bench_typeface().at_base(base);
        view
    });
    cx.simulate_resize(size(px(320.), px(200.)));
    cx.update(|window, cx| window.draw(cx));

    for &row_id in row_ids {
        // Scroll the target row into view so its painted caption bounds are checked directly.
        view.update(&mut cx, |view, cx| {
            if let Some(idx) = view.panel.rows.iter().position(|r| r.id == row_id) {
                view.panel.cursor = idx;
                view.panel.reveal();
            }
            cx.notify();
        });
        cx.update(|window, cx| window.draw(cx));

        let cap_sel: &'static str =
            Box::leak(format!("settings-caption-{row_id}").into_boxed_str());
        let cap_box = cx.debug_bounds(cap_sel);
        cx.update(|window, cx| {
            let view = view.read(cx);
            let idx = view
                .panel
                .rows
                .iter()
                .position(|r| r.id == row_id)
                .unwrap_or_else(|| panic!("missing {section}/{row_id}"));
            let row = &view.panel.rows[idx];
            let pane_w = view.panel.pane.0;
            let room = view.room(row, false, pane_w, window);
            assert!(
                !room.stacked_caption,
                "320x200 base={base} {section}/{row_id} stacked caption unexpectedly: {room:?} (pane_w={pane_w})"
            );
            let label_lines = view.label_lines_in(row, None, room.label, window);
            let expected_h = g::row_height(row, false, label_lines, view.panel.scale);
            assert_eq!(
                view.panel.heights()[idx],
                expected_h,
                "320x200 base={base} {section}/{row_id} row height must not add stacked caption lines"
            );
            let cap_bounds = cap_box.unwrap_or_else(|| {
                panic!("320x200 base={base} {section}/{row_id} caption bounds missing")
            });
            let max_single_line = px(view.panel.scale.line(g::WRAP_LINE) * 1.5);
            assert!(
                cap_bounds.size.height <= max_single_line,
                "320x200 base={base} {section}/{row_id} caption wrapped past one line: {cap_bounds:?} > {max_single_line:?}"
            );
        });
    }
    cx.update(|window, _| window.remove_window());
}

#[test]
fn compact_320x200_about_and_view_captions_stay_single_line_across_text_sizes() {
    use crate::list::bench;

    let mut app = bench::real_cx();
    app.update(|cx| {
        cx.text_system()
            .add_fonts(vec![std::borrow::Cow::Borrowed(
                include_bytes!("../../../tests/fonts/JetBrainsMono-Regular.ttf").as_slice(),
            )])
            .unwrap();
    });

    // At 320x200 across supported stops 9, 10, 11, 12, and 14, captioned About and View rows stay single-line.
    for base in [9, 10, 11, 12, 14] {
        for (section, row_ids) in [
            ("about", &["updates.autoCheck"][..]),
            ("view", &["groupByKind", "escapeUp"][..]),
        ] {
            assert_compact_320x200_single_line(&mut app, base, section, row_ids);
        }
    }

    // Preserve 560x720 text 20 stacking and 1280x800 text 14 inline layout.
    for (w, h, base, expect_stacked) in [(560., 720., 20, true), (1280., 800., 14, false)] {
        let (view, mut cx) = app.add_window_view(|window, cx| {
            window.activate_window();
            let mut p = panel("{}");
            p.show_section("about");
            let mut view = SettingsView::new(p, cx);
            view.typeface = bench::bench_typeface().at_base(base);
            view
        });
        cx.simulate_resize(size(px(w), px(h)));
        cx.update(|window, cx| window.draw(cx));
        cx.update(|window, cx| {
            let view = view.read(cx);
            let row = view
                .panel
                .rows
                .iter()
                .find(|r| r.id == "updates.autoCheck")
                .expect("Check automatically row");
            let room = view.room(row, false, view.panel.pane.0, window);
            assert_eq!(
                room.stacked_caption, expect_stacked,
                "{w}x{h} base={base} stacked_caption={expect_stacked} ({room:?})"
            );
        });
        cx.update(|window, _| window.remove_window());
    }
}

#[test]
fn compact_320x200_text_12_about_and_view_captions_stay_single_line() {
    use crate::list::bench;

    let mut app = bench::real_cx();
    app.update(|cx| {
        cx.text_system()
            .add_fonts(vec![std::borrow::Cow::Borrowed(
                include_bytes!("../../../tests/fonts/JetBrainsMono-Regular.ttf").as_slice(),
            )])
            .unwrap();
    });
    assert_compact_320x200_single_line(&mut app, 12, "about", &["updates.autoCheck"]);
    assert_compact_320x200_single_line(&mut app, 12, "view", &["groupByKind", "escapeUp"]);
}
