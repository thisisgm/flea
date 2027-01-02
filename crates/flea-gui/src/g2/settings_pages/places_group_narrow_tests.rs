//! Regression tests for Settings > Places Kind::Group narrow stacking, search heading bounds/reveal, clamping, interaction, and AccessKit label.
use super::{
    geometry::{self as g, GroupLayoutKind},
    panel::Panel,
    seams::{Facts, MemoryStore, Request},
    view::SettingsView,
};
use crate::{list::bench, window::window_controls::tests::drive::catalog};
use flea::jsondoc::Json;
use gpui::{
    accesskit::Role as AkRole, px, size, Entity, Modifiers, MouseButton, Pixels, VisualTestContext,
};
use std::borrow::Cow;
use std::cell::RefCell;
use std::rc::Rc;

fn add_test_font(app: &mut gpui::TestAppContext) {
    app.update(|cx| {
        cx.text_system()
            .add_fonts(vec![Cow::Borrowed(
                include_bytes!("../../../tests/fonts/JetBrainsMono-Regular.ttf").as_slice(),
            )])
            .unwrap();
    });
}

fn open_places(
    app: &mut gpui::TestAppContext,
    cat: std::sync::Arc<flea::i18n::I18n>,
    width: f32,
    height: f32,
    text_size: u32,
) -> (Entity<SettingsView>, VisualTestContext) {
    let mut panel = Panel::new(
        Box::new(MemoryStore::new(Json::Null)),
        Facts::default(),
        cat,
    );
    panel.show_section("places");
    let (view, cx) = app.add_window_view(|window, cx| {
        window.activate_window();
        let mut view = SettingsView::new(panel, cx);
        view.typeface = bench::bench_typeface().at_base(text_size);
        window.focus(&view.focus, cx);
        view
    });
    cx.simulate_resize(size(px(width), px(height)));
    (view, cx)
}

fn content_x_bounds(view: &SettingsView) -> (Pixels, Pixels) {
    let s = view.panel.scale;
    let card = view.probe.bounds("card").expect("settings card bounds");
    let clip = view.probe.bounds("pane-clip").expect("pane-clip bounds");
    (
        clip.left() + px(s.of(g::PAD_X)),
        card.right() - px(g::BORDER) - px(s.of(g::PAD_X)),
    )
}

#[test]
fn narrow_settings_places_560_text20_stacks_add_folder_inside_card_with_action_a11y_label() {
    let mut app = bench::real_cx();
    add_test_font(&mut app);

    for locale in ["de", "el", "hu", "pseudo"] {
        let cat = if locale == "pseudo" {
            catalog("pseudo")
        } else {
            crate::row::fit_tests::catalog(locale)
        };
        let expected_action = cat.tr("settings.places.add_folder");
        let (view, mut cx) = open_places(&mut app, cat, 560., 720., 20);
        cx.simulate_accessibility_activation();
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx);
        });

        let btn = cx.debug_bounds("settings-group-action");
        cx.update(|window, cx| {
            let view = view.read(cx);
            let card = view.probe.bounds("card").expect("card bounds");
            let clip = view.probe.bounds("pane-clip").expect("pane-clip bounds");
            let inner_right = card.right() - px(g::BORDER);
            let fav_idx = view
                .panel
                .rows
                .iter()
                .position(|row| row.action == "addFavourite")
                .expect("FAVORITES action group row");
            assert_eq!(
                view.panel.group_layouts[fav_idx],
                GroupLayoutKind::StackedAction
            );
            let fav_h = view.panel.heights()[fav_idx];
            let inline_h = g::row_height_with_group(
                &view.panel.rows[fav_idx],
                fav_idx == 0,
                1,
                GroupLayoutKind::InlineAction,
                view.panel.scale,
            );
            assert!(fav_h > inline_h + 10., "{locale}: {fav_h} <= {inline_h}");

            let update = window.last_a11y_update().expect("a11y update");
            let labels: Vec<&str> = update
                .tree
                .nodes
                .iter()
                .filter(|(_, node)| node.role() == AkRole::Button)
                .filter_map(|(_, node)| node.label())
                .collect();
            assert!(
                labels.contains(&expected_action.as_str()),
                "{locale}: missing {expected_action:?} in {labels:?}"
            );
            let btn = btn.unwrap_or_else(|| panic!("{locale}: missing settings-group-action"));
            assert!(btn.right() <= inner_right + px(0.5), "{locale}: {btn:?}");
            assert!(btn.left() >= clip.left() - px(0.5), "{locale}: {btn:?}");
        });
        cx.update(|window, _| window.remove_window());
    }

    // Desktop 1280x800 text-14 English keeps FAVORITES and + Add This Folder inline (unstacked).
    let (view, mut cx) = open_places(&mut app, super::tests::english(), 1280., 800., 14);
    cx.update(|window, cx| window.draw(cx));
    cx.update(|_, cx| {
        let view = view.read(cx);
        let fav_idx = view
            .panel
            .rows
            .iter()
            .position(|row| row.action == "addFavourite")
            .unwrap();
        assert_eq!(
            view.panel.group_layouts[fav_idx],
            GroupLayoutKind::InlineAction
        );
        let fav_h = view.panel.heights()[fav_idx];
        let inline_h = g::row_height(&view.panel.rows[fav_idx], fav_idx == 0, 1, view.panel.scale);
        assert!((fav_h - inline_h).abs() <= 0.5);
    });
    cx.update(|window, _| window.remove_window());
}

#[test]
fn wrapped_settings_search_heading_omits_stacked_action_height_in_geometry_and_reveal() {
    let mut app = bench::real_cx();
    add_test_font(&mut app);

    let (view, mut cx) = open_places(&mut app, catalog("pseudo"), 560., 720., 20);
    let query = view.read_with(&cx, |v, _| {
        v.panel
            .rows
            .iter()
            .find(|row| row.action == "addFavourite")
            .unwrap()
            .label
            .resolve(&v.panel.catalog)
    });
    view.update(&mut cx, |view, cx| {
        view.panel.open_search();
        view.panel.query_changed(query.clone());
        cx.notify();
    });
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
    });

    assert!(cx.debug_bounds("settings-group-action").is_none());

    cx.update(|window, cx| {
        let view = view.read(cx);
        let s = view.panel.scale;
        let title_b = view.probe.bounds("group-title:0").expect("title bounds");
        let sec_b = view
            .probe
            .bounds("group-section:0")
            .expect("section bounds");
        let (content_left, content_right) = content_x_bounds(view);
        assert!(
            title_b.left() >= content_left - px(0.5) && title_b.right() <= content_right + px(0.5),
            "title {title_b:?} escaped [{content_left:?}, {content_right:?}]"
        );
        assert!(
            sec_b.left() >= content_left - px(0.5) && sec_b.right() <= content_right + px(0.5),
            "section {sec_b:?} clipped past content_right {content_right:?}"
        );
        assert!(
            sec_b.top() >= title_b.bottom() - px(0.5),
            "stacked section {sec_b:?} must sit below title {title_b:?}"
        );

        let width = view.panel.pane.0;
        let group = view
            .panel
            .results
            .iter()
            .find(|g| {
                g.heading.is_some_and(|h| {
                    view.panel.everything_rows(g.section)[h].action == "addFavourite"
                })
            })
            .expect("FAVORITES group in search results");
        let heading_row = &view.panel.everything_rows(group.section)[group.heading.unwrap()];
        let section_name = view
            .panel
            .catalog
            .tr(flea::ui_logic_settings_pages::pages::SECTIONS[group.section].label);
        let layout = view.group_heading_layout(heading_row, Some(&section_name), width, window);
        assert_eq!(layout.kind, GroupLayoutKind::StackedSection);
        assert!(layout.stacked());
        assert!(
            (1..=3).contains(&layout.text_lines),
            "expected readable full-width wrap, got {} lines",
            layout.text_lines
        );

        let mut line = super::draw::Line::result(heading_row, group.heading_run, None, false);
        line.section = Some(section_name);
        view.layout_line(&mut line, width, window);
        let measured_h = view.measure_line_heights(&[line], width, window)[0];
        let expected_section = g::row_height_with_group(
            heading_row,
            true,
            layout.text_lines,
            GroupLayoutKind::StackedSection,
            s,
        );
        let phantom_stacked = g::row_height_with_group(
            heading_row,
            true,
            layout.text_lines,
            GroupLayoutKind::StackedAction,
            s,
        );
        assert!((measured_h - expected_section).abs() < 0.01);
        assert!(phantom_stacked - measured_h > 10.0);
        assert!((view.panel.results_height - expected_section).abs() <= 0.5);
    });

    // Multi-result narrow search: verify horizontal bounds across multiple headings and reveal to an offscreen hit.
    view.update(&mut cx, |view, cx| {
        view.panel.query_changed("longer".into());
        cx.notify();
    });
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
    });
    let (total_hits, results_h, viewport_h, group_indices) = view.read_with(&cx, |v, _| {
        let (mut at, mut hits, mut groups) = (0usize, 0usize, Vec::new());
        for grp in &v.panel.results {
            if grp.heading.is_some() {
                groups.push(at);
                at += 1;
            }
            if grp.hits.is_empty() {
                hits += 1;
            }
            hits += grp.hits.len();
            at += grp.hits.len();
        }
        (hits, v.panel.results_height, v.panel.pane.1, groups)
    });
    assert!(total_hits >= 10 && results_h > viewport_h + 100.);
    let (content_left, content_right) = view.read_with(&cx, |v, _| content_x_bounds(v));
    assert!(group_indices.len() >= 2);
    view.read_with(&cx, |v, _| {
        let mut checked = 0usize;
        for &idx in &group_indices {
            if let Some(sec) = v.probe.bounds(&format!("group-section:{idx}")) {
                assert!(
                    sec.left() >= content_left - px(0.5) && sec.right() <= content_right + px(0.5),
                    "multi-result section #{idx} {sec:?} escaped [{content_left:?}, {content_right:?}]"
                );
                checked += 1;
            }
            if let Some(ttl) = v.probe.bounds(&format!("group-title:{idx}")) {
                assert!(
                    ttl.left() >= content_left - px(0.5) && ttl.right() <= content_right + px(0.5),
                    "multi-result title #{idx} {ttl:?} escaped [{content_left:?}, {content_right:?}]"
                );
            }
        }
        assert!(checked >= 2, "expected >= 2 measured search sections");
    });
    for _ in 0..(total_hits - 1) {
        cx.simulate_keystrokes("down");
    }
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
    });
    let (final_hit, scroll_after) =
        view.read_with(&cx, |v, _| (v.panel.hit, v.panel.results_scroll));
    assert_eq!(final_hit, total_hits - 1);
    assert!(
        scroll_after > 0.,
        "offscreen search hit must scroll into view"
    );
    cx.update(|window, _| window.remove_window());

    // Wide desktop English search keeps short heading + section inline inside content_right.
    let (wide, mut wide_cx) = open_places(&mut app, super::tests::english(), 1280., 800., 14);
    wide.update(&mut wide_cx, |v, cx| {
        v.panel.open_search();
        v.panel.query_changed("Favorites".into());
        cx.notify();
    });
    wide_cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
    });
    wide_cx.update(|window, cx| {
        let v = wide.read(cx);
        let wide_sec = v.probe.bounds("group-section:0").expect("wide section");
        let (_, content_right) = content_x_bounds(v);
        assert!(wide_sec.right() <= content_right + px(0.5));
        let grp = &v.panel.results[0];
        let row = &v.panel.everything_rows(grp.section)[grp.heading.unwrap()];
        let sec = v
            .panel
            .catalog
            .tr(flea::ui_logic_settings_pages::pages::SECTIONS[grp.section].label);
        assert_eq!(
            v.group_heading_layout(row, Some(&sec), v.panel.pane.0, window)
                .kind,
            GroupLayoutKind::Plain
        );
    });
    wide_cx.update(|window, _| window.remove_window());
}

#[test]
fn stacked_places_group_action_handles_pointer_click_enter_space_and_reveal() {
    let mut app = bench::real_cx();
    add_test_font(&mut app);

    let emitted = Rc::new(RefCell::new(Vec::<Request>::new()));
    let seen = emitted.clone();
    let (view, mut cx) = open_places(&mut app, catalog("pseudo"), 560., 720., 20);
    let _sub = cx.update(|_, cx| {
        cx.subscribe(&view, move |_, req: &Request, _| {
            seen.borrow_mut().push(req.clone());
        })
    });
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
    });

    let fav_idx = view.read_with(&cx, |v, _| {
        v.panel
            .rows
            .iter()
            .position(|row| row.action == "addFavourite")
            .unwrap()
    });
    view.update(&mut cx, |v, cx| {
        v.panel.wheel(240.);
        v.panel.focus_pane_row(fav_idx);
        v.panel.reveal();
        cx.notify();
    });
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
    });
    assert_eq!(view.read_with(&cx, |v, _| v.panel.scroll), 0.);

    emitted.borrow_mut().clear();
    cx.simulate_keystrokes("enter");
    assert!(emitted
        .borrow()
        .contains(&Request::Host("addFavourite".into())));

    emitted.borrow_mut().clear();
    cx.simulate_keystrokes("space");
    assert!(emitted
        .borrow()
        .contains(&Request::Host("addFavourite".into())));

    let center = cx
        .debug_bounds("settings-group-action")
        .expect("stacked settings-group-action bounds")
        .center();
    emitted.borrow_mut().clear();
    cx.simulate_mouse_down(center, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(center, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert!(emitted
        .borrow()
        .contains(&Request::Host("addFavourite".into())));

    cx.update(|window, _| window.remove_window());
}
