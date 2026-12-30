use super::{opened, query};
use crate::g2::settings_pages::{scroll_tests::draw, SheetView};
use flea::{
    i18n::{I18n, Paths},
    keys::display::KeycapSnapshot,
};
use gpui::{px, size, Entity, Modifiers, TestAppContext, VisualTestContext};
use std::{fs, sync::Arc};

fn assert_search_caret(view: &Entity<SheetView>, cx: &mut VisualTestContext) {
    draw(cx);
    cx.update(|window, cx| {
        let view = view.read(cx);
        assert!(view.sheet.ranked.is_empty());
        assert!(view.focus.is_focused(window));
        assert!(!view.results_focus.is_focused(window));
        let scale = window.scale_factor();
        let card = view.probe.bounds("card").expect("card drawn").scale(scale);
        let body = view.probe.bounds("body").expect("body drawn").scale(scale);
        assert!(
            window.painted_quads().iter().any(|quad| {
                quad.bounds.size == size(px(1.), px(16.)).scale(scale)
                    && card.contains(&quad.bounds.center())
                    && quad.bounds.bottom() <= body.top()
            }),
            "the search caret is painted above the results"
        );
    });
}

#[gpui::test]
fn keymap_sheet_recovers_search_focus_when_the_last_result_disappears(cx: &mut TestAppContext) {
    let (shell, mut cx, _) = opened(cx);
    let view = shell.read_with(&cx, |shell, _| {
        shell.settings.sheet.clone().expect("sheet opened")
    });
    let path = "/r9uniquematch.txt";
    view.update(&mut cx, |view, cx| {
        let mut sources = view.sheet.sources.clone();
        sources.recent.push(path.into());
        view.set_sources(sources, cx);
    });
    query(&shell, &mut cx, "r9uniquematch");
    draw(&mut cx);
    cx.simulate_keystrokes("tab");
    draw(&mut cx);
    cx.update(|window, cx| {
        let view = view.read(cx);
        assert_eq!(view.sheet.ranked.len(), 1);
        assert_eq!(view.sheet.ranked[0].path, path);
        assert!(view.results_focus.is_focused(window));
    });

    view.update(&mut cx, |view, cx| {
        let mut sources = view.sheet.sources.clone();
        sources.recent.retain(|recent| recent != path);
        view.set_sources(sources, cx);
    });
    assert_search_caret(&view, &mut cx);
    cx.simulate_keystrokes("x");
    view.read_with(&cx, |view, _| {
        assert_eq!(view.sheet.query, "r9uniquematchx")
    });

    draw(&mut cx);
    let empty = view.read_with(&cx, |view, _| {
        view.probe.bounds("body").expect("body drawn")
    });
    cx.simulate_click(empty.center(), Modifiers::none());
    assert_search_caret(&view, &mut cx);
    cx.simulate_keystrokes("y");
    view.read_with(&cx, |view, _| {
        assert_eq!(view.sheet.query, "r9uniquematchxy")
    });
}

fn set_layout(view: &Entity<SheetView>, cx: &mut VisualTestContext, name: &str, generation: u64) {
    let caps = KeycapSnapshot::from_group_name(name, 0, generation).expect("known keyboard group");
    view.update(cx, |view, cx| {
        view.sheet.set_keycaps(Some(caps));
        cx.notify();
    });
}

fn tab_to_results(view: &Entity<SheetView>, cx: &mut VisualTestContext) {
    draw(cx);
    cx.simulate_keystrokes("tab");
    draw(cx);
    cx.update(|window, cx| {
        let view = view.read(cx);
        assert!(!view.sheet.ranked.is_empty());
        assert!(view.results_focus.is_focused(window));
    });
}

#[gpui::test]
fn keymap_sheet_recovers_search_focus_after_layout_switch(cx: &mut TestAppContext) {
    let (shell, mut cx, _) = opened(cx);
    let view = shell.read_with(&cx, |shell, _| {
        shell.settings.sheet.clone().expect("sheet opened")
    });
    draw(&mut cx);
    set_layout(&view, &mut cx, "German", 1);
    query(&shell, &mut cx, "shift-_");
    tab_to_results(&view, &mut cx);

    set_layout(&view, &mut cx, "English (US)", 2);
    assert_search_caret(&view, &mut cx);
    cx.simulate_keystrokes("x");
    view.read_with(&cx, |view, _| assert_eq!(view.sheet.query, "shift-_x"));
}

#[gpui::test]
fn keymap_sheet_recovers_search_focus_after_catalog_change(cx: &mut TestAppContext) {
    let (shell, mut cx, _) = opened(cx);
    let view = shell.read_with(&cx, |shell, _| {
        shell.settings.sheet.clone().expect("sheet opened")
    });
    query(&shell, &mut cx, "shortcuts");
    tab_to_results(&view, &mut cx);

    let fixture = crate::dirwake::tests::scratch("keymap-sheet-catalog");
    let catalogs = fixture.path().join("catalogs");
    fs::create_dir_all(catalogs.join("fr")).unwrap();
    fs::write(
        catalogs.join("fr/flea.json"),
        r#"{"keys.action.keymapSheet":"Raccourcis clavier","keys.keymapSheet":"Raccourcis clavier"}"#,
    )
    .unwrap();
    let catalog = I18n::load_with_session(
        Paths {
            omarchy: fixture.path().join("omarchy"),
            language_file: fixture.path().join("language"),
            catalogs: vec![catalogs, crate::test_catalogs::english_only()],
        },
        vec![("LANG".into(), "fr_FR.UTF-8".into())],
    );
    assert_eq!(catalog.language(), "fr");
    shell.update(&mut cx, |shell, cx| {
        shell.locale.catalog = Arc::new(catalog);
        shell.settings_translated(cx);
    });
    assert_search_caret(&view, &mut cx);
    cx.simulate_keystrokes("x");
    view.read_with(&cx, |view, _| assert_eq!(view.sheet.query, "shortcutsx"));
}

#[gpui::test]
fn keymap_sheet_layout_switch_preserves_unrelated_focus(cx: &mut TestAppContext) {
    let (shell, mut cx, _) = opened(cx);
    let (view, unrelated) = shell.read_with(&cx, |shell, _| {
        (
            shell.settings.sheet.clone().expect("sheet opened"),
            shell.focus.clone(),
        )
    });
    draw(&mut cx);
    set_layout(&view, &mut cx, "German", 1);
    query(&shell, &mut cx, "shift-_");
    tab_to_results(&view, &mut cx);

    cx.update(|window, cx| window.focus(&unrelated, cx));
    set_layout(&view, &mut cx, "English (US)", 2);
    draw(&mut cx);
    cx.update(|window, cx| {
        let view = view.read(cx);
        assert!(view.sheet.ranked.is_empty());
        assert!(unrelated.is_focused(window));
    });
}
