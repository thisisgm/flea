//! Issue 452: a click on the strip's clear button ends the filter, and Escape over a pinned one still answers a status error.
use super::*;

/// The backend refuses a window of the open folder, which stands as an error in the status bar.
fn refuse(shell: &Entity<Shell>, cx: &mut VisualTestContext, side: usize) {
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.receive(
                side,
                crate::backend::Event::Refused {
                    operation: "window".into(),
                    path: "/files".into(),
                    message: "permission denied".into(),
                    mode: 0,
                },
                window,
                cx,
            );
        });
    });
    draw(cx);
}

fn click_clear(cx: &mut VisualTestContext) {
    draw(cx);
    let clear = cx
        .debug_bounds("filter-clear")
        .expect("the strip draws its clear button");
    cx.simulate_click(clear.center(), Modifiers::none());
    draw(cx);
}

/// How many rows the pane's view draws.
fn drawn_rows(shell: &Entity<Shell>, cx: &mut VisualTestContext, side: usize) -> usize {
    shell.read_with(cx, |shell, _| {
        let host = shell.panes[side].as_ref().unwrap();
        host.filter.shown_total(host.pane.held.total)
    })
}

#[gpui::test]
fn escape_dismisses_a_status_error_over_a_pinned_filter(cx: &mut TestAppContext) {
    for (view, side) in PANES {
        let step = format!("{view} pane {side}");
        let (shell, mut cx) = narrowed(cx, view, side);
        cx.simulate_keystrokes("shift-enter ctrl-a");
        refuse(&shell, &mut cx, side);
        assert_eq!(read(&shell, &mut cx, "statusError", &[]), "true", "{step}");
        cx.simulate_keystrokes("escape");
        assert_eq!(read(&shell, &mut cx, "statusError", &[]), "false", "{step}");
        assert_eq!(standing(&shell, &mut cx, side), held(), "{step}");
        assert!(pinned(&shell, &mut cx, side), "{step}: the pin holds");
        assert_eq!(
            selected(&shell, &mut cx, side),
            [0, 1],
            "{step}: the error goes before the marks"
        );
        cx.simulate_keystrokes("escape");
        assert!(selected(&shell, &mut cx, side).is_empty(), "{step}");
        assert_eq!(standing(&shell, &mut cx, side), held(), "{step}");
        stop(&shell, &mut cx);
    }
}

#[gpui::test]
fn escape_clears_an_unpinned_filter_before_a_status_error(cx: &mut TestAppContext) {
    let (shell, mut cx) = narrowed(cx, "list", 0);
    cx.simulate_keystrokes("home");
    refuse(&shell, &mut cx, 0);
    cx.simulate_keystrokes("escape");
    assert_eq!(standing(&shell, &mut cx, 0), cleared());
    assert_eq!(read(&shell, &mut cx, "statusError", &[]), "true");
    cx.simulate_keystrokes("escape");
    assert_eq!(read(&shell, &mut cx, "statusError", &[]), "false");
    stop(&shell, &mut cx);
}

#[gpui::test]
fn a_click_clears_a_typing_a_standing_and_a_pinned_filter(cx: &mut TestAppContext) {
    for (view, side) in PANES {
        for state in ["typing", "standing", "pinned"] {
            let step = format!("{view} pane {side} {state}");
            let (shell, mut cx) = narrowed(cx, view, side);
            // The pin's own presses reach both committed states, so the whole path is the mouse's.
            for _ in 0..["typing", "pinned", "standing"]
                .iter()
                .position(|name| *name == state)
                .unwrap()
            {
                click_pin(&mut cx);
            }
            assert_eq!(pinned(&shell, &mut cx, side), state == "pinned", "{step}");
            assert_eq!(filter(&shell, &mut cx, side).1, state == "typing", "{step}");
            assert_eq!(drawn_rows(&shell, &mut cx, side), 2, "{step}");
            click_clear(&mut cx);
            assert_eq!(standing(&shell, &mut cx, side), cleared(), "{step}");
            assert!(!pinned(&shell, &mut cx, side), "{step}");
            assert_eq!(
                drawn_rows(&shell, &mut cx, side),
                3,
                "{step}: every row is back"
            );
            assert!(
                list_has_keys(&shell, &mut cx),
                "{step}: the list takes the keys"
            );
            assert!(
                shell.read_with(&cx, |shell, _| shell.slots.strips[side].is_none()),
                "{step}: the strip leaves"
            );
            opened_nothing(&shell, &mut cx, side, &step);
            stop(&shell, &mut cx);
        }
    }
}

#[gpui::test]
fn a_click_closes_the_empty_line(cx: &mut TestAppContext) {
    let (shell, mut cx) = mounted(cx, "list", 0);
    cx.simulate_keystrokes("/");
    assert!(filter(&shell, &mut cx, 0).1);
    click_clear(&mut cx);
    assert_eq!(standing(&shell, &mut cx, 0), cleared());
    assert!(list_has_keys(&shell, &mut cx));
    stop(&shell, &mut cx);
}

#[gpui::test]
fn the_clear_button_acts_on_its_own_dual_pane(cx: &mut TestAppContext) {
    for side in [0, 1] {
        let other = 1 - side;
        let (shell, mut cx) = narrowed(cx, "dual", side);
        cx.simulate_keystrokes("shift-enter");
        // The other pane has the keyboard and marks of its own; neither its rows nor its marks move.
        shell.update(&mut cx, |shell, cx| shell.focus_pane(other, cx));
        cx.simulate_keystrokes("ctrl-a");
        assert_eq!(selected(&shell, &mut cx, other), [0, 1, 2]);
        click_clear(&mut cx);
        assert_eq!(standing(&shell, &mut cx, side), cleared());
        assert_eq!(drawn_rows(&shell, &mut cx, side), 3);
        assert_eq!(shell.read_with(&cx, |shell, _| shell.focus_side), side);
        assert_eq!(selected(&shell, &mut cx, other), [0, 1, 2]);
        stop(&shell, &mut cx);
    }
}

#[gpui::test]
fn the_buttons_stand_apart_and_neither_moves_as_the_pin_turns(cx: &mut TestAppContext) {
    for (view, side) in PANES {
        let step = format!("{view} pane {side}");
        let (shell, mut cx) = narrowed(cx, view, side);
        let at = |cx: &mut VisualTestContext| {
            let pin = pin_box(cx);
            let clear = cx.debug_bounds("filter-clear").expect("the clear button");
            let height = shell.read_with(cx, |shell, _| shell.slots.strip_height_for(side));
            (pin, clear, height)
        };
        let resting = at(&mut cx);
        let (pin, clear, _) = resting;
        assert!(pin.right() < clear.left(), "{step}: {pin:?} {clear:?}");
        assert_eq!((pin.top(), pin.size), (clear.top(), clear.size), "{step}");
        for turn in ["pinned", "unpinned"] {
            click_pin(&mut cx);
            assert_eq!(at(&mut cx), resting, "{step}: {turn}");
        }
        stop(&shell, &mut cx);
    }
}
