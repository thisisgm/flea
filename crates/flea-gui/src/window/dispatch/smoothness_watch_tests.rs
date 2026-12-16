use super::*;

#[gpui::test]
fn watched_refresh_waits_for_cursor_keys_and_a_wheel_at_the_boundary(cx: &mut TestAppContext) {
    use gpui::{point, ScrollDelta, ScrollEvent, TouchPhase};
    use std::time::Duration;

    let (shell, cx, _lines, _) = hundred_k(cx);
    draw(cx);
    let before = lists(&shell, cx);
    receive(
        &shell,
        cx,
        BackendEvent::Changed {
            path: "/files".into(),
        },
    );
    cx.executor().advance_clock(Duration::from_millis(350));
    key(cx, "up");
    cx.executor().advance_clock(Duration::from_millis(50));
    draw(cx);
    assert_eq!(lists(&shell, cx), before);

    cx.executor().advance_clock(Duration::from_millis(500));
    cx.update(|window, app| {
        shell.update(app, |shell, cx| {
            let frame = shell.panes[0].as_ref().unwrap().input.frame.unwrap();
            let position = frame.bounds.center();
            shell.pointer_wheel(
                0,
                &ScrollEvent {
                    position,
                    delta: ScrollDelta::Lines(point(0., 3.)),
                    modifiers: Default::default(),
                    touch_phase: TouchPhase::Moved,
                    source: gpui::ScrollSource::Pointer,
                },
                window,
                cx,
            );
        });
    });
    cx.executor().advance_clock(Duration::from_millis(599));
    draw(cx);
    assert_eq!(lists(&shell, cx), before);
    cx.executor().advance_clock(Duration::from_millis(1));
    draw(cx);
    assert_eq!(lists(&shell, cx), before + 1);
    close(&shell, cx);
}

#[gpui::test]
fn boundary_wheels_with_the_same_hover_emit_no_more_shell_notifications(cx: &mut TestAppContext) {
    use gpui::{point, ScrollDelta, ScrollEvent};
    use std::{cell::Cell, rc::Rc};

    let (shell, cx, _lines, _) = hundred_k(cx);
    draw(cx);
    let changes = Rc::new(Cell::new(0));
    let heard = Rc::clone(&changes);
    let _watch = cx.update(|_, app| app.observe(&shell, move |_, _| heard.set(heard.get() + 1)));
    let spin = |cx: &mut VisualTestContext, y| {
        cx.update(|window, app| {
            shell.update(app, |shell, cx| {
                let frame = shell.panes[0].as_ref().unwrap().input.frame.unwrap();
                shell.pointer_wheel(
                    0,
                    &ScrollEvent {
                        position: frame.bounds.center(),
                        delta: ScrollDelta::Lines(point(0., y)),
                        ..Default::default()
                    },
                    window,
                    cx,
                );
            })
        });
        cx.run_until_parked();
    };

    for y in [3., -3.] {
        shell.update(cx, |shell, _| {
            shell.panes[0]
                .as_mut()
                .unwrap()
                .pane
                .scroll_to(if y > 0. { 0. } else { f32::MAX });
        });
        draw(cx);
        spin(cx, y);
        changes.set(0);
        for _ in 0..8 {
            spin(cx, y);
        }
        assert_eq!(changes.get(), 0);
    }
    close(&shell, cx);
}

#[gpui::test]
fn an_explicit_reload_starts_during_the_cursor_watch_lease(cx: &mut TestAppContext) {
    let (shell, cx, _lines, _) = hundred_k(cx);
    draw(cx);
    let before = lists(&shell, cx);
    receive(
        &shell,
        cx,
        BackendEvent::Changed {
            path: "/files".into(),
        },
    );
    key(cx, "down");
    assert_eq!(lists(&shell, cx), before);
    key(cx, "f5");
    assert_eq!(lists(&shell, cx), before + 1);
    close(&shell, cx);
}
