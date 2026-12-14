use super::{
    pending::{land_with_pending_mark, pointer_frame, OUTSIDE},
    *,
};
use gpui::{point, px, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent};

fn start_band(
    shell: &mut Shell,
    modifiers: Modifiers,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> MouseUpEvent {
    let host = shell.panes[0].as_mut().unwrap();
    assert_eq!(host.selected, [1]);
    assert!(host.pane.held.row(OUTSIDE).is_none());
    host.pane.scroll_to(0.);
    pointer_frame(host, 0, 2);

    let down = MouseDownEvent {
        position: point(px(40.), px(60.)),
        button: MouseButton::Left,
        modifiers,
        click_count: 1,
        ..Default::default()
    };
    shell.pointer_down(0, &down, window, cx);
    let position = point(px(80.), px(10.));
    let drag = MouseMoveEvent {
        position,
        pressed_button: Some(MouseButton::Left),
        modifiers,
    };
    shell.pointer_move(0, &drag, true, window, cx);
    let host = shell.panes[0].as_ref().unwrap();
    let band = host.input.band.as_ref().unwrap();
    assert!(band.active);
    assert_eq!(band.additive, modifiers.control);
    assert_eq!(band.shift, modifiers.shift);
    assert_eq!(host.selected, [0, 1]);

    MouseUpEvent {
        position,
        button: MouseButton::Left,
        click_count: 1,
        modifiers,
    }
}

fn assert_marks(shell: &Shell, expected: &[usize], pending: bool) {
    let host = shell.panes[0].as_ref().unwrap();
    assert_eq!(host.selected, expected);
    assert_eq!(host.nav.has_locating_size_marks(), pending);
}

#[gpui::test]
fn modified_bands_keep_pending_marks_in_either_reply_order(cx: &mut TestAppContext) {
    let ctrl = Modifiers {
        control: true,
        ..Modifiers::none()
    };
    let shift = Modifiers {
        shift: true,
        ..Modifiers::none()
    };
    for modifiers in [ctrl, shift] {
        for reply_before_release in [true, false] {
            let (backend, mut lines) = Backend::test_lines();
            let cx = cx.add_empty_window();
            let entity = cx.update(|_, cx| cx.new(|cx| shell_with(backend, cx)));
            cx.update(|window, cx| {
                entity.update(cx, |shell, cx| {
                    let id =
                        land_with_pending_mark(shell, &mut lines, vec![0, OUTSIDE], window, cx);
                    let reply = || locate(id, "/files/outside", OUTSIDE);
                    let up = start_band(shell, modifiers, window, cx);
                    assert_marks(shell, &[0, 1], true);

                    if reply_before_release {
                        shell.receive(0, reply(), window, cx);
                        assert_marks(shell, &[0, 1, OUTSIDE], false);
                    }
                    shell.pointer_up(0, &up, window, cx);
                    if !reply_before_release {
                        assert_marks(shell, &[0, 1], true);
                        shell.receive(0, reply(), window, cx);
                    }
                    assert_marks(shell, &[0, 1, OUTSIDE], false);
                });
            });
        }
    }
}

#[gpui::test]
fn replacement_band_discards_pending_marks_in_either_reply_order(cx: &mut TestAppContext) {
    for reply_before_release in [true, false] {
        let (backend, mut lines) = Backend::test_lines();
        let cx = cx.add_empty_window();
        let entity = cx.update(|_, cx| cx.new(|cx| shell_with(backend, cx)));
        cx.update(|window, cx| {
            entity.update(cx, |shell, cx| {
                let id = land_with_pending_mark(shell, &mut lines, vec![0, OUTSIDE], window, cx);
                let reply = || locate(id, "/files/outside", OUTSIDE);
                let up = start_band(shell, Modifiers::none(), window, cx);
                assert_marks(shell, &[0, 1], true);

                if reply_before_release {
                    shell.receive(0, reply(), window, cx);
                    assert_marks(shell, &[0, 1], false);
                }
                shell.pointer_up(0, &up, window, cx);
                assert_marks(shell, &[0, 1], false);
                if !reply_before_release {
                    shell.receive(0, reply(), window, cx);
                    assert_marks(shell, &[0, 1], false);
                }
            });
        });
    }
}

#[gpui::test]
fn escape_restores_replacement_band_marks_in_either_reply_order(cx: &mut TestAppContext) {
    for reply_before_escape in [true, false] {
        let (backend, mut lines) = Backend::test_lines();
        let cx = cx.add_empty_window();
        let entity = cx.update(|_, cx| cx.new(|cx| shell_with(backend, cx)));
        cx.update(|window, cx| {
            entity.update(cx, |shell, cx| {
                let id = land_with_pending_mark(shell, &mut lines, vec![0, OUTSIDE], window, cx);
                let reply = || locate(id, "/files/outside", OUTSIDE);
                start_band(shell, Modifiers::none(), window, cx);
                assert_marks(shell, &[0, 1], true);

                if reply_before_escape {
                    shell.receive(0, reply(), window, cx);
                    assert_marks(shell, &[0, 1], false);
                }
                key(shell, "escape", "Escape", window, cx);
                assert!(shell.panes[0].as_ref().unwrap().input.band.is_none());
                if !reply_before_escape {
                    assert_marks(shell, &[1], true);
                    shell.receive(0, reply(), window, cx);
                }
                assert_marks(shell, &[1, OUTSIDE], false);
            });
        });
    }
}
