use crate::{
    backend::{Backend, Event},
    pane::Held,
    state::tests::shell_with,
};
use flea::protocol::{Reply, RowFacts};
use gpui::TestAppContext;
use std::rc::Rc;

#[path = "jump_cancel_tests.rs"]
mod cancel_tests;

#[gpui::test]
fn end_requests_the_last_window_before_moving_a_100k_listing(cx: &mut TestAppContext) {
    let (backend, _requests) = Backend::test_channel();
    let (shell, mut cx) = cx.add_window_view(|_, cx| shell_with(backend, cx));
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let host = shell.panes[0].as_mut().unwrap();
            let held = &host.pane.held;
            host.pane.held = Rc::new(Held {
                listing: held.listing,
                start: held.start,
                total: 100_000,
                rows: held.rows.clone(),
            });
            let bounds = gpui::Bounds::new(
                gpui::point(gpui::px(0.), gpui::px(0.)),
                gpui::size(gpui::px(800.), gpui::px(620.)),
            );
            let metrics = crate::list::Metrics::for_typeface(&host.list.borrow().typeface);
            host.input.frame = Some(super::super::Frame::list(
                bounds,
                &metrics,
                &host.pane,
                Default::default(),
            ));
            let before = host.pane.held.clone();
            assert!(shell.input_action("cursorLast", window, cx));
            let host = shell.panes[0].as_ref().unwrap();
            assert_eq!(host.pane.cursor, 0);
            assert_eq!(host.pane.scroll_y, 0.);
            assert!(Rc::ptr_eq(&before, &host.pane.held));
            let request = host.pane.requests.outstanding.unwrap();
            assert!(request.start > 99_000 && request.count < 500);
            let count = request.count.min(100_000 - request.start);
            let rows = vec![
                RowFacts {
                    name: "tail".into(),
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
            let pane = shell.pane(0).unwrap();
            assert_eq!(pane.cursor, 99_999);
            assert!(pane.scroll_y > 0.);
            let Held { start, .. } = pane.held.as_ref();
            assert_eq!(*start, request.start);
            assert_eq!(pane.held.row(pane.cursor).unwrap().name, "tail");
        })
    });
}

pub(crate) fn answer_window(
    shell: &gpui::Entity<crate::state::Shell>,
    cx: &mut gpui::VisualTestContext,
) {
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let pane = shell.pane(0).unwrap();
            let request = pane.requests.outstanding.unwrap();
            let rows = vec![
                RowFacts {
                    name: "received".into(),
                    ..Default::default()
                };
                request.count.min(pane.held.total - request.start)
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

pub(super) fn large_list(
    cx: &mut TestAppContext,
) -> (
    gpui::Entity<crate::state::Shell>,
    gpui::VisualTestContext,
    impl FnMut() -> Option<String>,
) {
    let (backend, lines) = Backend::test_lines();
    backend.test_writable("/files", true);
    let (shell, mut cx) = cx.add_window_view(|_, cx| {
        let mut shell = shell_with(backend, cx);
        let host = shell.panes[0].as_mut().unwrap();
        let held = Rc::get_mut(&mut host.pane.held).unwrap();
        held.total = 100_000;
        held.rows[0].name = "old.txt".into();
        held.rows[1].name = "next.txt".into();
        shell
    });
    cx.simulate_resize(gpui::size(gpui::px(800.), gpui::px(620.)));
    cx.update(|window, cx| {
        window.activate_window();
        shell.update(cx, |shell, cx| window.focus(&shell.focus, cx));
        window.refresh();
        window.draw(cx);
    });
    (shell, cx, lines)
}

#[gpui::test]
fn delete_cannot_trash_the_old_cursor_during_end(cx: &mut TestAppContext) {
    let (shell, mut cx, mut lines) = large_list(cx);
    cx.simulate_keystrokes("end delete");
    shell.read_with(&cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(host.input.has_jump());
        assert_eq!(host.pane.cursor, 0);
    });
    assert!(!std::iter::from_fn(&mut lines)
        .any(|line| { flea::json::field_str(&line, "c").as_deref() == Some("trash") }));
    // The identical Delete reaches Trash after the target actually lands.
    answer_window(&shell, &mut cx);
    cx.simulate_keystrokes("delete");
    assert!(std::iter::from_fn(&mut lines)
        .any(|line| { flea::json::field_str(&line, "c").as_deref() == Some("trash") }));
}

#[gpui::test]
fn refused_end_drops_open_and_unrelated_rows_cannot_restart_it(cx: &mut TestAppContext) {
    let (shell, mut cx, mut lines) = large_list(cx);
    cx.simulate_keystrokes("end enter");
    let request = shell.read_with(&cx, |shell, _| {
        shell.pane(0).unwrap().requests.outstanding.unwrap()
    });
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
            assert!(!host.input.has_jump());
            assert!(!host.input.has_queued());
        });
    });
    cx.simulate_keystrokes("down");
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.receive(
                0,
                Event::Reply(Reply::Rows {
                    start: request.start,
                    rows: vec![RowFacts {
                        name: "other".into(),
                        dir: true,
                        ..Default::default()
                    }],
                    listing: request.listing,
                }),
                window,
                cx,
            );
            assert_eq!(shell.pane(0).unwrap().cursor, 1);
        });
    });
    assert!(!std::iter::from_fn(&mut lines).any(|line| {
        matches!(
            flea::json::field_str(&line, "c").as_deref(),
            Some("open" | "list")
        )
    }));
}

#[gpui::test]
fn pointer_press_and_wheel_cancel_a_discrete_jump(cx: &mut TestAppContext) {
    for wheel in [false, true] {
        let (shell, mut cx, mut lines) = large_list(cx);
        cx.simulate_keystrokes("end enter");
        let request = shell.read_with(&cx, |shell, _| {
            shell.pane(0).unwrap().requests.outstanding.unwrap()
        });
        while lines().is_some() {}
        cx.update(|window, cx| {
            shell.update(cx, |shell, cx| {
                if wheel {
                    shell.pointer_wheel(
                        0,
                        &gpui::ScrollEvent {
                            delta: gpui::ScrollDelta::Lines(gpui::point(0., -1.)),
                            ..Default::default()
                        },
                        window,
                        cx,
                    );
                } else {
                    shell.pointer_down(
                        0,
                        &gpui::MouseDownEvent {
                            position: gpui::point(gpui::px(200.), gpui::px(120.)),
                            ..Default::default()
                        },
                        window,
                        cx,
                    );
                }
                let host = shell.panes[0].as_ref().unwrap();
                assert!(!host.input.has_jump());
                assert!(!host.input.has_queued());
                assert!(host.pane.requests.outstanding.is_none());
            });
        });
        cancel_tests::deliver_window(&shell, &mut cx, request);
        shell.read_with(&cx, |shell, _| {
            let host = shell.panes[0].as_ref().unwrap();
            assert!(host.pane.cursor < 500);
            assert_eq!(host.pane.held.row(0).unwrap().name, "old.txt");
            assert!(host.pane.requests.outstanding.is_none());
            assert!(host.error.is_none());
        });
        assert!(!std::iter::from_fn(&mut lines)
            .any(|line| flea::json::field_str(&line, "c").as_deref() == Some("window")));
    }
}

#[gpui::test]
fn empty_listing_cannot_hold_a_jump(cx: &mut TestAppContext) {
    let (shell, mut cx, _lines) = large_list(cx);
    shell.update(&mut cx, |shell, _| {
        let host = shell.panes[0].as_mut().unwrap();
        host.pane.held = Rc::new(Held {
            total: 0,
            rows: Vec::new(),
            listing: 2,
            start: 0,
        });
    });
    cx.simulate_keystrokes("end home pagedown");
    shell.read_with(&cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(!host.input.has_jump());
        assert!(host.pane.requests.outstanding.is_none());
    });
}

#[gpui::test]
fn grid_end_and_repeated_page_down_keep_the_old_frame_until_rows_land(cx: &mut TestAppContext) {
    let (shell, mut cx, _lines) = large_list(cx);
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.set_view(crate::window::startup::View::Grid, window, cx)
        });
        window.refresh();
        window.draw(cx);
    });
    let first_cursor = shell.update(&mut cx, |shell, _| {
        let host = shell.panes[0].as_mut().unwrap();
        let old = &host.pane.held;
        let grid = host.grid.as_ref().unwrap();
        let drawn = grid.state.borrow();
        let span = drawn.layout.as_ref().unwrap().drawn(drawn.scroll);
        assert_eq!(span.start, 0);
        host.pane.held = Rc::new(Held {
            listing: old.listing,
            total: old.total,
            start: 0,
            rows: old.rows[..span.end].to_vec(),
        });
        host.pane.cursor = span.end - 1;
        host.pane.cursor
    });
    cx.simulate_keystrokes("pagedown");
    shell.read_with(&cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(host.input.has_jump());
        assert_eq!(host.pane.cursor, first_cursor);
    });
    answer_window(&shell, &mut cx);
    let landed = shell.read_with(&cx, |shell, _| {
        let pane = shell.pane(0).unwrap();
        assert_eq!(
            pane.cursor,
            first_cursor + crate::list::pane::page_items(pane.visible_rows())
        );
        pane.cursor
    });
    cx.simulate_keystrokes("end pagedown");
    shell.read_with(&cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(host.input.has_jump());
        assert!(host.input.has_queued());
        assert_eq!(host.pane.cursor, landed);
    });
    answer_window(&shell, &mut cx);
    shell.read_with(&cx, |shell, _| {
        assert_eq!(shell.pane(0).unwrap().cursor, 99_999)
    });

    cx.simulate_keystrokes("home");
    shell.read_with(&cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(host.input.has_jump());
        assert_eq!(host.pane.cursor, 99_999);
    });
    cx.simulate_keystrokes("pagedown pagedown");
    answer_window(&shell, &mut cx);
    for _ in 0..2 {
        let pending = shell.read_with(&cx, |shell, _| {
            shell.panes[0].as_ref().unwrap().input.has_jump()
        });
        if !pending {
            break;
        }
        answer_window(&shell, &mut cx);
    }
    shell.read_with(&cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert_eq!(
            host.pane.cursor,
            2 * crate::list::pane::page_items(host.pane.visible_rows())
        );
        assert!(!host.input.has_queued());
    });
}
