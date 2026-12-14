use super::*;

fn press(button: MouseButton, y: f32, modifiers: Modifiers) -> MouseDownEvent {
    MouseDownEvent {
        button,
        position: point(px(160.), px(y)),
        modifiers,
        click_count: 1,
        first_mouse: false,
    }
}

fn ctrl_click(shell: &mut Shell, row: usize, window: &mut Window, cx: &mut Context<Shell>) {
    let event = press(
        MouseButton::Left,
        10.,
        Modifiers {
            control: true,
            ..Modifiers::none()
        },
    );
    assert!(!shell.outline_hit(0, row, event.position.x));
    click(shell, row, &event, window, cx);
}

fn click(
    shell: &mut Shell,
    row: usize,
    event: &MouseDownEvent,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    shell.pointer_down(0, event, window, cx);
    let host = shell.panes[0].as_ref().unwrap();
    assert_eq!(host.input.press.as_ref().unwrap().row, row);
    shell.pointer_up(
        0,
        &MouseUpEvent {
            button: event.button,
            position: event.position,
            modifiers: event.modifiers,
            click_count: event.click_count,
        },
        window,
        cx,
    );
}

fn expect_carry_rows(
    shell: &mut Shell,
    lines: &mut impl FnMut() -> Option<String>,
    rows: &str,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    assert!(shell.carry_lift(window, cx));
    let wires = commands(lines, "paths");
    assert_eq!(wires.len(), 1);
    assert_eq!(
        wires[0].get("rows"),
        flea::jsondoc::parse(rows).ok().as_ref()
    );
    assert!(shell.carry_escape(window, cx));
    shell.receive(0, Event::Paths(Vec::new()), window, cx);
    assert!(!shell.carry_riding_or_pending(cx));
}

#[gpui::test]
fn ctrl_click_keeps_only_the_clicked_row_and_offscreen_mark_in_either_order(
    cx: &mut TestAppContext,
) {
    for locate_first in [false, true] {
        let (backend, mut lines) = Backend::test_lines();
        let cx = cx.add_empty_window();
        let entity = cx.update(|_, cx| cx.new(|cx| shell_with(backend, cx)));
        cx.update(|window, cx| {
            entity.update(cx, |shell, cx| {
                let id = land_with_pending_mark(shell, &mut lines, vec![OUTSIDE], window, cx);
                let answer = || locate(id, "/files/outside", OUTSIDE);
                if locate_first {
                    shell.receive(0, answer(), window, cx);
                }
                let host = shell.panes[0].as_mut().unwrap();
                assert_eq!(host.pane.cursor, 1);
                pointer_frame(host, 0, 1000);
                ctrl_click(shell, 0, window, cx);
                if !locate_first {
                    assert_eq!(shell.panes[0].as_ref().unwrap().selected, [0]);
                    shell.receive(0, answer(), window, cx);
                }
                assert_eq!(shell.panes[0].as_ref().unwrap().selected, [0, OUTSIDE]);
                expect_carry_rows(shell, &mut lines, "[0,400]", window, cx);
            });
        });
    }
}

fn show_outside(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let host = shell.panes[0].as_mut().unwrap();
    host.pane.cursor = OUTSIDE;
    host.pane.requests.cancel();
    let request = host.pane.anchor_window(OUTSIDE).unwrap();
    let rows = std::iter::once(row("outside", false, 0))
        .chain((1..request.count).map(|index| row(&format!("outside-{index}"), false, 0)))
        .collect();
    shell.receive(
        0,
        Event::Reply(PaneReply::Rows {
            listing: 4,
            start: OUTSIDE,
            rows,
        }),
        window,
        cx,
    );
}

#[gpui::test]
fn ctrl_click_consumes_the_pending_identity_when_it_becomes_visible(cx: &mut TestAppContext) {
    let (backend, mut lines) = Backend::test_lines();
    let cx = cx.add_empty_window();
    let entity = cx.update(|_, cx| cx.new(|cx| shell_with(backend, cx)));
    cx.update(|window, cx| {
        entity.update(cx, |shell, cx| {
            let id = land_with_pending_mark(shell, &mut lines, vec![0, OUTSIDE], window, cx);
            show_outside(shell, window, cx);
            let host = shell.panes[0].as_mut().unwrap();
            assert_eq!(host.pane.held.row(OUTSIDE).unwrap().name, "outside");
            assert_eq!(host.selected, [1]);
            pointer_frame(host, OUTSIDE, 1000);
            ctrl_click(shell, OUTSIDE, window, cx);
            assert!(!shell.panes[0]
                .as_ref()
                .unwrap()
                .nav
                .has_locating_size_marks());
            shell.receive(0, locate(id, "/files/outside", OUTSIDE), window, cx);
            assert_eq!(shell.panes[0].as_ref().unwrap().selected, [1]);
            expect_carry_rows(shell, &mut lines, "[1]", window, cx);
        });
    });
}

#[gpui::test]
fn right_click_keeps_a_newly_held_pending_mark_in_either_order(cx: &mut TestAppContext) {
    for locate_first in [false, true] {
        let (backend, mut lines) = Backend::test_lines();
        let cx = cx.add_empty_window();
        let entity = cx.update(|_, cx| cx.new(|cx| shell_with(backend, cx)));
        cx.update(|window, cx| {
            entity.update(cx, |shell, cx| {
                let id = land_with_pending_mark(shell, &mut lines, vec![0, OUTSIDE], window, cx);
                let answer = || locate(id, "/files/outside", OUTSIDE);
                show_outside(shell, window, cx);
                let host = shell.panes[0].as_ref().unwrap();
                assert_eq!(host.pane.held.row(OUTSIDE).unwrap().name, "outside");
                assert_eq!(host.selected, [1]);
                assert!(host.nav.has_locating_size_marks());
                if locate_first {
                    shell.receive(0, answer(), window, cx);
                }
                let host = shell.panes[0].as_mut().unwrap();
                pointer_frame(host, OUTSIDE, 1000);
                host.status = Default::default();
                let right = press(MouseButton::Right, 10., Modifiers::none());
                shell.menu_pointer_open(0, &right, window, cx);
                if locate_first {
                    assert_eq!(shell.menu.captured.as_ref().unwrap().rows, [1, OUTSIDE]);
                    assert!(shell.panes[0].as_ref().unwrap().status.is_empty());
                    shell.retire_menu(window, cx);
                } else {
                    assert_busy(shell);
                    assert!(shell.menu.captured.is_none());
                    let host = shell.panes[0].as_ref().unwrap();
                    assert_eq!(host.selected, [1]);
                    assert!(host.nav.has_locating_size_marks());
                    shell.receive(0, answer(), window, cx);
                }
                assert_eq!(shell.panes[0].as_ref().unwrap().selected, [1, OUTSIDE]);
                expect_carry_rows(shell, &mut lines, "[1,400]", window, cx);
            });
        });
    }
}

#[gpui::test]
fn pane_menu_arm_preserves_marks_with_queued_input_or_a_pending_clicked_mark(
    cx: &mut TestAppContext,
) {
    for queued in [false, true] {
        let (backend, mut lines) = Backend::test_lines();
        let cx = cx.add_empty_window();
        let entity = cx.update(|_, cx| cx.new(|cx| shell_with(backend, cx)));
        cx.update(|window, cx| {
            entity.update(cx, |shell, cx| {
                let id = land_with_pending_mark(shell, &mut lines, vec![0, OUTSIDE], window, cx);
                let clicked = if queued {
                    key(shell, "invertSelection", "V", window, cx);
                    0
                } else {
                    show_outside(shell, window, cx);
                    shell.panes[0].as_mut().unwrap().pane.cursor = 1;
                    OUTSIDE
                };
                let host = shell.panes[0].as_mut().unwrap();
                assert_eq!(host.input.has_queued(), queued);
                assert_eq!(host.selected, [1]);
                pointer_frame(host, clicked, 1000);
                host.status = Default::default();
                let right = press(MouseButton::Right, 10., Modifiers::none());
                click(shell, clicked, &right, window, cx);
                let host = shell.panes[0].as_ref().unwrap();
                assert_eq!(host.pane.cursor, 1);
                assert_busy(shell);
                assert!(shell.menu.captured.is_none());
                assert_eq!(host.selected, [1]);
                assert!(host.nav.has_locating_size_marks());
                assert_eq!(host.input.has_queued(), queued);
                shell.receive(0, locate(id, "/files/outside", OUTSIDE), window, cx);
                let host = shell.panes[0].as_ref().unwrap();
                assert!(!host.row_targets_pending());
                if queued {
                    let expected: Vec<_> = (0..1000)
                        .filter(|row| ![1, OUTSIDE].contains(row))
                        .collect();
                    assert_eq!(host.selected, expected);
                } else {
                    assert_eq!(host.selected, [1, OUTSIDE]);
                }
            });
        });
    }
}

#[gpui::test]
fn selected_row_menu_and_drag_refuse_pending_targets(cx: &mut TestAppContext) {
    for waiting_on_locate in [true, false] {
        let (backend, mut lines) = Backend::test_lines();
        let cx = cx.add_empty_window();
        let entity = cx.update(|_, cx| cx.new(|cx| shell_with(backend, cx)));
        cx.update(|window, cx| {
            entity.update(cx, |shell, cx| {
                let (clicked, locate_id, count) = if waiting_on_locate {
                    let id =
                        land_with_pending_mark(shell, &mut lines, vec![0, OUTSIDE], window, cx);
                    (1, Some(id), 0)
                } else {
                    shell.view = View::List;
                    mount_listing(shell, window, cx);
                    let host = shell.panes[0].as_mut().unwrap();
                    let count = host.pane.first_count();
                    set_total(&mut host.pane, 1000);
                    host.selected = vec![0];
                    invert(shell, 3, window, cx);
                    assert_eq!(sorts(&mut lines).len(), 1);
                    key(shell, "invertSelection", "V", window, cx);
                    assert!(shell.panes[0].as_ref().unwrap().input.has_queued());
                    (0, None, count)
                };
                let host = shell.panes[0].as_mut().unwrap();
                assert!(host.row_targets_pending());
                assert_eq!(host.selected, [clicked]);
                pointer_frame(host, 0, 1000);
                let y = clicked as f32 * 24. + 10.;
                let right = press(MouseButton::Right, y, Modifiers::none());
                host.status = Default::default();
                shell.menu_pointer_open(0, &right, window, cx);
                assert!(shell.menu.captured.is_none());
                assert_busy(shell);
                let left = press(MouseButton::Left, y, Modifiers::none());
                shell.pointer_down(0, &left, window, cx);
                let host = shell.panes[0].as_mut().unwrap();
                assert_eq!(host.input.press.as_ref().unwrap().row, clicked);
                host.status = Default::default();
                assert!(!shell.begin_file_drag(0, window, cx));
                assert_busy(shell);
                assert_row_actions_refused(shell, &mut lines, cx);
                if let Some(id) = locate_id {
                    shell.receive(0, locate(id, "/files/outside", OUTSIDE), window, cx);
                } else {
                    landed(shell, 4, 1000, sorted_window(count), window, cx);
                }
                let host = shell.panes[0].as_mut().unwrap();
                assert!(!host.row_targets_pending());
                let clicked = *host.selected.first().unwrap();
                assert!(host.pane.held.row(clicked).is_some());
                pointer_frame(host, 0, 1000);
                host.status = Default::default();
                let right = press(
                    MouseButton::Right,
                    clicked as f32 * 24. + 10.,
                    Modifiers::none(),
                );
                shell.menu_pointer_open(0, &right, window, cx);
                let host = shell.panes[0].as_ref().unwrap();
                let capture = shell.menu.captured.as_ref().unwrap();
                assert_eq!(capture.cursor, clicked);
                assert_eq!(capture.rows, host.selected);
                assert!(host.status.is_empty());
            });
        });
    }
}

fn assert_busy(shell: &Shell) {
    assert_eq!(
        shell.panes[0].as_ref().unwrap().status.to_string(),
        shell.locale.catalog.tr("pane.busy")
    );
}

#[gpui::test]
fn ended_list_and_window_failures_release_queued_input(cx: &mut TestAppContext) {
    for operation in ["list", "window"] {
        let (backend, _lines) = Backend::test_lines();
        let cx = cx.add_empty_window();
        let entity = cx.update(|_, cx| cx.new(|cx| shell_with(backend, cx)));
        cx.update(|window, cx| {
            entity.update(cx, |shell, cx| {
                mount_listing(shell, window, cx);
                let host = shell.panes[0].as_mut().unwrap();
                let now = host.pane.now();
                assert!(host.pane.begin(PATH.into(), Default::default(), now));
                if operation == "window" {
                    host.pane.swap.pending.as_mut().unwrap().retained_start = Some(0);
                }
                key(shell, "cursorLast", "End", window, cx);
                assert!(shell.panes[0].as_ref().unwrap().input.has_queued());
                shell.receive(
                    0,
                    Event::Refused {
                        operation: operation.into(),
                        path: PATH.into(),
                        message: "listing unavailable".into(),
                        mode: 0,
                    },
                    window,
                    cx,
                );
                let host = shell.panes[0].as_ref().unwrap();
                assert_eq!(host.pane.state.kind, crate::pane::Kind::Error);
                assert!(!host.input.has_queued());
                assert!(!host.row_targets_pending());
            });
        });
    }
}

#[gpui::test]
fn mark_sweeps_keep_earlier_rows_and_deduplicate_later_matches(cx: &mut TestAppContext) {
    let (backend, mut lines) = Backend::test_lines();
    let cx = cx.add_empty_window();
    let entity = cx.update(|_, cx| cx.new(|cx| shell_with(backend, cx)));
    cx.update(|window, cx| {
        entity.update(cx, |shell, cx| {
            let id = land_with_pending_mark(shell, &mut lines, vec![0, OUTSIDE], window, cx);
            let host = shell.panes[0].as_ref().unwrap();
            assert_eq!(host.selected, [1]);
            show_outside(shell, window, cx);
            let host = shell.panes[0].as_mut().unwrap();
            let anchor = host.nav.anchor.as_mut().unwrap();
            assert!(anchor.apply(&mut host.pane, &mut host.selected).is_none());
            assert_eq!(host.selected, [1, OUTSIDE]);
            assert!(anchor.apply(&mut host.pane, &mut host.selected).is_none());
            let mut carried_marks = Vec::new();
            anchor.clone().finish(&mut carried_marks);
            assert_eq!(carried_marks, [1, OUTSIDE]);
            shell.receive(0, locate(id, "/files/outside", OUTSIDE), window, cx);
            assert_eq!(shell.panes[0].as_ref().unwrap().selected, [1, OUTSIDE]);
            expect_carry_rows(shell, &mut lines, "[1,400]", window, cx);
        });
    });
}
