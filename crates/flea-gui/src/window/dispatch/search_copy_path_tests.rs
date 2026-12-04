//! Copy path acts on the highlighted search result while the query keeps the keyboard.
use super::super::{
    search_open_tests::answer,
    test_shell::{land, open, row, sent},
};
use crate::backend::Event;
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
            .any(|line| line == r#"{"c":"paths","rows":[1]}"#),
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
