use super::{
    pending::{land_with_pending_mark, pointer_frame, OUTSIDE},
    *,
};
use gpui::{point, px, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent};
use std::rc::Rc;

fn press_ground(
    shell: &mut Shell,
    modifiers: Modifiers,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> MouseUpEvent {
    let host = shell.panes[0].as_mut().unwrap();
    assert!(host.pane.held.row(OUTSIDE).is_none());
    host.pane.scroll_to(0.);
    pointer_frame(host, 0, 2);
    host.input.set_shown(Some(Rc::from([0])));

    let position = point(px(40.), px(60.));
    let down = MouseDownEvent {
        position,
        button: MouseButton::Left,
        modifiers,
        click_count: 1,
        ..Default::default()
    };
    shell.pointer_down(0, &down, window, cx);
    let up = MouseUpEvent {
        position: point(px(44.), px(60.)),
        button: MouseButton::Left,
        click_count: 1,
        modifiers,
    };
    move_band(shell, &up, window, cx);
    let band = shell.panes[0]
        .as_ref()
        .unwrap()
        .input
        .band
        .as_ref()
        .unwrap();
    assert!(!band.active);
    assert_eq!(band.modifiers, modifiers);
    up
}

fn move_band(shell: &mut Shell, up: &MouseUpEvent, window: &mut Window, cx: &mut Context<Shell>) {
    let drag = MouseMoveEvent {
        position: up.position,
        pressed_button: Some(up.button),
        modifiers: up.modifiers,
    };
    shell.pointer_move(0, &drag, true, window, cx);
}

fn activate_band(
    shell: &mut Shell,
    up: &mut MouseUpEvent,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    up.position = point(px(80.), px(10.));
    move_band(shell, up, window, cx);
    assert!(
        shell.panes[0]
            .as_ref()
            .unwrap()
            .input
            .band
            .as_ref()
            .unwrap()
            .active
    );
}

fn assert_marks(shell: &Shell, expected: &[usize], pending: bool) {
    let host = shell.panes[0].as_ref().unwrap();
    assert_eq!(host.selected, expected);
    assert_eq!(host.nav.has_locating_size_marks(), pending);
}

fn escape_band(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    key(shell, "escape", "Escape", window, cx);
    assert!(shell.panes[0].as_ref().unwrap().input.band.is_none());
}

fn with_pending_mark(
    cx: &mut TestAppContext,
    test: impl FnOnce(&mut Shell, u64, &mut Window, &mut Context<Shell>),
) {
    let (backend, mut lines) = Backend::test_lines();
    let mut cx = cx.add_empty_window();
    let entity = cx.update(|_, cx| cx.new(|cx| shell_with(backend, cx)));
    cx.update(|window, cx| {
        entity.update(cx, |shell, cx| {
            let id = land_with_pending_mark(shell, &mut lines, vec![0, OUTSIDE], window, cx);
            assert_marks(shell, &[1], true);
            test(shell, id, window, cx);
        });
    });
}

#[gpui::test]
fn band_reply_before_activation_updates_the_snapshot(cx: &mut TestAppContext) {
    let ctrl = Modifiers {
        control: true,
        ..Modifiers::none()
    };
    for (modifiers, cancel, expected) in [
        (ctrl, false, &[0, 1, OUTSIDE][..]),
        (Modifiers::none(), true, &[1, OUTSIDE][..]),
        (Modifiers::none(), false, &[0][..]),
    ] {
        with_pending_mark(cx, |shell, id, window, cx| {
            let mut up = press_ground(shell, modifiers, window, cx);
            shell.receive(0, locate(id, "/files/outside", OUTSIDE), window, cx);
            assert_marks(shell, &[1, OUTSIDE], false);
            activate_band(shell, &mut up, window, cx);
            if cancel {
                escape_band(shell, window, cx);
            } else {
                shell.pointer_up(0, &up, window, cx);
            }
            assert_marks(shell, expected, false);
        });
    }
}

#[gpui::test]
fn ctrl_band_keeps_pending_marks_on_release_and_escape(cx: &mut TestAppContext) {
    let ctrl = Modifiers {
        control: true,
        ..Modifiers::none()
    };
    for reply_early in [true, false] {
        for cancel in [false, true] {
            with_pending_mark(cx, |shell, id, window, cx| {
                let reply = || locate(id, "/files/outside", OUTSIDE);
                let mut up = press_ground(shell, ctrl, window, cx);
                activate_band(shell, &mut up, window, cx);
                assert_marks(shell, &[0, 1], true);
                if reply_early {
                    shell.receive(0, reply(), window, cx);
                    assert_marks(shell, &[0, 1, OUTSIDE], false);
                    if !cancel {
                        let host = shell.panes[0].as_mut().unwrap();
                        host.input.set_shown(Some(Rc::from([0])));
                        move_band(shell, &up, window, cx);
                        assert_marks(shell, &[0, 1, OUTSIDE], false);
                    }
                }
                let (before_reply, expected) = if cancel {
                    escape_band(shell, window, cx);
                    (&[1][..], &[1, OUTSIDE][..])
                } else {
                    shell.pointer_up(0, &up, window, cx);
                    (&[0, 1][..], &[0, 1, OUTSIDE][..])
                };
                if !reply_early {
                    assert_marks(shell, before_reply, true);
                    shell.receive(0, reply(), window, cx);
                }
                assert_marks(shell, expected, false);
            });
        }
    }
}

#[gpui::test]
fn replacement_bands_discard_pending_marks_on_release_and_restore_on_escape(
    cx: &mut TestAppContext,
) {
    let shift = Modifiers {
        shift: true,
        ..Modifiers::none()
    };
    for modifiers in [Modifiers::none(), shift] {
        for reply_early in [true, false] {
            for cancel in [false, true] {
                with_pending_mark(cx, |shell, id, window, cx| {
                    let reply = || locate(id, "/files/outside", OUTSIDE);
                    let mut up = press_ground(shell, modifiers, window, cx);
                    activate_band(shell, &mut up, window, cx);
                    assert_marks(shell, &[0], true);
                    if reply_early {
                        shell.receive(0, reply(), window, cx);
                        assert_marks(shell, &[0], false);
                    }
                    if cancel {
                        escape_band(shell, window, cx);
                        if !reply_early {
                            assert_marks(shell, &[1], true);
                            shell.receive(0, reply(), window, cx);
                        }
                        assert_marks(shell, &[1, OUTSIDE], false);
                    } else {
                        shell.pointer_up(0, &up, window, cx);
                        assert_marks(shell, &[0], false);
                        if !reply_early {
                            shell.receive(0, reply(), window, cx);
                            assert_marks(shell, &[0], false);
                        }
                    }
                });
            }
        }
    }
}

#[gpui::test]
fn shift_ground_tap_keeps_pending_marks_in_either_reply_order(cx: &mut TestAppContext) {
    let shift = Modifiers {
        shift: true,
        ..Modifiers::none()
    };
    for reply_early in [true, false] {
        with_pending_mark(cx, |shell, id, window, cx| {
            let reply = || locate(id, "/files/outside", OUTSIDE);
            let up = press_ground(shell, shift, window, cx);
            if reply_early {
                shell.receive(0, reply(), window, cx);
                assert_marks(shell, &[1, OUTSIDE], false);
            }
            shell.pointer_up(0, &up, window, cx);
            if !reply_early {
                assert_marks(shell, &[1], true);
                shell.receive(0, reply(), window, cx);
            }
            assert_marks(shell, &[1, OUTSIDE], false);
        });
    }
}

#[gpui::test]
fn replacement_band_does_not_promote_a_located_lone_mark(cx: &mut TestAppContext) {
    let (backend, mut lines) = Backend::test_lines();
    let mut cx = cx.add_empty_window();
    let entity = cx.update(|_, cx| cx.new(|cx| shell_with(backend, cx)));
    cx.update(|window, cx| {
        entity.update(cx, |shell, cx| {
            let id = land_with_pending_mark(shell, &mut lines, vec![OUTSIDE], window, cx);
            assert_marks(shell, &[], true);
            let mut up = press_ground(shell, Modifiers::none(), window, cx);
            let host = shell.panes[0].as_mut().unwrap();
            host.input.set_shown(Some(Rc::from([OUTSIDE])));
            activate_band(shell, &mut up, window, cx);
            assert_marks(shell, &[OUTSIDE], true);
            shell.receive(0, locate(id, "/files/outside", OUTSIDE), window, cx);
            assert_marks(shell, &[OUTSIDE], false);
            let host = shell.panes[0].as_ref().unwrap();
            assert!(!host.input.selection.is_lone());
            assert_eq!(host.nav.lone_mark, None);
        });
    });
}

#[path = "sizes_band_locate_regression_tests.rs"]
mod locate_regressions;

#[path = "sizes_reload_locate_tests.rs"]
mod reload_locate;
