//! Issue 452: a strip button's tooltip names what the next press does, hangs under the strip, and its hit box keeps the pointer floor.
use super::*;
use crate::controls::HIT_MIN;
use gpui::{point, px};
use std::time::Duration;

/// The tooltip the last frame drew under the strip: whether it offers to pin, and its plate.
fn tip(cx: &mut VisualTestContext) -> Option<(bool, Bounds<Pixels>)> {
    draw(cx);
    let pin = cx.debug_bounds("filter-tip Pin filter");
    let unpin = cx.debug_bounds("filter-tip Unpin filter");
    assert!(pin.is_none() || unpin.is_none(), "one tooltip at a time");
    pin.map(|at| (true, at))
        .or_else(|| unpin.map(|at| (false, at)))
}

fn wait(cx: &mut VisualTestContext) {
    cx.advance_clock(Duration::from_millis(700));
    cx.run_until_parked();
}

#[gpui::test]
fn a_press_inside_the_show_delay_never_leaves_the_old_words_up(cx: &mut TestAppContext) {
    for (view, side) in PANES {
        let step = format!("{view} pane {side}");
        let (shell, mut cx) = narrowed(cx, view, side);
        for pins in [true, false] {
            let at = pin_box(&mut cx).center();
            cx.simulate_mouse_move(at, None, Modifiers::none());
            cx.simulate_click(at, Modifiers::none());
            assert_eq!(pinned(&shell, &mut cx, side), pins, "{step}");
            assert_eq!(tip(&mut cx), None, "{step}: the delay still runs");
            wait(&mut cx);
            let (offers_pin, plate) = tip(&mut cx).expect("the tooltip shows");
            assert_eq!(offers_pin, !pins, "{step}: it names the next press");
            let strip = shell.read_with(&cx, |shell, _| {
                let host = shell.panes[side].as_ref().unwrap();
                host.filter.strip.borrow().laid.unwrap().rule
            });
            assert!(plate.top() > strip.bottom(), "{step}: {plate:?} {strip:?}");
            // A press on a shown tooltip takes it down, and the pointer leaving keeps it down.
            cx.simulate_mouse_move(point(px(1.), px(1.)), None, Modifiers::none());
            assert_eq!(tip(&mut cx), None, "{step}");
        }
        stop(&shell, &mut cx);
    }
}

/// Every supported text size, with the strip's height at it.
const SIZES: [(i64, f32); 7] = [
    (9, 24.),
    (10, 24.),
    (11, 24.),
    (12, 26.),
    (14, 30.),
    (16, 34.),
    (20, 43.),
];

fn text_size(shell: &Entity<Shell>, cx: &mut VisualTestContext, base: i64) {
    shell.update(cx, |shell, cx| {
        shell.launch.settings.data = flea::jsondoc::parse(&format!(
            r#"{{"display":{{"textSize":{{"mode":{base}}}}}}}"#
        ))
        .unwrap();
        cx.notify();
    });
    draw(cx);
}

#[gpui::test]
fn the_buttons_keep_the_pointer_floor_and_the_strip_its_height(cx: &mut TestAppContext) {
    for (view, side) in PANES {
        let (shell, mut cx) = narrowed(cx, view, side);
        for (base, height) in SIZES {
            let step = format!("{view} pane {side} at {base}");
            text_size(&shell, &mut cx, base);
            let pin = pin_box(&mut cx);
            let clear = cx.debug_bounds("filter-clear").expect("the clear button");
            let laid = shell.read_with(&cx, |shell, _| {
                assert_eq!(shell.slots.strip_height_for(side), height, "{step}");
                let host = shell.panes[side].as_ref().unwrap();
                host.filter.strip.borrow().laid.unwrap()
            });
            assert_eq!(laid.rule.bottom() - laid.query.top(), px(height), "{step}");
            for at in [pin, clear] {
                assert!(at.size.width >= px(HIT_MIN), "{step}: {at:?}");
                assert!(at.size.height >= px(HIT_MIN), "{step}: {at:?}");
                assert!(
                    at.top() >= laid.query.top() && at.bottom() <= laid.rule.bottom(),
                    "{step}: {at:?} leaves the strip"
                );
            }
            assert!(laid.way_out.right() <= pin.left(), "{step}");
            assert!(pin.right() <= clear.left(), "{step}: {pin:?} {clear:?}");
        }
        stop(&shell, &mut cx);
    }
}

#[gpui::test]
fn a_filter_opened_at_a_small_text_size_answers_a_press_at_a_buttons_edge(cx: &mut TestAppContext) {
    for (view, side) in PANES {
        for base in [9, 10] {
            let step = format!("{view} pane {side} at {base}");
            let (shell, mut cx) = mounted(cx, view, side);
            text_size(&shell, &mut cx, base);
            type_n(&mut cx);
            matched(&shell, &mut cx, side);
            for pins in [true, false] {
                let pin = pin_box(&mut cx);
                assert_eq!(pin.size.height, px(HIT_MIN), "{step}");
                let edge = point(pin.center().x, pin.bottom() - px(1.));
                cx.simulate_click(edge, Modifiers::none());
                assert_eq!(pinned(&shell, &mut cx, side), pins, "{step}");
            }
            draw(&mut cx);
            let clear = cx.debug_bounds("filter-clear").expect("the clear button");
            assert_eq!(clear.size.height, px(HIT_MIN), "{step}");
            let edge = point(clear.center().x, clear.top() + px(1.));
            cx.simulate_click(edge, Modifiers::none());
            assert_eq!(standing(&shell, &mut cx, side), cleared(), "{step}");
            stop(&shell, &mut cx);
        }
    }
}
