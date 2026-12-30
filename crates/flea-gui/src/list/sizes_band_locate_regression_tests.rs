use super::*;

const PRE_LOCATE_CURSOR: usize = OUTSIDE + 1;

#[gpui::test]
fn reload_reissues_pending_size_mark_locate(cx: &mut TestAppContext) {
    for (marked, held, expected) in [
        (vec![OUTSIDE], &[][..], &[OUTSIDE][..]),
        (vec![0, OUTSIDE], &[1][..], &[1, OUTSIDE][..]),
    ] {
        let (backend, mut lines) = Backend::test_lines();
        let mut cx = cx.add_empty_window();
        let entity = cx.update(|_, cx| cx.new(|cx| shell_with(backend, cx)));
        cx.update(|window, cx| {
            entity.update(cx, |shell, cx| {
                let old_id = land_with_pending_mark(shell, &mut lines, marked, window, cx);
                assert_marks(shell, held, true);
                let count = shell.panes[0].as_ref().unwrap().pane.first_count();

                key(shell, "reload", "F5", window, cx);
                assert_eq!(commands(&mut lines, "list").len(), 1);
                landed(shell, 5, 1000, sorted_window(count), window, cx);
                let wire = commands(&mut lines, "locate");
                assert_eq!(wire.len(), 1, "reload must locate the offscreen mark again");
                assert_eq!(
                    wire[0].get("paths").and_then(Json::as_array),
                    Some([Json::Str("/files/outside".into())].as_slice())
                );
                let new_id = id(&wire[0]);
                assert_ne!(old_id, new_id);

                shell.receive(0, locate(old_id, "/files/outside", OUTSIDE + 1), window, cx);
                let host = shell.panes[0].as_ref().unwrap();
                assert!(host.nav.has_pending_locate());
                assert!(host.selected.iter().all(|&row| row < OUTSIDE));

                shell.receive(0, locate(new_id, "/files/outside", OUTSIDE), window, cx);
                let host = shell.panes[0].as_ref().unwrap();
                assert_eq!(host.selected, expected);
                assert!(!host.nav.has_pending_locate());
                assert!(!host.input.selection.is_lone());
            });
        });
    }
}

#[gpui::test]
fn reload_targets_the_cursor_still_owed_by_a_size_locate(cx: &mut TestAppContext) {
    let (backend, mut lines) = Backend::test_lines();
    let mut cx = cx.add_empty_window();
    let entity = cx.update(|_, cx| cx.new(|cx| shell_with(backend, cx)));
    cx.update(|window, cx| {
        entity.update(cx, |shell, cx| {
            mount_listing(shell, window, cx);
            let host = shell.panes[0].as_mut().unwrap();
            let count = host.pane.first_count();
            set_total(&mut host.pane, 1000);
            host.pane.cursor = PRE_LOCATE_CURSOR;
            host.input
                .selection
                .only(&mut host.selected, PRE_LOCATE_CURSOR);
            invert(shell, 3, window, cx);
            assert_eq!(paths_before_sort(&mut lines).len(), 1);
            shell.receive(0, Event::Paths(vec!["/files/outside".into()]), window, cx);
            assert_eq!(sorts(&mut lines).len(), 1);
            landed(shell, 4, 1000, sorted_window(count), window, cx);
            let wire = commands(&mut lines, "locate");
            assert_eq!(wire.len(), 1);
            assert_marks(shell, &[], true);
            let host = shell.panes[0].as_ref().unwrap();
            assert!(host.nav.anchor.as_ref().unwrap().lone);
            assert!(!host.input.selection.is_lone());

            key(shell, "reload", "F5", window, cx);
            let lists = commands(&mut lines, "list");
            assert_eq!(lists.len(), 1);
            assert_eq!(
                lists[0].get("select").and_then(Json::as_str),
                Some("/files/outside")
            );
            let mut rows = sorted_window(count);
            rows[2].name = "outside".into();
            landed(shell, 5, 1000, rows, window, cx);
            shell.receive(
                0,
                locate(id(&wire[0]), "/files/outside", OUTSIDE),
                window,
                cx,
            );
            let host = shell.panes[0].as_ref().unwrap();
            assert_eq!(host.pane.cursor, 2);
            assert_eq!(host.selected, [2]);
            assert!(!host.nav.has_pending_locate());
            assert!(!host.input.selection.is_lone());
        });
    });
}

#[gpui::test]
fn ordinary_refresh_keeps_held_marks_during_ctrl_ground_input(cx: &mut TestAppContext) {
    let ctrl = Modifiers {
        control: true,
        ..Modifiers::none()
    };
    for ok in [true, false] {
        let expected = if ok { &[1, OUTSIDE][..] } else { &[1][..] };
        for reply_during_band in [false, true] {
            for drag in [false, true] {
                with_refresh(cx, |shell, id, window, cx| {
                    let mut reply = locate(id, "/files/outside", OUTSIDE);
                    let Event::Located(located) = &mut reply else {
                        unreachable!();
                    };
                    located.ok = ok;
                    let mut reply = Some(reply);
                    if !reply_during_band {
                        shell.receive(0, reply.take().unwrap(), window, cx);
                    }
                    let mut up = press_ground(shell, ctrl, window, cx);
                    if drag {
                        activate_band(shell, &mut up, window, cx);
                    }
                    if let Some(reply) = reply {
                        shell.receive(0, reply, window, cx);
                    }
                    if drag {
                        assert_eq!(shell.panes[0].as_ref().unwrap().selected[0], 0);
                        assert_eq!(&shell.panes[0].as_ref().unwrap().selected[1..], expected);
                        escape_band(shell, window, cx);
                    } else {
                        shell.pointer_up(0, &up, window, cx);
                    }
                    let host = shell.panes[0].as_ref().unwrap();
                    assert_eq!(host.selected, expected);
                    assert!(!host.nav.has_pending_locate());
                });
            }
        }
    }
}

#[gpui::test]
fn ordinary_refresh_keeps_located_marks_only_on_replacement_band_escape(cx: &mut TestAppContext) {
    for ok in [true, false] {
        for cancel in [true, false] {
            with_refresh(cx, |shell, id, window, cx| {
                let mut up = press_ground(shell, Modifiers::none(), window, cx);
                activate_band(shell, &mut up, window, cx);
                let host = shell.panes[0].as_ref().unwrap();
                assert!(host.input.band.as_ref().unwrap().replacing());
                assert_eq!(host.selected, [0]);
                assert!(host.nav.has_pending_locate());

                let Event::Located(mut reply) = locate(id, "/files/outside", OUTSIDE) else {
                    unreachable!();
                };
                reply.ok = ok;
                shell.receive(0, Event::Located(reply), window, cx);
                let host = shell.panes[0].as_ref().unwrap();
                assert!(!host.nav.has_pending_locate());
                assert_eq!(host.selected, [0]);

                let expected = match (cancel, ok) {
                    (true, true) => &[1, OUTSIDE][..],
                    (true, false) => &[1][..],
                    (false, _) => &[0][..],
                };
                if cancel {
                    escape_band(shell, window, cx);
                } else {
                    shell.pointer_up(0, &up, window, cx);
                }
                let host = shell.panes[0].as_ref().unwrap();
                assert!(host.input.band.is_none());
                assert_eq!(host.selected, expected);
            });
        }
    }
}

fn with_refresh(
    cx: &mut TestAppContext,
    test: impl FnOnce(&mut Shell, u64, &mut Window, &mut Context<Shell>),
) {
    let (backend, mut lines) = Backend::test_lines();
    let mut cx = cx.add_empty_window();
    let entity = cx.update(|_, cx| cx.new(|cx| shell_with(backend, cx)));
    cx.update(|window, cx| {
        entity.update(cx, |shell, cx| {
            mount_listing(shell, window, cx);
            let host = shell.panes[0].as_mut().unwrap();
            let count = host.pane.first_count();
            set_total(&mut host.pane, 1000);
            *host.selected = vec![0, OUTSIDE];
            assert_eq!(shell.step(0, Step::Reload, window, cx), Ok(true));
            assert_eq!(commands(&mut lines, "paths").len(), 1);
            shell.receive(0, Event::Paths(vec!["/files/outside".into()]), window, cx);
            assert_eq!(commands(&mut lines, "list").len(), 1);
            landed(shell, 4, 1000, sorted_window(count), window, cx);
            let wire = commands(&mut lines, "locate");
            assert_eq!(wire.len(), 1);
            let host = shell.panes[0].as_ref().unwrap();
            assert!(host.nav.has_pending_locate());
            assert!(!host.nav.size_sort_locating());
            assert!(host.selected.is_empty());
            test(shell, id(&wire[0]), window, cx);
        });
    });
}

fn with_lone_sort_band(
    cx: &mut TestAppContext,
    reply_before_activation: bool,
    test: impl FnOnce(&mut Shell, &MouseUpEvent, &mut Window, &mut Context<Shell>),
) {
    let (backend, mut lines) = Backend::test_lines();
    let mut cx = cx.add_empty_window();
    let entity = cx.update(|_, cx| cx.new(|cx| shell_with(backend, cx)));
    cx.update(|window, cx| {
        entity.update(cx, |shell, cx| {
            mount_listing(shell, window, cx);
            let host = shell.panes[0].as_mut().unwrap();
            let count = host.pane.first_count();
            set_total(&mut host.pane, 1000);
            host.pane.cursor = PRE_LOCATE_CURSOR;
            host.input
                .selection
                .only(&mut host.selected, PRE_LOCATE_CURSOR);
            assert!(host.input.selection.is_lone());
            assert!(host.pane.held.row(PRE_LOCATE_CURSOR).is_none());

            invert(shell, 3, window, cx);
            assert_eq!(paths_before_sort(&mut lines).len(), 1);
            shell.receive(0, Event::Paths(vec!["/files/outside".into()]), window, cx);
            assert_eq!(sorts(&mut lines).len(), 1);
            landed(shell, 4, 1000, sorted_window(count), window, cx);
            let wire = commands(&mut lines, "locate");
            assert_eq!(wire.len(), 1);
            assert_marks(shell, &[], true);
            let host = shell.panes[0].as_ref().unwrap();
            assert_eq!(host.pane.cursor, PRE_LOCATE_CURSOR);
            assert!(host.nav.anchor.as_ref().unwrap().lone);

            let mut up = press_ground(shell, Modifiers::none(), window, cx);
            let reply = locate(id(&wire[0]), "/files/outside", OUTSIDE);
            if reply_before_activation {
                shell.receive(0, reply, window, cx);
                assert_marks(shell, &[OUTSIDE], false);
                assert!(shell.panes[0].as_ref().unwrap().input.selection.is_lone());
                activate_band(shell, &mut up, window, cx);
            } else {
                activate_band(shell, &mut up, window, cx);
                assert_marks(shell, &[0], true);
                shell.receive(0, reply, window, cx);
            }
            assert_marks(shell, &[0], false);
            assert_eq!(shell.panes[0].as_ref().unwrap().pane.cursor, OUTSIDE);
            test(shell, &up, window, cx);
        });
    });
}

#[gpui::test]
fn unchanged_replacement_band_motion_skips_selection_comparison(cx: &mut TestAppContext) {
    with_lone_sort_band(cx, true, |shell, up, window, cx| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(!host.input.selection.is_lone());
        let band = host.input.band.as_ref().unwrap();
        assert!(band.replacing());
        let cells = band.cells.unwrap();
        let snapshot = host.input.selection.snapshot.clone().unwrap();
        assert_eq!(snapshot.as_ref(), [0]);

        let mut up = up.clone();
        up.position.x += px(1.);
        move_band(shell, &up, window, cx);
        let host = shell.panes[0].as_mut().unwrap();
        assert_eq!(host.input.band.as_ref().unwrap().cells, Some(cells));
        assert!(Rc::ptr_eq(
            host.input.selection.snapshot.as_ref().unwrap(),
            &snapshot
        ));

        // A different snapshot makes any call to Selection::changed observable.
        let probe: Rc<[usize]> = Rc::from([OUTSIDE]);
        host.input.selection.snapshot = Some(Rc::clone(&probe));
        up.position.x += px(1.);
        move_band(shell, &up, window, cx);
        let host = shell.panes[0].as_mut().unwrap();
        assert_eq!(host.input.band.as_ref().unwrap().cells, Some(cells));
        assert_eq!(host.selected, [0]);
        assert!(Rc::ptr_eq(
            host.input.selection.snapshot.as_ref().unwrap(),
            &probe
        ));
        host.input.selection.snapshot = Some(snapshot);
    });
}

#[gpui::test]
fn replacement_band_commit_keeps_its_row_fixed_after_a_lone_locate(cx: &mut TestAppContext) {
    for early in [false, true] {
        with_lone_sort_band(cx, early, |shell, up, window, cx| {
            shell.pointer_up(0, up, window, cx);
            let host = shell.panes[0].as_mut().unwrap();
            assert_eq!(host.selected, [0]);
            assert!(!host.input.selection.is_lone());
            assert_eq!(host.pane.cursor, 0);
            let total = host.pane.held.total;
            pointer_frame(host, 0, total);
            host.input.set_shown(None);
            key(shell, "cursorDown", "Down", window, cx);
            let host = shell.panes[0].as_ref().unwrap();
            assert_eq!(host.pane.cursor, 1);
            assert_eq!(host.selected, [0]);
        });
    }
}

#[gpui::test]
fn replacement_band_escape_restores_lone_mark_and_relocated_cursor(cx: &mut TestAppContext) {
    for early in [false, true] {
        with_lone_sort_band(cx, early, |shell, _, window, cx| {
            escape_band(shell, window, cx);
            let host = shell.panes[0].as_mut().unwrap();
            assert_eq!(host.pane.cursor, OUTSIDE);
            assert_eq!(host.selected, [OUTSIDE]);
            assert!(host.input.selection.is_lone());
            let total = host.pane.held.total;
            pointer_frame(host, 0, total);
            host.input.set_shown(None);

            key(shell, "cursorDown", "Down", window, cx);
            let host = shell.panes[0].as_ref().unwrap();
            assert_eq!(host.pane.cursor, OUTSIDE + 1);
            assert_eq!(host.selected, [OUTSIDE + 1]);
            assert!(host.input.selection.is_lone());
        });
    }
}
