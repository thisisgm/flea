//! Settings > Preview "Open expanded" (#517): keys, click, search and every catalog fit.
use super::{geometry as g, tests::panel, Facts, MemoryStore, Panel, SettingsView};
use crate::{list::bench, palette::Theme};
use flea::jsondoc::Json;
use gpui::{px, size, Modifiers, VisualTestContext};

const ROW: &str = "preview.quickLookExpanded";

fn preview_panel(doc: &str) -> Panel {
    let mut panel = panel(doc);
    panel.show_section("preview");
    panel
}

fn at(panel: &Panel) -> usize {
    panel.rows.iter().position(|row| row.id == ROW).unwrap()
}

fn stored(panel: &Panel) -> bool {
    panel
        .document()
        .get("preview")
        .and_then(|preview| preview.get("quickLookExpanded"))
        .and_then(Json::as_bool)
        == Some(true)
}

#[test]
fn the_keyboard_toggles_open_expanded_and_keeps_other_preview_settings() {
    let mut panel = preview_panel(r#"{"preview":{"column":false,"wrap":true}}"#);
    panel.cursor = at(&panel);
    assert!(!stored(&panel));
    assert!(!panel.rows[at(&panel)].on);
    panel.key("space", " ", false);
    assert!(stored(&panel));
    assert!(panel.rows[at(&panel)].on);
    let preview = panel.document().get("preview").unwrap();
    assert_eq!(preview.get("column").and_then(Json::as_bool), Some(false));
    assert_eq!(preview.get("wrap").and_then(Json::as_bool), Some(true));
    panel.key("enter", "", false);
    assert!(!stored(&panel));
    assert!(!panel.rows[at(&panel)].on);
}

#[test]
fn a_click_and_search_find_and_toggle_open_expanded() {
    let mut app = bench::real_cx();
    app.update(|cx| cx.set_global(Theme::default()));
    let (view, mut cx) = app.add_window_view(|window, cx| {
        window.activate_window();
        let view = SettingsView::new(preview_panel("{}"), cx);
        window.focus(&view.focus, cx);
        view
    });
    cx.simulate_resize(size(px(1280.), px(800.)));
    let draw = |cx: &mut VisualTestContext| cx.update(|window, cx| window.draw(cx));
    cx.simulate_keystrokes("/ q u i c k space l o o k");
    draw(&mut cx);
    let target = view.read_with(&cx, |view, _| {
        assert_eq!(view.panel.query.as_deref(), Some("quick look"));
        view.probe
            .bounds(&format!("row:{ROW}"))
            .expect("search draws the Quick Look > Open expanded row")
            .center()
    });
    cx.simulate_click(target, Modifiers::none());
    draw(&mut cx);
    view.read_with(&cx, |view, _| assert!(stored(&view.panel)));
    cx.simulate_click(target, Modifiers::none());
    draw(&mut cx);
    view.read_with(&cx, |view, _| assert!(!stored(&view.panel)));
}

#[test]
fn every_catalog_draws_the_quick_look_row_whole_at_text_12_and_14() {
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
        let mut panel = Panel::new(store, Facts::default(), catalog);
        panel.show_section("preview");
        let (view, mut cx) = app.add_window_view(|_, cx| SettingsView::new(panel, cx));
        for body in [12, 14] {
            view.update(&mut cx, |view, _| {
                view.typeface = view.typeface.clone().at_base(body)
            });
            cx.simulate_resize(size(px(1100.), px(700.)));
            cx.update(|window, cx| {
                let view = view.read(cx);
                let pane = g::pane_size(g::CARD_W, 684., view.panel.scale).0;
                let row = view.panel.rows[at(&view.panel)].clone();
                let room = view.room(&row, false, pane, window);
                let label = row.label.resolve(&view.panel.catalog);
                let wide = view.shaped(label.clone(), view.typeface.body, window);
                checked += 1;
                if view.label_lines(&row, None, pane, window) == 1 && wide > room.label {
                    failures.push(format!("{code} at {body}: {label:?} elides"));
                }
            });
        }
    }
    assert_eq!(checked, 50 * 2);
    assert!(
        failures.is_empty(),
        "{}",
        failures.join(
            "
"
        )
    );
}
