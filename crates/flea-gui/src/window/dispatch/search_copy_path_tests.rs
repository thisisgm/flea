//! Copy path acts on the highlighted search result while the query keeps the keyboard.
use super::super::{
    search_open_tests::answer,
    test_shell::{land, open, row, sent},
};
use crate::backend::{Backend, Event};
use gpui::Platform as _;
use gpui::{ClipboardItem, TestAppContext};

#[gpui::test]
fn search_copy_path_keeps_query_focus(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(cx, "default");
    land(
        &shell,
        &mut cx,
        "/files",
        vec![row("original.txt", false)],
        1,
    );
    cx.update(|window, cx| shell.update(cx, |shell, cx| window.focus(&shell.focus, cx)));
    cx.simulate_keystrokes("f s");
    answer(
        &shell,
        &mut cx,
        1,
        vec![row("sub/first.txt", false), row("other/second.txt", false)],
    );
    cx.simulate_keystrokes("down");
    shell.read_with(&cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert_eq!(host.pane.cursor, 1);
        assert!(host.search.owner.typing());
    });
    sent();
    cx.platform().write_clipboard(
        gpui::ClipboardKind::Standard,
        ClipboardItem::new_string("untouched".into()),
    );
    cx.simulate_keystrokes("ctrl-shift-c");
    cx.run_until_parked();
    let requests = sent();
    assert!(
        requests
            .iter()
            .any(|line| line == r#"{"c":"paths","listing":11,"rows":[1]}"#),
        "Copy path resolves the highlighted result: {requests:?}"
    );
    assert!(!requests.iter().any(|line| line.contains("searchclose")));
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.receive(
                0,
                Event::Paths(vec!["/files/other/second.txt".into()]),
                window,
                cx,
            );
        });
    });
    cx.run_until_parked();
    assert_eq!(
        cx.platform()
            .read_clipboard(gpui::ClipboardKind::Standard)
            .and_then(|item| item.text())
            .as_deref(),
        Some("/files/other/second.txt")
    );
    shell.read_with(&cx, |shell, _| {
        let owner = &shell.panes[0].as_ref().unwrap().search.owner;
        assert!(owner.typing());
        assert!(!owner.session.leaving);
        assert_eq!(owner.session.query, "s");
    });
    cx.simulate_keystrokes("z");
    shell.read_with(&cx, |shell, _| {
        assert_eq!(
            shell.panes[0].as_ref().unwrap().search.owner.session.query,
            "sz"
        );
    });
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn search_copy_path_refuses_replaced_results_and_releases_the_request(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(cx, "default");
    land(
        &shell,
        &mut cx,
        "/files",
        vec![row("original.txt", false)],
        1,
    );
    cx.update(|window, cx| shell.update(cx, |shell, cx| window.focus(&shell.focus, cx)));
    cx.simulate_keystrokes("f s");
    answer(&shell, &mut cx, 1, vec![row("old/result.txt", false)]);
    // Query 2 has reached the backend, but its replacement rows have not reached the window.
    cx.simulate_keystrokes("z");
    cx.run_until_parked();
    shell.read_with(&cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert_eq!(host.search.owner.session.r#gen, 2);
        assert_eq!(host.pane.held.listing, 11);
        assert_eq!(host.pane.held.row(0).unwrap().name, "old/result.txt");
    });
    sent();
    cx.platform().write_clipboard(
        gpui::ClipboardKind::Standard,
        ClipboardItem::new_string("unchanged".into()),
    );
    cx.simulate_keystrokes("ctrl-shift-c");
    cx.run_until_parked();
    let requests = sent();
    let paths = requests
        .iter()
        .find(|line| flea::json::field_str(line, "c").as_deref() == Some("paths"))
        .expect("Copy path asks for the displayed row");
    assert_eq!(
        flea::json::field_usize(paths, "listing"),
        Some(11),
        "the request must name the displayed list, not query 2's unseen results"
    );
    // The backend has listing 12, so its existing row guard refuses the request for listing 11.
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.receive(
                0,
                Backend::test_reply_line(
                    r#"{"t":"error","where":"stale","path":"paths","msg":"the folder changed before this could run, so nothing was done"}"#,
                ),
                window,
                cx,
            );
        });
    });
    cx.run_until_parked();
    assert_eq!(
        cx.platform()
            .read_clipboard(gpui::ClipboardKind::Standard)
            .and_then(|item| item.text())
            .as_deref(),
        Some("unchanged"),
        "a stale row must not overwrite the clipboard"
    );
    shell.read_with(&cx, |shell, _| {
        assert!(!shell.clipboard.board.paths_pending(0));
        assert!(shell.panes[0].as_ref().unwrap().search.owner.typing());
    });
    // Delayed replacement rows finally arrive; a new copy can resolve their current numbering.
    answer(&shell, &mut cx, 2, vec![row("new/result.txt", false)]);
    sent();
    cx.simulate_keystrokes("ctrl-shift-c");
    cx.run_until_parked();
    assert!(sent().iter().any(|line| {
        flea::json::field_str(line, "c").as_deref() == Some("paths")
            && flea::json::field_usize(line, "listing") == Some(12)
    }));
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.receive(
                0,
                Event::Paths(vec!["/files/new/result.txt".into()]),
                window,
                cx,
            );
        });
    });
    cx.run_until_parked();
    assert_eq!(
        cx.platform()
            .read_clipboard(gpui::ClipboardKind::Standard)
            .and_then(|item| item.text())
            .as_deref(),
        Some("/files/new/result.txt")
    );
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn search_copy_and_cut_resolve_results_while_the_query_is_typing(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(cx, "default");
    land(
        &shell,
        &mut cx,
        "/files",
        vec![row("original.txt", false)],
        1,
    );
    cx.update(|window, cx| shell.update(cx, |shell, cx| window.focus(&shell.focus, cx)));
    cx.simulate_keystrokes("f s");
    answer(
        &shell,
        &mut cx,
        1,
        vec![row("sub/search.txt", false), row("other/search.txt", false)],
    );
    cx.simulate_keystrokes("home down");
    shell.update(&mut cx, |shell, _| {
        let search = &shell.panes[0].as_ref().unwrap().search.owner;
        search.entry.borrow_mut().move_to(1);
        assert!(search.entry.borrow().copyable().is_none());
    });
    sent();
    for (chord, verb) in [("ctrl-c", "copy"), ("ctrl-x", "cut")] {
        cx.simulate_keystrokes(chord);
        let lines = sent();
        assert!(
            lines
                .iter()
                .any(|line| { line.contains(r#""c":"paths""#) && line.contains(r#""rows":[1]"#) }),
            "{chord} did not resolve the highlighted result: {lines:?}"
        );
        cx.update(|window, cx| {
            shell.update(cx, |shell, cx| {
                shell.receive(
                    0,
                    Event::Paths(vec!["/files/other/search.txt".into()]),
                    window,
                    cx,
                );
            })
        });
        let lines = sent();
        assert!(
            lines.iter().any(|line| {
                flea::json::field_str(line, "c").as_deref() == Some("clipSet")
                    && flea::json::field_str(line, "op").as_deref() == Some(verb)
                    && line.contains("/files/other/search.txt")
            }),
            "{chord} did not publish the result: {lines:?}"
        );
    }
    for (chord, query) in [("ctrl-c", "s"), ("ctrl-x", "")] {
        shell.update(&mut cx, |shell, _| {
            let search = &shell.panes[0].as_ref().unwrap().search.owner;
            assert!(search.typing());
            assert_eq!(search.session.query, "s");
            let mut entry = search.entry.borrow_mut();
            entry.select_all();
            assert_eq!(entry.copyable(), Some("s"));
        });
        cx.platform().write_clipboard(
            gpui::ClipboardKind::Standard,
            ClipboardItem::new_string("sentinel".into()),
        );
        cx.simulate_keystrokes(chord);
        assert!(sent().iter().all(|line| !line.contains(r#""c":"paths""#)));
        assert_eq!(
            cx.platform()
                .read_clipboard(gpui::ClipboardKind::Standard)
                .and_then(|item| item.text())
                .as_deref(),
            Some("s"),
            "{chord} should copy the selected query text"
        );
        shell.read_with(&cx, |shell, _| {
            let search = &shell.panes[0].as_ref().unwrap().search.owner;
            assert!(search.typing());
            assert_eq!(search.session.query, query, "{chord}");
        });
    }
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn search_shift_arrows_extend_results_while_the_query_is_typing(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(cx, "default");
    land(
        &shell,
        &mut cx,
        "/files",
        vec![row("original.txt", false)],
        1,
    );
    cx.update(|window, cx| shell.update(cx, |shell, cx| window.focus(&shell.focus, cx)));
    cx.simulate_keystrokes("f s");
    answer(
        &shell,
        &mut cx,
        1,
        vec![row("sub/search.txt", false), row("other/search.txt", false)],
    );
    cx.simulate_keystrokes("home shift-down");
    shell.read_with(&cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert_eq!(host.pane.cursor, 1);
        assert_eq!(host.selected, [0, 1]);
        assert!(host.search.owner.typing());
    });
    cx.simulate_keystrokes("shift-up");
    shell.read_with(&cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert_eq!(host.pane.cursor, 0);
        assert_eq!(host.selected, [0]);
        assert!(host.search.owner.typing());
    });
    cx.update(|window, cx| {
        assert!(matches!(
            shell.read(cx).list_states(0, window, cx).cursor_edge,
            crate::controls::CursorEdge::Covered
        ));
    });
    cx.simulate_keystrokes("down");
    cx.update(|window, cx| {
        let shell = shell.read(cx);
        let host = shell.panes[0].as_ref().unwrap();
        assert_eq!(host.pane.cursor, 1);
        assert!(host.search.owner.typing());
        assert!(matches!(
            shell.list_states(0, window, cx).cursor_edge,
            crate::controls::CursorEdge::Covered
        ));
    });
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

fn click_search_result(cx: &mut TestAppContext, view: &str) {
    use super::super::test_shell::open_root_with;
    use crate::columns::geometry::Slot;
    use gpui::{point, px, Modifiers};

    let settings = format!(r#""keys":"default","view":"{view}""#);
    let (shell, mut cx) = open_root_with(cx, &settings, None);
    land(
        &shell,
        &mut cx,
        "/files",
        vec![row("original.txt", false)],
        1,
    );
    cx.simulate_keystrokes("f s");
    answer(
        &shell,
        &mut cx,
        1,
        vec![row("sub/search.txt", false), row("other/search.txt", false)],
    );
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
    });
    let position = shell.read_with(&cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(host.search.owner.typing());
        assert_ne!(host.pane.cursor, 1, "{view}");
        match view {
            "grid" => {
                let grid = host.grid.as_ref().unwrap().state.borrow();
                let tile = grid.drawn().iter().find(|tile| tile.listing == 1).unwrap();
                grid.bounds.origin
                    + point(
                        px(tile.slot.x + tile.slot.width / 2.),
                        px(tile.slot.y + tile.slot.height / 2.),
                    )
            }
            "columns" => {
                let columns = host.columns.as_ref().unwrap();
                let painter = columns.painters.get(Slot::Active).unwrap().borrow();
                let drawn = painter.drawn.as_ref().unwrap();
                drawn.bounds.origin + point(px(40.), px(drawn.row_height * 1.5))
            }
            _ => {
                let frame = host.input.frame.unwrap();
                frame.bounds.origin + point(px(40.), px(frame.row * 1.5))
            }
        }
    });
    cx.simulate_click(position, Modifiers::none());
    cx.run_until_parked();
    shell.read_with(&cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert_eq!(host.pane.cursor, 1, "{view}");
        assert!(!host.search.owner.typing(), "{view}");
        assert_eq!(host.search.owner.session.query, "s");
    });
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn list_result_press_ends_search_typing(cx: &mut TestAppContext) {
    click_search_result(cx, "list");
}

#[gpui::test]
fn grid_result_press_ends_search_typing(cx: &mut TestAppContext) {
    click_search_result(cx, "grid");
}

#[gpui::test]
fn columns_result_press_ends_search_typing(cx: &mut TestAppContext) {
    click_search_result(cx, "columns");
}
