//! A held press resolves the shared wash without moving the button.
use super::{
    hero_tests::english,
    state::{Facts, StateMessage},
};
use gpui::{px, Modifiers, MouseButton, TestAppContext, VisualTestContext};

fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
    });
    cx.run_until_parked();
}

#[gpui::test]
fn reload_press_snaps_to_the_pressed_wash_on_frame_one(cx: &mut TestAppContext) {
    let catalog = english();
    let (_, mut cx) = cx.add_window_view(|window, cx| {
        window.set_rem_size(px(14.));
        let mut state = StateMessage::new();
        state.set(Some(Facts::waiting(&catalog)), cx);
        state
    });
    draw(&mut cx);
    let button = cx.debug_bounds("fb1-reload").unwrap();
    let at = button.center();
    cx.update(|_, cx| cx.set_reduce_motion(false));
    cx.simulate_mouse_move(at, None, Modifiers::none());
    draw(&mut cx);
    let fill = |cx: &mut VisualTestContext| {
        cx.update(|window, _| {
            window
                .painted_quads()
                .iter()
                .find(|quad| {
                    quad.bounds == button.scale(window.scale_factor())
                        && !quad.background.is_transparent()
                })
                .unwrap()
                .background
        })
    };
    let hover = fill(&mut cx);
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    draw(&mut cx);
    assert_ne!(fill(&mut cx), hover);
    assert_eq!(cx.debug_bounds("fb1-reload"), Some(button));
}
