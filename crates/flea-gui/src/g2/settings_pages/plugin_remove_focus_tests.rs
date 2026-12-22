use super::*;

#[gpui::test]
fn remove_plugin_keys_and_inactive_paint_follow_the_stop(cx: &mut TestAppContext) {
    use crate::g2::plugin_settings::page::{Card, RemoveStop};
    use crate::presentation::frame_gate;
    use flea::ui_logic_file_ops::card::ButtonState;
    use flea::ui_logic_plugin_settings::{
        manifest::Invalid,
        wire::{outcome_line, Outcome},
    };

    let (plugins, cx, wire) = remove_card(cx);
    let stop = |cx: &mut gpui::VisualTestContext, expected| {
        assert!(
            matches!(plugins.read_with(cx, |view, _| view.page().card().clone()),
            Card::Remove { stop, busy: false, .. } if stop == expected)
        );
    };
    let plate = |cx: &mut gpui::VisualTestContext, destructive, focused| {
        let id = if destructive {
            "plugins-card-action"
        } else {
            "plugins-card-cancel"
        };
        let (scale, quads) = frame_gate::capture(cx);
        let bounds = cx.debug_bounds(id).unwrap().scale(scale);
        let (colors, corner) = plugins.read_with(cx, |view, _| view.button_theme());
        let paint = crate::controls::button_paint(
            colors,
            ButtonState {
                destructive,
                focused,
                ..Default::default()
            },
        );
        frame_gate::assert_button(id, &quads, bounds, scale, corner, &paint);
    };
    cx.update(|window, _| window.activate_window());
    stop(cx, RemoveStop::Cancel);
    plate(cx, false, true);
    cx.simulate_keystrokes("tab");
    stop(cx, RemoveStop::Remove);
    plate(cx, true, true);
    cx.deactivate_window();
    stop(cx, RemoveStop::Remove);
    plate(cx, true, false);
    cx.update(|window, _| window.activate_window());
    stop(cx, RemoveStop::Remove);
    plate(cx, true, true);
    cx.simulate_keystrokes("shift-tab");
    stop(cx, RemoveStop::Cancel);
    cx.simulate_keystrokes("space");
    assert!(plugins.read_with(cx, |view, _| *view.page().card() == Card::None));
    assert!(wire.0.borrow().is_empty());

    cx.simulate_keystrokes("enter tab escape");
    assert!(plugins.read_with(cx, |view, _| *view.page().card() == Card::None));
    assert!(wire.0.borrow().is_empty());
    cx.simulate_keystrokes("enter shift-tab space enter space tab");
    let requests = wire.0.borrow();
    assert_eq!(requests.len(), 1);
    let request = flea::jsondoc::parse(&requests[0]).unwrap();
    let Some(flea::jsondoc::Json::Num(id)) = request.get("id") else {
        panic!("missing request id")
    };
    let id = id.parse().unwrap();
    drop(requests);
    plugins.update(cx, |view, cx| {
        view.receive(
            &outcome_line(&Outcome {
                id,
                op: "remove".into(),
                plugin: "test.local".into(),
                error: Some(Invalid::new("busy", "test.local")),
                version: String::new(),
            }),
            cx,
        );
    });
    stop(cx, RemoveStop::Remove);
    assert!(plugins.read_with(cx, |view, _| matches!(
        view.page().card(),
        Card::Remove { error: Some(_), .. }
    )));
    cx.simulate_keystrokes("enter");
    assert_eq!(wire.0.borrow().len(), 2);
    cx.simulate_keystrokes("escape");
    assert!(plugins.read_with(cx, |view, _| *view.page().card() == Card::None));
    assert_eq!(wire.0.borrow().len(), 2);
}
