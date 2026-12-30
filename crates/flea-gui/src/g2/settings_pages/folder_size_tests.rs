//! Settings > View "Folder size" (#533): keyboard, clicks, search and 50-locale layout fit.
use super::{geometry as g, tests::panel, Facts, MemoryStore, Panel, SettingsView};
use crate::{list::bench, palette::Theme};
use flea::{jsondoc::Json, ui_logic_settings_pages::FolderSize};
use gpui::{px, size, Modifiers, VisualTestContext};

const ROW: &str = "folderSize";

fn at(panel: &Panel) -> usize {
    panel.rows.iter().position(|row| row.id == ROW).unwrap()
}

fn stored(panel: &Panel) -> FolderSize {
    FolderSize::from_settings(panel.document())
}

#[test]
fn keyboard_reaches_and_saves_both_folder_size_modes() {
    let mut panel = panel(r#"{"density":"normal"}"#);
    panel.cursor = at(&panel);
    assert_eq!(stored(&panel), FolderSize::Size);
    for (key, mode) in [
        ("right", FolderSize::Items),
        ("right", FolderSize::Size),
        ("left", FolderSize::Items),
        ("enter", FolderSize::Size),
    ] {
        panel.key(key, "", false);
        assert_eq!(stored(&panel), mode);
        assert_eq!(panel.rows[at(&panel)].selected, mode.as_str());
        assert_eq!(
            panel.document().get("density").and_then(Json::as_str),
            Some("normal"),
            "the row writes its own key alone"
        );
    }
}

#[test]
fn clicking_folder_size_options_saves_both_modes_and_search_finds_the_row() {
    let mut app = bench::real_cx();
    app.update(|cx| cx.set_global(Theme::default()));
    let (view, mut cx) = app.add_window_view(|window, cx| {
        window.activate_window();
        let view = SettingsView::new(panel("{}"), cx);
        window.focus(&view.focus, cx);
        view
    });
    cx.simulate_resize(size(px(1280.), px(800.)));
    let draw = |cx: &mut VisualTestContext| cx.update(|window, cx| window.draw(cx));
    cx.simulate_keystrokes("/ f o l d e r space s i z e");
    draw(&mut cx);
    for (index, mode) in [(1, FolderSize::Items), (0, FolderSize::Size)] {
        let option = view.read_with(&cx, |view, _| {
            assert_eq!(view.panel.query.as_deref(), Some("folder size"));
            view.probe
                .bounds(&format!("choice:{ROW}:{index}"))
                .expect("search draws the row with both options")
                .center()
        });
        cx.simulate_click(option, Modifiers::none());
        draw(&mut cx);
        view.read_with(&cx, |view, _| assert_eq!(stored(&view.panel), mode));
    }
}

#[test]
fn every_catalog_draws_folder_size_whole_at_text_12_and_14() {
    let roster = flea::jsondoc::parse(include_str!(
        "../../../../../src/i18n/fixtures/locales.json"
    ))
    .unwrap();
    let mut app = bench::real_cx();
    let mut failures = Vec::new();
    let mut checked = 0;
    for (code, _) in roster.as_object().unwrap() {
        let catalog = crate::row::fit_tests::catalog(code);
        let store = Box::new(MemoryStore::new(Json::Null));
        let panel = Panel::new(store, Facts::default(), catalog);
        let (view, mut cx) = app.add_window_view(|_, cx| SettingsView::new(panel, cx));
        for body in [12, 14] {
            view.update(&mut cx, |view, _| {
                view.typeface = view.typeface.clone().at_base(body)
            });
            cx.simulate_resize(size(px(1100.), px(700.)));
            cx.update(|window, cx| {
                let view = view.read(cx);
                let pane = g::pane_size(g::CARD_W, 684., view.panel.scale).0;
                let mut row = view.panel.rows[at(&view.panel)].clone();
                for index in 0..2 {
                    row.selected = row.values[index].clone();
                    row.value = row.labels[index].clone();
                    let segments = view.fits(&row, pane, window);
                    let room = view.room(&row, segments, pane, window);
                    let label = row.label.resolve(&view.panel.catalog);
                    let value = row.value.resolve(&view.panel.catalog);
                    let wide = |text: &str| view.shaped(text.into(), view.typeface.body, window);
                    checked += 1;
                    if view.label_lines(&row, None, pane, window) == 1 && wide(&label) > room.label
                    {
                        failures.push(format!("{code} at {body}: {label:?} elides"));
                    }
                    if !segments && wide(&value) > room.value {
                        failures.push(format!("{code} at {body}: {value:?} elides"));
                    }
                }
            });
        }
    }
    assert_eq!(checked, 50 * 2 * 2);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
