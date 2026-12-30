//! The Settings head wears the pane's own mark, and a plugin's page leads back to the installed list.
use super::plugin_layout::{open_on, Wire};
use super::*;
use flea::ui_logic_settings_pages::pages::SECTIONS;

fn drawn(cx: &mut gpui::VisualTestContext) {
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
    });
    cx.run_until_parked();
}

#[gpui::test]
fn every_section_heads_its_pane_with_its_own_mark(cx: &mut TestAppContext) {
    let (settings, _, mut cx) = open_on(cx, Rc::new(Wire), Vec::new());
    for section in SECTIONS {
        settings.update(&mut cx, |view, cx| {
            view.panel.show_section(section.id);
            cx.notify();
        });
        drawn(&mut cx);
        let id: &'static str = Box::leak(format!("settings-head-{}", section.glyph).into());
        let mark = cx
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("{} wears {}", section.id, section.glyph));
        let title = settings.read_with(&cx, |view, _| view.probe.bounds("title").unwrap());
        assert!(mark.right() < title.left(), "{}", section.id);
        assert!(cx.debug_bounds("settings-back").is_none(), "{}", section.id);
    }
    settings.update(&mut cx, |view, cx| {
        view.panel.open_search();
        view.panel.query_changed("icon".into());
        cx.notify();
    });
    drawn(&mut cx);
    assert!(cx.debug_bounds("settings-head-sliders").is_some());
}

#[gpui::test]
fn the_head_leads_a_plugins_page_back_to_the_row_it_opened_from(cx: &mut TestAppContext) {
    let (settings, plugins, mut cx) = open_on(cx, Rc::new(Wire), Vec::new());
    cx.simulate_keystrokes("down down enter");
    settings.update(&mut cx, |_, cx| cx.notify());
    drawn(&mut cx);
    let opened = plugins.read_with(&cx, |view, _| {
        view.page().open_plugin().unwrap().manifest.id.clone()
    });
    assert!(cx.debug_bounds("settings-head-plugin").is_some());
    let back = cx.debug_bounds("settings-back").unwrap();
    assert!(back.size.width >= gpui::px(crate::controls::HIT_MIN));
    cx.simulate_click(back.center(), gpui::Modifiers::none());
    drawn(&mut cx);
    plugins.read_with(&cx, |view, _| {
        let page = view.page();
        assert!(page.open_plugin().is_none(), "the list shows again");
        assert_eq!(page.rows()[page.cursor().unwrap()].id(), opened);
    });
    assert!(cx.debug_bounds("settings-back").is_none());
    assert!(cx.debug_bounds("settings-head-plug").is_some());
    cx.simulate_keystrokes("enter");
    plugins.read_with(&cx, |view, _| {
        assert!(view.page().open_plugin().is_some(), "the list has the keys");
    });
}
