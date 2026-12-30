//! Narrow Settings (560x740 text 20) choice recognizability and Persian Display digit formatting tests.
use super::{
    panel::Panel,
    seams::{Facts, MemoryStore},
    view::SettingsView,
};
use crate::{list::bench, window::window_controls::tests::drive::catalog};
use flea::jsondoc::Json;
use flea::ui_logic_settings_pages::pages::{display_rows, scale_label, State};
use gpui::{px, size};
use std::borrow::Cow;

#[test]
fn narrow_settings_560_text20_keeps_folder_size_and_choices_recognizable() {
    let mut app = bench::real_cx();
    app.update(|cx| {
        cx.text_system()
            .add_fonts(vec![Cow::Borrowed(
                include_bytes!("../../../tests/fonts/JetBrainsMono-Regular.ttf").as_slice(),
            )])
            .unwrap();
    });

    for locale in ["da", "no", "th", "pseudo"] {
        for folder_size in ["size", "items"] {
            let settings = flea::jsondoc::parse(&format!(
                r#"{{"folderSize":"{folder_size}","rememberPerFolder":"both","density":"comfortable","columnsLimit":3}}"#
            ))
            .unwrap();
            let cat = if locale == "pseudo" {
                catalog("pseudo")
            } else {
                crate::row::fit_tests::catalog(locale)
            };
            let mut panel = Panel::new(Box::new(MemoryStore::new(settings)), Facts::default(), cat);
            panel.show_section("view");
            let (view, mut cx) = app.add_window_view(|window, cx| {
                window.activate_window();
                let mut view = SettingsView::new(panel, cx);
                view.typeface = bench::bench_typeface().at_base(20);
                view
            });
            cx.simulate_resize(size(px(560.), px(740.)));
            cx.update(|window, cx| window.draw(cx));

            for id in [
                "folderSize",
                "rememberPerFolder",
                "density",
                "columns",
                "columnsLimit",
            ] {
                let value_sel = format!("settings-value-{id}");
                let label_sel = format!("settings-label-{id}");
                let value_bounds = cx.debug_bounds(Box::leak(value_sel.into_boxed_str()));
                let label_bounds = cx
                    .debug_bounds(Box::leak(label_sel.into_boxed_str()))
                    .unwrap_or_else(|| panic!("{locale} {folder_size} missing label {id}"));
                cx.update(|window, cx| {
                    let view = view.read(cx);
                    let row = view
                        .panel
                        .rows
                        .iter()
                        .find(|r| r.id == id)
                        .expect("view row");
                    let segment = row.kind == flea::ui_logic_settings_pages::rows::Kind::Choice
                        && view.fits(row, view.panel.pane.0, window);
                    if segment {
                        return;
                    }
                    let room = view.room(row, false, view.panel.pane.0, window);
                    let value_text = row.value.resolve(&view.panel.catalog);
                    let vbounds = value_bounds
                        .unwrap_or_else(|| panic!("{locale} {folder_size} missing value {id}"));
                    let needed = view.shaped(value_text.clone(), view.typeface.body, window);
                    if room.stacked {
                        assert!(
                            f32::from(vbounds.size.width) >= 120.,
                            "{locale} {folder_size} {id} stacked value too narrow: {vbounds:?}"
                        );
                        assert!(
                            label_bounds.bottom() <= vbounds.top(),
                            "{locale} {folder_size} {id} value should sit under label"
                        );
                    } else {
                        assert!(
                            f32::from(vbounds.size.width) >= needed.min(80.),
                            "{locale} {folder_size} {id} unstacked value collapsed: {vbounds:?} vs {needed}"
                        );
                    }
                    let row_box = view.probe.bounds(&format!("row:{id}")).unwrap();
                    assert!(
                        vbounds.bottom() <= row_box.bottom() + px(0.5),
                        "{locale} {folder_size} {id} value overflows row"
                    );
                    if locale == "pseudo" {
                        let lines = view.label_lines_in(row, None, room.label, window);
                        let min_two_line_h =
                            px(view.panel.scale.line(super::geometry::WRAP_LINE) * 1.8);
                        assert!(
                            lines == 2 && label_bounds.size.height >= min_two_line_h,
                            "{locale} {id} collapsed to 1 line: lines={lines} bounds={label_bounds:?}"
                        );
                    }
                });
            }
            cx.update(|window, _| window.remove_window());
        }
    }

    // Normal English 1280 and 560 at text 14 keep single-line (unstacked) Folder size.
    for width in [1280., 560.] {
        let mut panel = Panel::new(
            Box::new(MemoryStore::new(Json::Null)),
            Facts::default(),
            super::tests::english(),
        );
        panel.show_section("view");
        let (view, mut cx) = app.add_window_view(|window, cx| {
            window.activate_window();
            let mut view = SettingsView::new(panel, cx);
            view.typeface = bench::bench_typeface().at_base(14);
            view
        });
        cx.simulate_resize(size(px(width), px(740.)));
        cx.update(|window, cx| window.draw(cx));
        cx.update(|window, cx| {
            let view = view.read(cx);
            let row = view
                .panel
                .rows
                .iter()
                .find(|r| r.id == "folderSize")
                .unwrap();
            let segment = view.fits(row, view.panel.pane.0, window);
            let room = view.room(row, segment, view.panel.pane.0, window);
            assert!(!room.stacked, "en {width} text 14 must stay unstacked");
        });
        cx.update(|window, _| window.remove_window());
    }
}

#[test]
fn persian_display_page_formats_effective_size_and_scale_with_persian_digits() {
    let fa = crate::row::fit_tests::catalog("fa");
    let en = super::tests::english();
    let data = Json::Null;
    let mut state = State::new(&data);
    state.base_size = 14;
    state.monitor_scale = 1.0;
    state.hyprland_session = true;
    state.hypr_animations = true;
    state.preset = "default";
    let rows = display_rows(&state);
    let effective = rows.iter().find(|r| r.id == "textEffective").unwrap();
    assert_eq!(
        effective.value.resolve(&fa),
        "\u{2068}\u{06f1}\u{06f4}\u{2069} \u{067e}\u{06cc}\u{06a9}\u{0633}\u{0644}"
    );
    assert_eq!(effective.value.resolve(&en), "14 px");

    assert_eq!(scale_label(1.0).resolve(&fa), "\u{06f1}x");
    assert_eq!(
        scale_label(1.25).resolve(&fa),
        "\u{06f1}\u{066b}\u{06f2}\u{06f5}x"
    );
    assert_eq!(scale_label(1.0).resolve(&en), "1x");
    assert_eq!(scale_label(1.25).resolve(&en), "1.25x");
}

#[test]
fn all_catalogs_keep_jump_match_labels_distinct_from_tab_navigation() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .unwrap();
    let mut count = 0usize;
    let mut saw_tamil = false;
    for entry in std::fs::read_dir(root.join("i18n")).unwrap() {
        let dir = entry.unwrap().path();
        let file = dir.join("flea.json");
        if !file.is_file() {
            continue;
        }
        let code = dir.file_name().unwrap().to_str().unwrap();
        let doc = flea::jsondoc::parse(&std::fs::read_to_string(&file).unwrap()).unwrap();
        let get = |key: &str| {
            doc.get(key)
                .and_then(Json::as_str)
                .filter(|value| !value.is_empty())
                .unwrap_or_else(|| panic!("{code}: missing {key}"))
        };
        let next_jump = get("keys.action.nextJumpMatch");
        let prev_jump = get("keys.action.prevJumpMatch");
        let tab_next = get("keys.action.tabNext");
        let tab_prev = get("keys.action.tabPrevious");
        assert_ne!(
            next_jump, tab_next,
            "{code}: keys.action.nextJumpMatch duplicates keys.action.tabNext ({next_jump:?})"
        );
        assert_ne!(
            prev_jump, tab_prev,
            "{code}: keys.action.prevJumpMatch duplicates keys.action.tabPrevious ({prev_jump:?})"
        );
        assert_ne!(
            next_jump, prev_jump,
            "{code}: keys.action.nextJumpMatch duplicates keys.action.prevJumpMatch"
        );
        if code == "ta" {
            saw_tamil = true;
        }
        count += 1;
    }
    assert_eq!(count, 50, "checked all 50 i18n catalogs");
    assert!(saw_tamil, "checked Tamil catalog");
}

#[test]
fn narrow_settings_560_text20_pseudo_keeps_close_button_unclipped_in_dark_and_light() {
    let fixture = flea::jsondoc::parse(include_str!(
        "../../../../../tests/fixtures/theme-palettes.json"
    ))
    .unwrap();
    let palettes = fixture.get("palettes").unwrap();
    let mut app = bench::real_cx();
    app.update(|cx| {
        cx.text_system()
            .add_fonts(vec![Cow::Borrowed(
                include_bytes!("../../../tests/fonts/JetBrainsMono-Regular.ttf").as_slice(),
            )])
            .unwrap();
    });
    for theme_name in ["tokyo-night", "catppuccin-latte"] {
        let theme =
            crate::palette::Theme::from_text(palettes.get(theme_name).unwrap().as_str().unwrap());
        app.update(|cx| cx.set_global(theme));
        let mut panel = Panel::new(
            Box::new(MemoryStore::new(Json::Null)),
            Facts::default(),
            catalog("pseudo"),
        );
        panel.show_section("view");
        let (view, mut cx) = app.add_window_view(|window, cx| {
            window.activate_window();
            let mut view = SettingsView::new(panel, cx);
            view.typeface = bench::bench_typeface().at_base(20);
            view
        });
        cx.simulate_resize(size(px(560.), px(740.)));
        cx.update(|window, cx| window.draw(cx));
        view.read_with(&cx, |view, _| {
            let card = view.probe.bounds("card").expect("settings card bounds");
            let close = view.probe.bounds("close").expect("close bounds");
            let close_clipped = view.probe.clipped("close").expect("close clipped bounds");
            let search = view.probe.bounds("search-toggle").expect("search bounds");
            let title = view.probe.bounds("title").expect("title bounds");
            let min = px(crate::controls::HIT_MIN);
            assert_eq!(
                close_clipped, close,
                "{theme_name}: close button clipped ({close_clipped:?} vs {close:?})"
            );
            assert!(
                close_clipped.size.width >= min && close_clipped.size.height >= min,
                "{theme_name}: close target below HIT_MIN: {close_clipped:?}"
            );
            assert!(
                card.left() <= close.left()
                    && close.right() <= card.right()
                    && card.top() <= close.top()
                    && close.bottom() <= card.bottom(),
                "{theme_name}: close {close:?} escapes card {card:?}"
            );
            assert!(
                !close.intersects(&search)
                    && !title.intersects(&search)
                    && !title.intersects(&close),
                "{theme_name}: header controls overlap (title={title:?}, search={search:?}, close={close:?})"
            );
        });
        cx.update(|window, _| window.remove_window());
    }
}

#[test]
fn narrow_settings_560_text20_keeps_long_start_folder_single_line_and_label_visible() {
    let long_path = format!("/{}end", "abcdefghi/".repeat(60));
    assert_eq!(long_path.len(), 604);
    let settings = flea::jsondoc::parse(&format!(
        r#"{{"startIn":"folder","startFolder":"{long_path}"}}"#
    ))
    .unwrap();
    let mut app = bench::real_cx();
    app.update(|cx| {
        cx.text_system()
            .add_fonts(vec![Cow::Borrowed(
                include_bytes!("../../../tests/fonts/JetBrainsMono-Regular.ttf").as_slice(),
            )])
            .unwrap();
    });
    let mut panel = Panel::new(
        Box::new(MemoryStore::new(settings)),
        Facts::default(),
        super::tests::english(),
    );
    panel.show_section("view");
    panel.side = super::panel::Side::Pane;
    panel.cursor = panel
        .rows
        .iter()
        .position(|r| r.id == "startIn")
        .expect("startIn row");
    let (view, mut cx) = app.add_window_view(|window, cx| {
        window.activate_window();
        let mut view = SettingsView::new(panel, cx);
        view.typeface = bench::bench_typeface().at_base(20);
        window.focus(&view.focus, cx);
        view
    });
    cx.simulate_resize(size(px(560.), px(740.)));
    cx.update(|window, cx| window.draw(cx));

    // Columns summary still stacks cleanly while arbitrary startFolder path stays single-line elided.
    cx.update(|window, cx| {
        let view = view.read(cx);
        let cols_row = view
            .panel
            .rows
            .iter()
            .find(|r| r.id == "columns")
            .expect("columns row");
        let cols_room = view.room(cols_row, false, view.panel.pane.0, window);
        assert!(
            cols_room.stacked,
            "narrow Columns list summary must keep stacking"
        );

        let sf_idx = view
            .panel
            .rows
            .iter()
            .position(|r| r.id == "startFolder")
            .expect("startFolder row");
        let sf_row = &view.panel.rows[sf_idx];
        let sf_room = view.room(sf_row, false, view.panel.pane.0, window);
        assert!(
            !sf_room.stacked,
            "startFolder Text::Data path must stay single-line elided, not stacked"
        );
        let heights = view.panel.heights();
        let max_row_h = view
            .panel
            .scale
            .control_row(flea::ui_logic_settings_pages::rows::Kind::Action)
            + view.panel.scale.line(super::geometry::WRAP_LINE)
            + 2.;
        assert!(
            heights[sf_idx] <= max_row_h,
            "startFolder row height exploded to {}px (max {max_row_h}px)",
            heights[sf_idx]
        );
    });

    // Keyboard Down from Start in reveals Chosen folder with its label fully inside pane-clip.
    cx.simulate_keystrokes("down");
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx));
    let label_bounds = cx
        .debug_bounds("settings-label-startFolder")
        .expect("Chosen folder label bounds");
    view.read_with(&cx, |view, _| {
        assert_eq!(view.panel.rows[view.panel.cursor].id, "startFolder");
        let clip = view.probe.bounds("pane-clip").expect("pane-clip bounds");
        assert!(
            label_bounds.top() >= clip.top() - px(0.5)
                && label_bounds.bottom() <= clip.bottom() + px(0.5),
            "Chosen folder label {label_bounds:?} scrolled outside pane-clip {clip:?}"
        );
    });
    cx.update(|window, _| window.remove_window());
}
