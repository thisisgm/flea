use super::{answer_window, large_list};
use crate::{backend::Event, pane::requests::WindowRequest};
use flea::protocol::{Reply, RowFacts};
use gpui::{Modifiers, MouseButton, TestAppContext};

pub(super) fn deliver_window(
    shell: &gpui::Entity<crate::state::Shell>,
    cx: &mut gpui::VisualTestContext,
    request: WindowRequest,
) {
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let total = shell.pane(0).unwrap().held.total;
            let count = request.count.min(total.saturating_sub(request.start));
            let rows = vec![
                RowFacts {
                    name: "received".into(),
                    ..Default::default()
                };
                count
            ];
            shell.receive(
                0,
                Event::Reply(Reply::Rows {
                    start: request.start,
                    rows,
                    listing: request.listing,
                }),
                window,
                cx,
            );
        })
    });
}

#[gpui::test]
fn escape_cancels_jump_window_and_swallows_oversized_late_reply(cx: &mut TestAppContext) {
    let (shell, mut cx, mut lines) = large_list(cx);
    // Wide Grid spans more tiles per viewport than List first_count(), so PageDown requests count > first_count().
    cx.simulate_resize(gpui::size(gpui::px(1800.), gpui::px(620.)));
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.set_view(crate::window::startup::View::Grid, window, cx)
        });
        window.refresh();
        window.draw(cx);
    });
    shell.update(&mut cx, |shell, _| {
        let host = shell.panes[0].as_mut().unwrap();
        let old = &host.pane.held;
        let mut rows = vec![
            RowFacts {
                name: "tile.txt".into(),
                ..Default::default()
            };
            400
        ];
        rows[0].name = "old.txt".into();
        host.pane.held = std::rc::Rc::new(crate::pane::Held {
            listing: old.listing,
            start: 0,
            total: old.total,
            rows,
        });
        host.pane.requests.cancel();
    });
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
    });
    // Jump mid-list in Grid via hold_jump so delivered count exceeds List first_count().
    cx.update(|_, cx| {
        shell.update(cx, |shell, _| {
            let locale = shell.locale.clone();
            let host = shell.panes[0].as_mut().unwrap();
            let max_scroll = host.input.frame.unwrap().max_scroll();
            assert!(host.hold_jump(max_scroll * 0.5, None, true, &locale));
        });
    });
    let request = shell.read_with(&cx, |shell, _| {
        let pane = shell.pane(0).unwrap();
        let request = pane.requests.outstanding.unwrap();
        let delivered = request
            .count
            .min(pane.held.total.saturating_sub(request.start));
        assert!(delivered > pane.first_count());
        request
    });
    while lines().is_some() {}
    cx.simulate_keystrokes("escape");
    shell.read_with(&cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(!host.input.has_jump());
        assert!(host.pane.requests.outstanding.is_none());
    });
    deliver_window(&shell, &mut cx, request);
    shell.read_with(&cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert_eq!(host.pane.held.row(0).unwrap().name, "old.txt");
        assert!(host.pane.requests.outstanding.is_none());
        assert!(host.error.is_none());
    });
    assert!(!std::iter::from_fn(&mut lines)
        .any(|line| flea::json::field_str(&line, "c").as_deref() == Some("window")));
}

#[gpui::test]
fn pointer_click_release_succeeds_after_late_cancelled_jump_reply(cx: &mut TestAppContext) {
    let (shell, mut cx, mut lines) = large_list(cx);
    let row_one = shell.read_with(&cx, |shell, _| {
        let frame = shell.panes[0].as_ref().unwrap().input.frame.unwrap();
        gpui::point(
            frame.bounds.left() + gpui::px(80.),
            frame.bounds.top() + gpui::px(frame.row * 1.5),
        )
    });
    cx.simulate_keystrokes("end");
    let request = shell.read_with(&cx, |shell, _| {
        shell.pane(0).unwrap().requests.outstanding.unwrap()
    });
    while lines().is_some() {}
    cx.simulate_mouse_move(row_one, None, Modifiers::none());
    cx.simulate_mouse_down(row_one, MouseButton::Left, Modifiers::none());
    deliver_window(&shell, &mut cx, request);
    cx.simulate_mouse_up(row_one, MouseButton::Left, Modifiers::none());
    shell.read_with(&cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert_eq!(host.pane.cursor, 1);
        assert_eq!(host.pane.held.row(0).unwrap().name, "old.txt");
        assert_eq!(host.pane.held.row(1).unwrap().name, "next.txt");
        assert!(host.pane.requests.outstanding.is_none());
        assert!(host.error.is_none());
    });
    assert!(!std::iter::from_fn(&mut lines)
        .any(|line| flea::json::field_str(&line, "c").as_deref() == Some("window")));
}

#[gpui::test]
fn cancelling_jump_preserves_preexisting_window_request(cx: &mut TestAppContext) {
    let (shell, mut cx, _lines) = large_list(cx);
    let preexisting = shell.update(&mut cx, |shell, _| {
        let pane = &mut shell.panes[0].as_mut().unwrap().pane;
        let request = WindowRequest {
            start: 0,
            count: 50,
            listing: pane.held.listing,
        };
        pane.requests.outstanding = Some(request);
        request
    });
    cx.simulate_keystrokes("end");
    shell.read_with(&cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(host.input.has_jump());
        assert_eq!(host.pane.requests.outstanding, Some(preexisting));
    });
    cx.simulate_keystrokes("escape");
    shell.read_with(&cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(!host.input.has_jump());
        assert_eq!(host.pane.requests.outstanding, Some(preexisting));
    });
}

#[gpui::test]
fn repeated_end_after_escape_swallows_first_reply_and_lands_second(cx: &mut TestAppContext) {
    let (shell, mut cx, _lines) = large_list(cx);
    cx.simulate_keystrokes("end");
    let first = shell.read_with(&cx, |shell, _| {
        shell.pane(0).unwrap().requests.outstanding.unwrap()
    });
    cx.simulate_keystrokes("escape");
    cx.simulate_keystrokes("end");
    let second = shell.read_with(&cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(host.input.has_jump());
        host.pane.requests.outstanding.unwrap()
    });
    assert_eq!(first, second);
    deliver_window(&shell, &mut cx, first);
    shell.read_with(&cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(host.input.has_jump());
        assert_eq!(host.pane.cursor, 0);
        assert_eq!(host.pane.held.row(0).unwrap().name, "old.txt");
        assert_eq!(host.pane.requests.outstanding, Some(second));
    });
    answer_window(&shell, &mut cx);
    shell.read_with(&cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(!host.input.has_jump());
        assert_eq!(host.pane.cursor, 99_999);
        assert!(host.error.is_none());
    });
}

#[gpui::test]
fn late_refusal_for_cancelled_end_does_not_cancel_live_end(cx: &mut TestAppContext) {
    let (shell, mut cx, _lines) = large_list(cx);
    cx.simulate_keystrokes("end");
    let first = shell.read_with(&cx, |shell, _| {
        shell.pane(0).unwrap().requests.outstanding.unwrap()
    });
    cx.simulate_keystrokes("escape");
    cx.simulate_keystrokes("end");
    let second = shell.read_with(&cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(host.input.has_jump());
        host.pane.requests.outstanding.unwrap()
    });
    assert_eq!(first, second);
    // Late FIFO refusal for the cancelled first End must not disturb the live second End.
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.receive(
                0,
                Event::Refused {
                    operation: "window".into(),
                    path: "/files".into(),
                    message: "window refused".into(),
                    mode: 0,
                },
                window,
                cx,
            );
            let host = shell.panes[0].as_ref().unwrap();
            assert!(host.input.has_jump());
            assert_eq!(host.pane.requests.outstanding, Some(second));
            assert!(host.error.is_none());
        });
    });
    deliver_window(&shell, &mut cx, second);
    shell.read_with(&cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(!host.input.has_jump());
        assert_eq!(host.pane.cursor, 99_999);
        assert!(host.error.is_none());
    });
}

#[gpui::test]
fn seventeen_cancelled_oversized_grid_jumps_keep_held_rows_without_error(cx: &mut TestAppContext) {
    let (shell, mut cx, mut lines) = large_list(cx);
    cx.simulate_resize(gpui::size(gpui::px(1800.), gpui::px(620.)));
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.set_view(crate::window::startup::View::Grid, window, cx)
        });
        window.refresh();
        window.draw(cx);
    });
    shell.update(&mut cx, |shell, _| {
        let host = shell.panes[0].as_mut().unwrap();
        let old = &host.pane.held;
        let mut rows = vec![
            RowFacts {
                name: "tile.txt".into(),
                ..Default::default()
            };
            400
        ];
        rows[0].name = "old.txt".into();
        host.pane.held = std::rc::Rc::new(crate::pane::Held {
            listing: old.listing,
            start: 0,
            total: old.total,
            rows,
        });
        host.pane.requests.cancel();
    });
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
    });
    let mut requests = Vec::new();
    for _ in 0..17 {
        cx.update(|_, cx| {
            shell.update(cx, |shell, _| {
                let locale = shell.locale.clone();
                let host = shell.panes[0].as_mut().unwrap();
                let max_scroll = host.input.frame.unwrap().max_scroll();
                assert!(host.hold_jump(max_scroll * 0.5, None, true, &locale));
            });
        });
        let request = shell.read_with(&cx, |shell, _| {
            let pane = shell.pane(0).unwrap();
            let request = pane.requests.outstanding.unwrap();
            let delivered = request
                .count
                .min(pane.held.total.saturating_sub(request.start));
            assert!(delivered > pane.first_count());
            request
        });
        requests.push(request);
        cx.simulate_keystrokes("escape");
    }
    while lines().is_some() {}
    for request in requests {
        deliver_window(&shell, &mut cx, request);
        shell.read_with(&cx, |shell, _| {
            let host = shell.panes[0].as_ref().unwrap();
            assert_eq!(host.pane.held.row(0).unwrap().name, "old.txt");
            assert!(host.pane.requests.outstanding.is_none());
            assert!(host.error.is_none());
        });
    }
    assert!(!std::iter::from_fn(&mut lines)
        .any(|line| flea::json::field_str(&line, "c").as_deref() == Some("window")));
}

#[gpui::test]
fn filtered_multi_window_jump_keeps_visible_rows_between_replies(cx: &mut TestAppContext) {
    let (shell, mut cx, _lines) = large_list(cx);
    shell.update(&mut cx, |shell, _| {
        let host = shell.panes[0].as_mut().unwrap();
        let mut shown: Vec<usize> = (0..25).collect();
        shown.push(50_000);
        shown.push(99_999);
        let rc: std::rc::Rc<[usize]> = std::rc::Rc::from(shown);
        host.filter.shown = Some(rc.clone());
        host.input.set_shown(Some(rc));
    });
    cx.simulate_keystrokes("end");
    let first = shell.read_with(&cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(host.input.has_jump());
        let request = host.pane.requests.outstanding.unwrap();
        assert_eq!(request.start, 50_000);
        request
    });
    deliver_window(&shell, &mut cx, first);
    let second = shell.read_with(&cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(host.input.has_jump());
        assert_eq!(host.pane.scroll_y, 0.);
        assert_eq!(host.pane.cursor, 0);
        assert_eq!(host.pane.held.row(0).unwrap().name, "old.txt");
        assert_eq!(host.pane.held.row(1).unwrap().name, "next.txt");
        let request = host.pane.requests.outstanding.unwrap();
        assert_eq!(request.start, 99_999);
        request
    });
    deliver_window(&shell, &mut cx, second);
    shell.read_with(&cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(!host.input.has_jump());
        assert_eq!(host.pane.cursor, 99_999);
        assert_eq!(host.pane.held.row(99_999).unwrap().name, "received");
        assert!(host.error.is_none());
    });
}

#[gpui::test]
fn columns_wheel_cancels_queued_navigation_and_jump(cx: &mut TestAppContext) {
    let (shell, mut cx, _lines) = large_list(cx);
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.set_view(crate::window::startup::View::Columns, window, cx);
        });
        window.refresh();
        window.draw(cx);
    });
    cx.simulate_keystrokes("end");
    cx.simulate_keystrokes("down");
    shell.read_with(&cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(host.input.has_jump());
        assert!(host.input.has_queued());
    });
    cx.update(|_, cx| {
        shell.update(cx, |shell, cx| {
            let event = gpui::ScrollEvent {
                position: gpui::point(gpui::px(120.), gpui::px(120.)),
                delta: gpui::ScrollDelta::Lines(gpui::point(0., -3.)),
                modifiers: Modifiers::none(),
                touch_phase: gpui::TouchPhase::Moved,
                source: gpui::ScrollSource::Pointer,
            };
            shell.columns_scroll_wheel(0, &event, cx);
        });
    });
    shell.read_with(&cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(!host.input.has_jump());
        assert!(!host.input.has_queued());
        assert!(host.pane.requests.outstanding.is_none());
    });
}
