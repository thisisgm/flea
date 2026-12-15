use super::tests::{frame, load, open, with};
use flea::ui_logic_model_preview::control::Surface;
use gpui::{point, Modifiers, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext};

// A key press switches GPUI to keyboard modality; a wheel over the model must still zoom it.
#[gpui::test]
fn the_wheel_zooms_the_model_after_a_key_press(cx: &mut TestAppContext) {
    let (h, _) = open(cx, Surface::QuickLook, true);
    load(cx, h, "/p/bracket.stl", "/c/bracket.3d", "stl");
    frame(cx, h);
    let scale = |cx: &mut TestAppContext| {
        with(cx, h, |v, _| {
            v.live
                .borrow()
                .viewer
                .as_ref()
                .map(|viewer| viewer.view.scale)
        })
    };
    let before = scale(cx).expect("the loaded model has a viewer");
    let mut visual = VisualTestContext::from_window(h.into(), cx);
    let size = visual.update(|window, _| window.viewport_size());
    let at = point(size.width / 2., size.height / 2.);
    visual.simulate_mouse_move(at, None, Modifiers::none());
    visual.simulate_keystrokes("left");
    assert!(
        visual.update(|window, _| window.last_input_was_keyboard()),
        "the key press leaves the window in keyboard modality"
    );
    visual.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Lines(point(0., 3.)),
        ..Default::default()
    });
    visual.run_until_parked();
    let after = scale(cx).expect("the viewer survives the wheel");
    assert!(
        after > before,
        "a wheel after a key press zooms in: {before} -> {after}"
    );
}
