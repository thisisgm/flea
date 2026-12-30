//! A thumb already held when the returned row lands goes on from the landing, not from the scroll it was pressed at.
use super::*;

// Up drew the folder at its top and the thumb is pressed 12 px down it; then the row lands under the still pointer.
fn landed_under_the_thumb(
    cx: &mut TestAppContext,
    view: &str,
) -> (Entity<Shell>, VisualTestContext, Frame, f32) {
    let (shell, mut cx, _) = open_deep(cx, view, 217.);
    tall(&shell, &mut cx);
    let left = scroll(&shell, &mut cx);
    step(&shell, &mut cx, 0, Step::OpenCursor);
    let inside = format!("/files/{}", name(DEEP));
    serve(&shell, &mut cx, 0, &inside, &child());
    step(&shell, &mut cx, 0, Step::Up);
    let reply = unheld_landing(&shell, &mut cx);
    draw(&mut cx);
    let (frame, _) = bar(&shell, &mut cx);
    assert_eq!(frame.scroll, 0., "{view} is painted at its top");
    cx.simulate_mouse_down(lane(frame, 12.), MouseButton::Left, Modifiers::none());
    assert!(bar(&shell, &mut cx).1.is_some(), "{view} the thumb is held");
    still_returning(&shell, &mut cx, view);
    receive(&shell, &mut cx, 0, reply);
    draw(&mut cx);
    if view == "grid" {
        // A Grid stays at its top until the row's window is in, and a still pointer leaves it waiting.
        assert_eq!(scroll(&shell, &mut cx), 0.);
        drag_to(&mut cx, lane(frame, 12.) + point(px(1.), px(0.)));
        assert_eq!(scroll(&shell, &mut cx), 0.);
        still_returning(&shell, &mut cx, view);
        serve(&shell, &mut cx, 0, "/files", &all());
        assert!(bar(&shell, &mut cx).1.is_some(), "{view} the thumb is held");
    } else {
        still_returning(&shell, &mut cx, view);
    }
    let landed = scroll(&shell, &mut cx);
    assert_eq!(landed, left, "{view} the row landed on its line");
    if view == "columns" {
        let track = (frame.viewport(), frame.row, frame.content, landed);
        assert_eq!(track, (863., 31., 31007., 18414.));
    }
    (shell, cx, frame, landed)
}

fn drag_to(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_mouse_move(at, MouseButton::Left, Modifiers::none());
}

#[gpui::test]
fn a_landing_under_a_still_thumb_keeps_the_returned_row(cx: &mut TestAppContext) {
    for view in VIEWS {
        let (shell, mut cx, frame, landed) = landed_under_the_thumb(cx, view);
        let at = lane(frame, 12.);
        // The same point, then one along the bar: neither moves the thumb.
        for to in [at, at + point(px(1.), px(0.)), at] {
            drag_to(&mut cx, to);
            assert_eq!(scroll(&shell, &mut cx), landed, "{view}");
            assert!(bar(&shell, &mut cx).1.is_some(), "{view} the thumb is held");
            if view != "grid" {
                still_returning(&shell, &mut cx, view);
            }
        }
        cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
        assert!(
            bar(&shell, &mut cx).1.is_none(),
            "{view} the thumb is let go"
        );
        serve(&shell, &mut cx, 0, "/files", &all());
        assert_eq!(stood(&shell, &mut cx, 0), (name(DEEP), 217.), "{view}");
        close(&shell, &mut cx);
    }
}

#[gpui::test]
fn a_thumb_dragged_after_the_landing_goes_on_from_it(cx: &mut TestAppContext) {
    for view in VIEWS {
        for still in [true, false] {
            let (shell, mut cx, frame, landed) = landed_under_the_thumb(cx, view);
            if still {
                drag_to(&mut cx, lane(frame, 12.) + point(px(1.), px(0.)));
            }
            // One pixel of thumb is this much scroll, whatever the pointer's distance from the thumb.
            let pixel = frame.max_scroll() / Bar::new(frame).travel;
            for y in [13., 14., 60., 11., 13.] {
                drag_to(&mut cx, lane(frame, y));
                let off = scroll(&shell, &mut cx) - (landed + (y - 12.) * pixel);
                assert!(off.abs() < 0.1, "{view} {still} {y} is {off} off");
                shell.read_with(&cx, |shell, _| {
                    let nav = &shell.panes[0].as_ref().unwrap().nav;
                    assert_eq!(nav.pending_select, None, "{view} {still}");
                    assert_eq!((nav.landing, nav.grid_landing), (None, None), "{view}");
                });
            }
            let moved = scroll(&shell, &mut cx);
            assert!(moved > landed && moved < landed + 2. * pixel, "{view}");
            cx.simulate_mouse_up(lane(frame, 13.), MouseButton::Left, Modifiers::none());
            assert!(
                bar(&shell, &mut cx).1.is_none(),
                "{view} the thumb is let go"
            );
            serve(&shell, &mut cx, 0, "/files", &all());
            assert_eq!(scroll(&shell, &mut cx), moved, "{view} {still}");
            close(&shell, &mut cx);
        }
    }
}

// Past the track's end the view stops, and the thumb waits for the pointer to come back to where it holds it.
#[gpui::test]
fn a_thumb_dragged_past_the_end_waits_for_the_pointer(cx: &mut TestAppContext) {
    for view in VIEWS {
        let (shell, mut cx, frame, landed) = landed_under_the_thumb(cx, view);
        let thumb = Bar::new(Frame {
            scroll: landed,
            ..frame
        });
        let end = 12. + thumb.travel - thumb.offset;
        for y in [end + 40., end + 60., end + 20.] {
            drag_to(&mut cx, lane(frame, y));
            let off = scroll(&shell, &mut cx) - frame.max_scroll();
            assert!(off.abs() < 0.1, "{view} {y} is {off} off the end");
        }
        drag_to(&mut cx, lane(frame, 12.));
        let off = scroll(&shell, &mut cx) - landed;
        assert!(off.abs() < 0.1, "{view} is {off} off the landing");
        cx.simulate_mouse_up(lane(frame, 12.), MouseButton::Left, Modifiers::none());
        close(&shell, &mut cx);
    }
}

// The window loses the pointer with the button still down, so no release ever reaches the thumb.
#[gpui::test]
fn a_blur_lets_go_of_the_thumb_and_keeps_the_returned_row(cx: &mut TestAppContext) {
    for view in VIEWS {
        let (shell, mut cx, frame, landed) = landed_under_the_thumb(cx, view);
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        assert!(bar(&shell, &mut cx).1.is_some(), "{view} the thumb is held");
        assert!(held(&shell, &mut cx), "{view} the press owns the rows");
        cx.deactivate_window();
        assert!(!held(&shell, &mut cx), "{view} the rows are let go");
        assert!(
            bar(&shell, &mut cx).1.is_none(),
            "{view} the thumb is let go"
        );
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        // Still down from before the blur: the stray move belongs to no gesture.
        drag_to(&mut cx, lane(frame, 13.));
        assert_eq!(scroll(&shell, &mut cx), landed, "{view}");
        if view != "grid" {
            still_returning(&shell, &mut cx, view);
        }
        cx.simulate_mouse_up(lane(frame, 13.), MouseButton::Left, Modifiers::none());
        serve(&shell, &mut cx, 0, "/files", &all());
        assert_eq!(stood(&shell, &mut cx, 0), (name(DEEP), 217.), "{view}");
        close(&shell, &mut cx);
    }
}

fn held(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> bool {
    shell.read_with(cx, |shell, _| {
        shell.panes[0].as_ref().unwrap().nav.gate.pointer_held
    })
}
