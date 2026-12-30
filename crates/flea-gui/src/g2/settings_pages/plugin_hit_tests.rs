use super::plugin_layout::{open_on, walk_to, Wire};
use flea::ui_logic_plugin_settings::{
    builtin, shelf,
    wire::{Plugin, Source},
};
use gpui::{px, TestAppContext};
use std::rc::Rc;

#[gpui::test]
fn compact_hit_floor_pin_this_folder(cx: &mut TestAppContext) {
    let (manifest, _) = builtin::manifests()
        .into_iter()
        .find(|(manifest, _)| manifest.id == builtin::SHELF)
        .unwrap();
    let state = flea::jsondoc::parse(r#"{"shelf":{"enabled":true}}"#).unwrap();
    let shelf = Plugin {
        manifest,
        enabled: true,
        source: Source::Builtin,
        failure: None,
        identity: String::new(),
        mark_path: String::new(),
        settings: vec![],
        shelf: Some(shelf::input(&state, vec![])),
    };
    let (settings, plugins, mut cx) = open_on(cx, Rc::new(Wire), vec![shelf]);
    walk_to(&mut cx, &plugins, builtin::SHELF);
    cx.simulate_keystrokes("enter");
    assert!(plugins.read_with(&cx, |view, _| view.page().title() == "Shelf"));
    for body in [9, 10, 12] {
        cx.update(|window, cx| {
            settings.update(cx, |view, cx| {
                view.typeface = view.typeface.clone().at_base(body);
                cx.notify();
            });
            window.refresh();
            window.draw(cx);
        });
        walk_to(&mut cx, &plugins, "pinFolder");
        let clip = plugins.read_with(&cx, |view, _| view.probe.bounds("pane").unwrap());
        let target = cx.debug_bounds("st2-pin-folder").unwrap().intersect(&clip);
        let floor = px(crate::controls::HIT_MIN);
        assert!(
            target.size.width >= floor && target.size.height >= floor,
            "{body}: {target:?}"
        );
    }
}
