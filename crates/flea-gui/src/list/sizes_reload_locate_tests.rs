use super::*;

fn locate_for_paths(lines: &mut impl FnMut() -> Option<String>, paths: &[&str]) -> u64 {
    let wire = commands(lines, "locate");
    assert_eq!(wire.len(), 1);
    let paths: Vec<_> = paths.iter().map(|&path| Json::Str(path.into())).collect();
    assert_eq!(
        wire[0].get("paths").and_then(Json::as_array),
        Some(paths.as_slice())
    );
    id(&wire[0])
}

#[gpui::test]
fn second_reload_keeps_held_and_offscreen_marks_until_its_own_locate(cx: &mut TestAppContext) {
    for (marked, expected) in [
        (vec![OUTSIDE], &[OUTSIDE][..]),
        (vec![0, OUTSIDE], &[2, OUTSIDE][..]),
    ] {
        let (backend, mut lines) = Backend::test_lines();
        let mut cx = cx.add_empty_window();
        let entity = cx.update(|_, cx| cx.new(|cx| shell_with(backend, cx)));
        cx.update(|window, cx| {
            entity.update(cx, |shell, cx| {
                let old_id = land_with_pending_mark(shell, &mut lines, marked, window, cx);
                let count = shell.panes[0].as_ref().unwrap().pane.first_count();

                key(shell, "reload", "F5", window, cx);
                assert_eq!(commands(&mut lines, "list").len(), 1);
                landed(shell, 5, 1000, sorted_window(count), window, cx);
                let id1 = locate_for_paths(&mut lines, &["/files/outside"]);
                assert!(shell.panes[0].as_ref().unwrap().selected.is_empty());

                key(shell, "reload", "F5", window, cx);
                assert_eq!(commands(&mut lines, "list").len(), 1);
                let mut rows = sorted_window(count);
                rows.swap(1, 2);
                landed(shell, 6, 1000, rows, window, cx);
                let id2 = locate_for_paths(&mut lines, &["/files/outside"]);
                assert_ne!(old_id, id1);
                assert_ne!(old_id, id2);
                assert_ne!(id1, id2);

                for stale in [old_id, id1] {
                    shell.receive(0, locate(stale, "/files/outside", OUTSIDE + 1), window, cx);
                    let host = shell.panes[0].as_ref().unwrap();
                    assert!(host.selected.is_empty());
                    assert_eq!(host.nav.anchor.as_ref().unwrap().locate, Some(id2));
                }
                shell.receive(0, locate(id2, "/files/outside", OUTSIDE), window, cx);
                let host = shell.panes[0].as_ref().unwrap();
                assert_eq!(host.selected, expected);
                assert!(!host.nav.has_pending_locate());
            });
        });
    }
}

#[gpui::test]
fn reload_paths_keep_named_marks_with_colliding_indices(cx: &mut TestAppContext) {
    let (backend, mut lines) = Backend::test_lines();
    let mut cx = cx.add_empty_window();
    let entity = cx.update(|_, cx| cx.new(|cx| shell_with(backend, cx)));
    cx.update(|window, cx| {
        entity.update(cx, |shell, cx| {
            land_with_pending_mark(shell, &mut lines, vec![OUTSIDE], window, cx);
            let host = shell.panes[0].as_mut().unwrap();
            let count = host.pane.first_count();
            let pending = &host.nav.anchor.as_ref().unwrap().marks[0];
            assert_eq!(pending.index, OUTSIDE);
            assert_eq!(pending.name.as_deref(), Some("outside"));
            assert!(host.pane.held.row(OUTSIDE).is_none());
            host.selected.push(OUTSIDE);

            key(shell, "reload", "F5", window, cx);
            let paths = commands(&mut lines, "paths");
            assert_eq!(paths.len(), 1);
            assert_eq!(
                paths[0].get("rows").and_then(Json::as_array),
                Some([Json::Num(OUTSIDE.to_string())].as_slice())
            );
            shell.receive(0, Event::Paths(vec!["/files/post-sort".into()]), window, cx);
            assert_eq!(commands(&mut lines, "list").len(), 1);
            let host = shell.panes[0].as_ref().unwrap();
            let marks = &host.nav.anchor.as_ref().unwrap().marks;
            assert_eq!(marks.len(), 2);
            assert_eq!(marks[0].name.as_deref(), Some("post-sort"));
            assert_eq!(marks[1].name.as_deref(), Some("outside"));

            landed(shell, 5, 1000, sorted_window(count), window, cx);
            let fresh = locate_for_paths(&mut lines, &["/files/post-sort", "/files/outside"]);
            let Event::Located(mut reply) = locate(fresh, "/files/outside", OUTSIDE + 1) else {
                unreachable!();
            };
            reply.matches.push(("/files/post-sort".into(), OUTSIDE));
            shell.receive(0, Event::Located(reply), window, cx);
            let host = shell.panes[0].as_ref().unwrap();
            assert_eq!(host.selected, [OUTSIDE, OUTSIDE + 1]);
            assert!(!host.nav.has_pending_locate());
        });
    });
}

#[gpui::test]
fn reread_carries_only_a_live_locate_for_the_same_path_without_select(cx: &mut TestAppContext) {
    for (other_path, select, no_id, done) in [
        (true, false, false, false),
        (false, true, false, false),
        (false, false, true, false),
        (false, false, false, true),
    ] {
        let (backend, mut lines) = Backend::test_lines();
        let mut cx = cx.add_empty_window();
        let entity = cx.update(|_, cx| cx.new(|cx| shell_with(backend, cx)));
        cx.update(|window, cx| {
            entity.update(cx, |shell, cx| {
                land_with_pending_mark(shell, &mut lines, vec![OUTSIDE], window, cx);
                let host = shell.panes[0].as_mut().unwrap();
                let old = host.nav.anchor.as_mut().unwrap();
                if other_path {
                    old.path = "/other".into();
                }
                if no_id {
                    old.locate = None;
                }
                old.locate_done = done;
                assert!(host
                    .nav
                    .reread(&mut host.pane, &host.selected, false, select));
                let next = host.nav.anchor.as_ref().unwrap();
                assert!(next.marks.is_empty());
                assert!(!next.had_marks);
                assert!(!next.lone);
            });
        });
    }
}
