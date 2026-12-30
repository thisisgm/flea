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
