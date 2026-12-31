//! Localized Settings section labels stay inside their rows at every width.
use super::{geometry::PAD_X, view::SettingsView};
use flea::ui_logic_settings_pages::pages::SECTIONS;
use std::path::PathBuf;

fn settings_in(language: &str) -> super::panel::Panel {
    let store = super::seams::MemoryStore::new(flea::jsondoc::parse("{}").expect("fixture parses"));
    super::panel::Panel::new(
        Box::new(store),
        super::seams::Facts::default(),
        crate::row::fit_tests::catalog(language),
    )
}

fn languages() -> Vec<String> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../i18n");
    let mut found: Vec<String> = std::fs::read_dir(root)
        .expect("the catalogs")
        .filter_map(|entry| {
            let entry = entry.ok()?;
            entry
                .path()
                .join("flea.json")
                .is_file()
                .then(|| entry.file_name().to_string_lossy().into_owned())
        })
        .collect();
    found.sort();
    found
}

#[test]
fn every_rail_label_stays_inside_its_row_in_every_language() {
    // The platform's own shaper and fonts, so a Tamil label measures as it draws.
    let platform = gpui_platform::current_platform(true).text_system();
    let mut app = gpui::TestAppContext::builder()
        .with_seed(0)
        .with_text_system(platform)
        .build();
    let cx = &mut app;
    let languages = languages();
    assert!(languages.iter().any(|language| language == "ta"));
    for language in &languages {
        let (view, mut cx) =
            cx.add_window_view(|_, cx| SettingsView::new(settings_in(language), cx));
        cx.simulate_resize(gpui::size(gpui::px(1100.), gpui::px(700.)));
        cx.update(|window, cx| window.draw(cx));
        for section in SECTIONS {
            let id = section.id;
            let row = view
                .read_with(&cx, |view, _| view.probe.bounds(&format!("rail:{id}")))
                .unwrap_or_else(|| panic!("{language}: the {id} rail row is drawn"));
            let selector: &'static str =
                Box::leak(format!("settings-rail-label-{id}").into_boxed_str());
            let label = cx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("{language}: the {id} rail label is drawn"));
            let inside = f32::from(row.right()) - PAD_X + 0.5;
            assert!(
                f32::from(label.right()) <= inside,
                "{language}: the {id} label ends at {:?}, past the row's padding at {inside}",
                label.right()
            );
        }
    }
}

#[test]
fn focused_preview_section_wraps_without_displacing_the_next_hit_target() {
    let platform = gpui_platform::current_platform(true).text_system();
    let mut app = gpui::TestAppContext::builder()
        .with_seed(0)
        .with_text_system(platform)
        .build();
    let (view, mut cx) = app.add_window_view(|window, cx| {
        let view = SettingsView::new(settings_in("uk"), cx);
        window.focus(&view.focus, cx);
        view
    });
    cx.simulate_resize(gpui::size(gpui::px(900.), gpui::px(730.)));
    cx.update(|window, cx| window.draw(cx));
    let next = view.read_with(&cx, |view, _| view.probe.bounds("rail:keys").unwrap());
    cx.simulate_keystrokes("tab j j j");
    cx.update(|window, cx| window.draw(cx));
    let label = cx.debug_bounds("settings-rail-label-preview").unwrap();
    view.read_with(&cx, |view, _| {
        assert_eq!(view.panel.section, "preview");
        assert_eq!(view.panel.side, super::Side::Rail);
        let row = view.probe.bounds("rail:preview").unwrap();
        assert!(label.size.height > gpui::px(view.panel.scale.rail_row));
        assert!(label.origin.y >= row.origin.y && label.bottom() <= row.bottom());
        assert_eq!(view.probe.bounds("rail:keys").unwrap(), next);
        assert!(row.bottom() <= next.origin.y);
    });
}

#[test]
fn tamil_plugins_rail_label_fits_on_one_line_without_orphan_wrap() {
    let platform = gpui_platform::current_platform(true).text_system();
    let mut app = gpui::TestAppContext::builder()
        .with_seed(0)
        .with_text_system(platform)
        .build();
    let (view, mut cx) = app.add_window_view(|_, cx| SettingsView::new(settings_in("ta"), cx));
    cx.simulate_resize(gpui::size(gpui::px(1120.), gpui::px(720.)));
    cx.update(|window, cx| window.draw(cx));
    let label = cx
        .debug_bounds("settings-rail-label-plugins")
        .expect("Tamil plugins rail label bounds");
    view.read_with(&cx, |view, _| {
        let row = view
            .probe
            .bounds("rail:plugins")
            .expect("Tamil plugins rail row bounds");
        let single_row = gpui::px(view.panel.scale.rail_row);
        assert!(
            (row.size.height - single_row).abs() <= gpui::px(0.5),
            "Tamil plugins rail row wrapped past one line: row={row:?}, rail_row={single_row:?}, label={label:?}"
        );
        assert!(
            label.size.height <= single_row,
            "Tamil plugins rail label wrapped onto multiple lines: {label:?}"
        );
    });
}
