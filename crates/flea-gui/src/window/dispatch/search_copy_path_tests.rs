//! Copy path acts on the highlighted search result while the query keeps the keyboard.
use super::super::{
    search_open_tests::answer,
    test_shell::{land, open, row, sent},
};
use crate::backend::{Backend, Event};
use gpui::{ClipboardItem, TestAppContext};

#[gpui::test]
fn search_copy_path_keeps_query_focus(cx: &mut TestAppContext) {
    let (shell, cx) = open(cx, "default");
    land(&shell, cx, "/files", vec![row("original.txt", false)], 1);
    cx.update(|window, cx| shell.update(cx, |shell, cx| window.focus(&shell.focus, cx)));
    cx.simulate_keystrokes("f s");
    answer(
        &shell,
        cx,
        1,
        vec![row("sub/first.txt", false), row("other/second.txt", false)],
    );
    cx.simulate_keystrokes("down");
    shell.read_with(cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert_eq!(host.pane.cursor, 1);
        assert!(host.search.owner.typing());
    });
    sent();
    cx.write_to_clipboard(ClipboardItem::new_string("untouched".into()));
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
        cx.read_from_clipboard()
            .and_then(|item| item.text())
            .as_deref(),
        Some("/files/other/second.txt")
    );
    shell.read_with(cx, |shell, _| {
        let owner = &shell.panes[0].as_ref().unwrap().search.owner;
        assert!(owner.typing());
        assert!(!owner.session.leaving);
        assert_eq!(owner.session.query, "s");
    });
    cx.simulate_keystrokes("z");
    shell.read_with(cx, |shell, _| {
        assert_eq!(
            shell.panes[0].as_ref().unwrap().search.owner.session.query,
            "sz"
        );
    });
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn search_copy_path_refuses_replaced_results_and_releases_the_request(cx: &mut TestAppContext) {
    let (shell, cx) = open(cx, "default");
    land(&shell, cx, "/files", vec![row("original.txt", false)], 1);
    cx.update(|window, cx| shell.update(cx, |shell, cx| window.focus(&shell.focus, cx)));
    cx.simulate_keystrokes("f s");
    answer(&shell, cx, 1, vec![row("old/result.txt", false)]);
    // Query 2 has reached the backend, but its replacement rows have not reached the window.
    cx.simulate_keystrokes("z");
    cx.run_until_parked();
    shell.read_with(cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert_eq!(host.search.owner.session.gen, 2);
        assert_eq!(host.pane.held.listing, 11);
        assert_eq!(host.pane.held.row(0).unwrap().name, "old/result.txt");
    });
    sent();
    cx.write_to_clipboard(ClipboardItem::new_string("unchanged".into()));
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
        cx.read_from_clipboard()
            .and_then(|item| item.text())
            .as_deref(),
        Some("unchanged"),
        "a stale row must not overwrite the clipboard"
    );
    shell.read_with(cx, |shell, _| {
        assert!(!shell.clipboard.board.paths_pending(0));
        assert!(shell.panes[0].as_ref().unwrap().search.owner.typing());
    });
    // Delayed replacement rows finally arrive; a new copy can resolve their current numbering.
    answer(&shell, cx, 2, vec![row("new/result.txt", false)]);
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
        cx.read_from_clipboard()
            .and_then(|item| item.text())
            .as_deref(),
        Some("/files/new/result.txt")
    );
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}
