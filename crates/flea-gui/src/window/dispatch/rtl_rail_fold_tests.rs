//! Right reads as Left on a mirrored rail: it reaches and folds a heading, Left unfolds it, and the mark points left.
use super::*;

#[gpui::test]
fn an_arabic_rail_swaps_the_heading_arrows_and_the_folded_mark(cx: &mut TestAppContext) {
    let (shell, cx) = open_root(cx, "default");
    land(&shell, cx, "/files", vec![], 1);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let producer = shell.read_with(cx, |shell, _| shell.rail.as_ref().unwrap().places.clone());
    let press = |key: &str, cx: &mut VisualTestContext| {
        cx.simulate_keystrokes(key);
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        producer.read_with(cx, |producer, _| {
            let laid = producer.laid.borrow();
            let model = producer.model.borrow();
            (model.heading_cursor, model.cursor, laid.headers[0].glyph)
        })
    };
    for (mirrored, left, right, folded) in [
        (false, "left", "right", "chevron-right"),
        (true, "right", "left", "chevron-left"),
    ] {
        if mirrored {
            arabic(&shell, cx);
        }
        shell.update(cx, |shell, cx| shell.rail_focus(true, cx));
        producer.update(cx, |producer, cx| producer.set_cursor(0, cx));
        assert_eq!(
            press(left, cx),
            (Some(0), None, "chevron-down"),
            "{left} reaches"
        );
        assert_eq!(press(left, cx), (Some(0), None, folded), "{left} folds");
        assert_eq!(
            press(right, cx),
            (None, Some(0), "chevron-down"),
            "{right} unfolds"
        );
    }
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}
