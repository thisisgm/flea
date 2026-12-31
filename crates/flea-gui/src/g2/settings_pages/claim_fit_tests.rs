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

fn open_about_view(
    app: &mut gpui::TestAppContext,
    theme_name: &str,
    locale: &str,
    base: u32,
    w: f32,
    h: f32,
    uninstalled: bool,
) -> (gpui::Entity<SettingsView>, gpui::VisualTestContext) {
    use crate::{list::bench, window::window_controls::tests::drive::catalog};
    use gpui::{px, size};

    let fixture = flea::jsondoc::parse(include_str!(
        "../../../../../tests/fixtures/theme-palettes.json"
    ))
    .unwrap();
    let theme = crate::palette::Theme::from_text(
        fixture
            .get("palettes")
            .unwrap()
            .get(theme_name)
            .unwrap()
            .as_str()
            .unwrap(),
    );
    app.update(|cx| cx.set_global(theme));
    let cat = if locale == "pseudo" {
        catalog("pseudo")
    } else {
        crate::row::fit_tests::catalog(locale)
    };
    let mut panel = Panel::new(
        Box::new(MemoryStore::new(flea::jsondoc::Json::Null)),
        Facts::default(),
        cat,
    );
    if uninstalled {
        panel.make_default = Claim {
            probed: true,
            packaged: false,
            ..Claim::default()
        }
        .rows();
    }
    panel.show_section("about");
    let (view, mut cx) = app.add_window_view(|window, cx| {
        window.activate_window();
        let mut view = SettingsView::new(panel, cx);
        view.typeface = bench::bench_typeface().at_base(base);
        view
    });
    cx.simulate_resize(size(px(w), px(h)));
    cx.update(|window, cx| window.draw(cx));
    (view, cx)
}

fn app_with_mono() -> gpui::TestAppContext {
    let app = crate::list::bench::real_cx();
    app.update(|cx| {
        cx.text_system()
            .add_fonts(vec![std::borrow::Cow::Borrowed(
                include_bytes!("../../../tests/fonts/JetBrainsMono-Regular.ttf").as_slice(),
            )])
            .unwrap();
    });
    app
}

#[test]
fn narrow_560_text20_about_uninstalled_note_wraps_without_elision_in_dark_and_light() {
    let mut app = app_with_mono();
    for theme_name in ["tokyo-night", "catppuccin-latte"] {
        for locale in ["en", "pseudo"] {
            let (view, mut cx) =
                open_about_view(&mut app, theme_name, locale, 20, 560., 720., true);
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
                    "{theme_name} {locale}: narrow 560 text-20 note should wrap, got {lines}"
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
                        "{theme_name} {locale}: hint unit {unit:?} ({wide}px) overflows {room}px"
                    );
                }
            });
            cx.update(|window, _| window.remove_window());
        }
    }
}

#[test]
fn narrow_560_text20_about_stacks_not_reported_wraps_headings_and_keeps_action_names_and_shortcut()
{
    use flea::ui_logic_settings_pages::rows::Kind;

    let mut app = app_with_mono();
    for theme_name in ["tokyo-night", "catppuccin-latte"] {
        for locale in ["en", "pseudo"] {
            let (view, mut cx) =
                open_about_view(&mut app, theme_name, locale, 20, 560., 720., true);
            cx.update(|window, cx| {
                let view = view.read(cx);
                let pane_w = view.panel.pane.0;
                let heights = view.panel.heights();

                let fm_idx = view
                    .panel
                    .rows
                    .iter()
                    .position(|r| r.label == Text::Key("settings.about.file_manager"))
                    .expect("File manager row");
                let fm = &view.panel.rows[fm_idx];
                assert!(
                    !fm.elide_head,
                    "{theme_name} {locale}: Not reported must not elide_head"
                );
                let fm_room = view.room(fm, false, pane_w, window);
                assert!(
                    fm_room.stacked,
                    "{theme_name} {locale}: Not reported should stack"
                );
                let fm_val = fm.value.resolve(&view.panel.catalog);
                let fm_lines = view.body_lines(&fm_val, fm_room.value, window);
                assert!(
                    fm_lines >= 1 && heights[fm_idx] > view.panel.scale.control_row(Kind::Fact),
                    "{theme_name} {locale}: File manager row height must cover stacked value"
                );

                let group_idx = view
                    .panel
                    .rows
                    .iter()
                    .position(|r| r.label == Text::Key("settings.about.group_this_computer"))
                    .expect("This computer group");
                let group_row = &view.panel.rows[group_idx];
                if locale == "pseudo" {
                    let single_h = g::row_height(group_row, false, 1, view.panel.scale);
                    assert!(
                        heights[group_idx] > single_h,
                        "{theme_name}: heading height must grow"
                    );
                }

                for id in ["makeDefault", "unlockEncryptedDrives", "keyboardSheet"] {
                    let idx = view
                        .panel
                        .rows
                        .iter()
                        .position(|r| r.id == id)
                        .unwrap_or_else(|| panic!("missing About row {id}"));
                    let row = &view.panel.rows[idx];
                    let room = view.room(row, false, pane_w, window);
                    let (lines, elided) = view.label_layout(row, None, room.label, window);
                    assert!(
                        elided.is_none(),
                        "{theme_name} {locale} {id}: label elided ({elided:?})"
                    );
                    assert_eq!(
                        heights[idx],
                        g::row_height(row, false, lines, view.panel.scale)
                    );
                    if id == "keyboardSheet" {
                        let q_w = view.shaped("?".to_owned(), view.typeface.body, window);
                        assert!(!room.stacked && room.value >= q_w);
                    }
                }
            });
            cx.update(|window, _| window.remove_window());
        }
    }
}

#[test]
fn narrow_560_text20_about_check_automatically_wraps_schedule_caption_and_keeps_wide_inline() {
    use flea::ui_logic_settings_pages::rows::Kind;
    use gpui::px;

    let mut app = app_with_mono();
    for locale in ["en", "pseudo"] {
        let (view, mut cx) =
            open_about_view(&mut app, "tokyo-night", locale, 20, 560., 720., false);
        let label_box = cx
            .debug_bounds("settings-label-updates.autoCheck")
            .expect("Check automatically label bounds");
        let cap_box = cx
            .debug_bounds("settings-caption-updates.autoCheck")
            .expect("Check automatically caption bounds");
        cx.update(|window, cx| {
            let view = view.read(cx);
            let idx = view
                .panel
                .rows
                .iter()
                .position(|r| r.id == "updates.autoCheck")
                .expect("Check automatically row");
            let row = &view.panel.rows[idx];
            let pane_w = view.panel.pane.0;
            let room = view.room(row, false, pane_w, window);
            assert!(
                room.stacked_caption && !room.stacked,
                "{locale}: narrow Check automatically caption must stack under label ({room:?})"
            );
            let cap_text = row.caption.resolve(&view.panel.catalog);
            assert!(
                cap_text.contains("when About opens") && cap_text.contains("every 6 h"),
                "{locale}: caption must preserve both triggers ({cap_text:?})"
            );
            let label_lines = view.label_lines_in(row, None, room.label, window);
            let cap_lines = view.caption_lines(&cap_text, room.caption, window);
            let heights = view.panel.heights();
            assert_eq!(
                heights[idx],
                g::row_height(row, false, label_lines + cap_lines, view.panel.scale),
                "{locale}: row height must count wrapped caption lines"
            );
            let row_box = view.probe.bounds("row:updates.autoCheck").expect("row box");
            let min_cap_h = px(cap_lines as f32 * view.panel.scale.line(g::WRAP_LINE)) - px(1.);
            assert!(
                cap_box.top() >= label_box.bottom() - px(0.5)
                    && (cap_box.left() - label_box.left()).abs() <= px(0.5)
                    && cap_box.bottom() <= row_box.bottom() + px(0.5)
                    && cap_box.size.height >= min_cap_h,
                "{locale}: wrapped caption {cap_box:?} vs label {label_box:?} in {row_box:?}"
            );
            let top: f32 = heights.iter().take(idx).sum();
            let revealed = g::reveal(
                &view.panel.rows,
                &heights,
                idx,
                0.,
                view.panel.pane.1,
                view.panel.scale,
            );
            assert!(
                top >= revealed && top + heights[idx] <= revealed + view.panel.pane.1 + 0.5,
                "{locale}: keyboard reveal {revealed} clips Check automatically [{top}..{}]",
                top + heights[idx]
            );
        });
        cx.update(|window, _| window.remove_window());
    }

    let (view, mut cx) = open_about_view(&mut app, "tokyo-night", "en", 14, 1280., 800., false);
    cx.update(|window, cx| {
        let view = view.read(cx);
        let idx = view
            .panel
            .rows
            .iter()
            .position(|r| r.id == "updates.autoCheck")
            .expect("Check automatically row");
        let row = &view.panel.rows[idx];
        let room = view.room(row, false, view.panel.pane.0, window);
        assert!(
            !room.stacked_caption,
            "wide 1280/14 caption must stay inline"
        );
        assert_eq!(
            view.panel.heights()[idx],
            view.panel.scale.control_row(Kind::Check)
        );
    });
    cx.update(|window, _| window.remove_window());
}
