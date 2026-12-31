//! The drive switch's label and every note under it, whole in all 50 catalogs at text sizes 12 and 14.
use super::*;
use crate::g2::settings_pages::{
    geometry as g,
    panel::Panel,
    seams::{Facts, MemoryStore},
    view::SettingsView,
};

const NOTES: [&str; 6] = [
    "settings.default.udiskie_off",
    "settings.default.udiskie_on",
    "settings.default.udiskie_absent",
    "settings.default.udiskie_owned",
    "settings.default.udiskie_working",
    "settings.default.udiskie_restart",
];

#[test]
fn i18n_fit_drive_switch_notes_are_never_cut_at_text_12_and_14() {
    let platform = gpui_platform::current_platform(true).text_system();
    let mut app = gpui::TestAppContext::builder()
        .with_seed(0)
        .with_text_system(platform)
        .build();
    app.update(|cx| {
        cx.text_system()
            .add_fonts(vec![std::borrow::Cow::Borrowed(
                include_bytes!("../../../tests/fonts/JetBrainsMono-Regular.ttf").as_slice(),
            )])
            .unwrap()
    });
    let roster = flea::jsondoc::parse(include_str!(
        "../../../../../src/i18n/fixtures/locales.json"
    ))
    .unwrap();
    let mut checked = 0;
    let mut failures = Vec::new();
    for (code, _) in roster.as_object().unwrap() {
        for size in [12, 14] {
            let panel = Panel::new(
                Box::new(MemoryStore::new(flea::jsondoc::Json::Null)),
                Facts::default(),
                crate::row::fit_tests::catalog(code),
            );
            let (view, mut cx) = app.add_window_view(|_, cx| {
                let mut view = SettingsView::new(panel, cx);
                view.typeface = view.typeface.at_base(size);
                view.typeface.font = gpui::font("JetBrains Mono");
                view.panel.set_scale(g::Scale::at(&view.typeface));
                view
            });
            cx.simulate_resize(gpui::size(gpui::px(1100.), gpui::px(700.)));
            cx.update(|window, cx| {
                let view = view.read(cx);
                let pane = g::pane_size(g::CARD_W, 684., view.panel.scale).0;
                for key in NOTES {
                    let drive = Udiskie {
                        note: Some((Text::Key(key), Role::None)),
                        ..Udiskie::default()
                    };
                    let rows = drive.rows();
                    let label = rows[0].label.resolve(&view.panel.catalog);
                    let room = view.room(&rows[0], false, pane, window).label;
                    if view.label_lines(&rows[0], None, pane, window) == 1
                        && view.shaped(label.clone(), view.typeface.body, window) > room
                    {
                        failures.push(format!("{code} {size}: {label:?} elides in {room}px"));
                    }
                    let room = view.hint_room(&rows[1], pane);
                    for unit in view.hint_units(&rows[1], pane, window) {
                        let wide = view.unit_width(unit.trim_end(), window);
                        if wide > room {
                            failures.push(format!("{code} {size} {key}: {unit:?} {wide}>{room}px"));
                        }
                    }
                    let lines = view.measure([(&rows[1], None)], pane, window)[0];
                    if rows[1].elide_right || lines > 3 {
                        failures.push(format!("{code} {size} {key}: {lines} lines"));
                    }
                    checked += 1;
                }
            });
        }
    }
    assert_eq!(checked, 50 * 2 * NOTES.len());
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn narrow_560_text20_about_uninstalled_note_wraps_without_elision_in_dark_and_light() {
    use crate::{list::bench, window::window_controls::tests::drive::catalog};
    use gpui::{px, size};

    let fixture = flea::jsondoc::parse(include_str!(
        "../../../../../tests/fixtures/theme-palettes.json"
    ))
    .unwrap();
    let palettes = fixture.get("palettes").unwrap();
    let mut app = bench::real_cx();
    app.update(|cx| {
        cx.text_system()
            .add_fonts(vec![std::borrow::Cow::Borrowed(
                include_bytes!("../../../tests/fonts/JetBrainsMono-Regular.ttf").as_slice(),
            )])
            .unwrap();
    });
    for theme_name in ["tokyo-night", "catppuccin-latte"] {
        let theme =
            crate::palette::Theme::from_text(palettes.get(theme_name).unwrap().as_str().unwrap());
        app.update(|cx| cx.set_global(theme));
        for locale in ["en", "pseudo"] {
            let cat = if locale == "pseudo" {
                catalog("pseudo")
            } else {
                crate::row::fit_tests::catalog("en")
            };
            let claim = Claim {
                probed: true,
                packaged: false,
                ..Claim::default()
            };
            let mut panel = Panel::new(
                Box::new(MemoryStore::new(flea::jsondoc::Json::Null)),
                Facts::default(),
                cat,
            );
            panel.make_default = claim.rows();
            panel.show_section("about");
            let (view, mut cx) = app.add_window_view(|window, cx| {
                window.activate_window();
                let mut view = SettingsView::new(panel, cx);
                view.typeface = bench::bench_typeface().at_base(20);
                view
            });
            cx.simulate_resize(size(px(560.), px(720.)));
            cx.update(|window, cx| window.draw(cx));
            cx.update(|window, cx| {
                let view = view.read(cx);
                let idx = view
                    .panel
                    .rows
                    .iter()
                    .position(|r| r.label == Text::Key("settings.default.uninstalled"))
                    .expect("uninstalled note present on About");
                let row = &view.panel.rows[idx];
                assert!(
                    !row.elide_right,
                    "{theme_name} {locale}: About uninstalled note must wrap instead of eliding"
                );
                let pane = view.panel.pane.0;
                let lines = view.measure([(row, None)], pane, window)[0];
                assert!(
                    lines >= 2,
                    "{theme_name} {locale}: narrow 560 text-20 note should wrap across lines, got {lines}"
                );
                let heights = view.panel.heights();
                let single_line = g::row_height(row, false, 1, view.panel.scale);
                assert!(
                    heights[idx] > single_line,
                    "{theme_name} {locale}: row height {} must grow past single-line {single_line}",
                    heights[idx]
                );
                let room = view.hint_room(row, pane);
                for unit in view.hint_units(row, pane, window) {
                    let wide = view.unit_width(unit.trim_end(), window);
                    assert!(
                        wide <= room,
                        "{theme_name} {locale}: hint unit {unit:?} ({wide}px) overflows room {room}px"
                    );
                }
            });
            cx.update(|window, _| window.remove_window());
        }
    }
}
