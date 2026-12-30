//! An open asked from one folder is also drawn by a listing of a folder inside it.
use super::*;
use flea::protocol::Reply;

/// /files with B open and B/A closed in it.
fn b_open() -> Vec<flea::protocol::RowFacts> {
    let mut rows = opened();
    let mut inner = row("B/A", true);
    inner.depth = 1;
    rows.insert(2, inner);
    rows
}

/// /files/B, where A is the folder asked to open from /files.
fn inside_b(open: bool) -> Vec<flea::protocol::RowFacts> {
    let mut folder = row("A", true);
    folder.open = open;
    let mut rows = vec![folder];
    if open {
        let mut child = row("A/late.txt", false);
        child.depth = 1;
        rows.push(child);
    }
    rows.push(row("child.txt", false));
    rows
}

pub(super) fn go(shell: &Entity<Shell>, cx: &mut VisualTestContext, path: &str) {
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let step = crate::window::navigate::Step::Open(path.into());
            shell.step(0, step, window, cx).unwrap();
        })
    });
}

/// B/A asked to open from /files as listing 1, and /files/B opened before the answer.
fn open_inside_b(cx: &mut TestAppContext) -> (Entity<Shell>, VisualTestContext) {
    let (shell, mut cx) = open_root(cx, "default");
    land(&shell, &mut cx, "/files", b_open(), 1);
    sent();
    click_mark(&shell, &mut cx, 2);
    let lines = sent();
    assert!(
        outlines(&lines)[0].contains(r#""rows":[2],"open":true"#),
        "{lines:?}"
    );
    go(&shell, &mut cx, "/files/B");
    sent();
    (shell, cx)
}

#[gpui::test]
fn outline_off_lists_a_nested_folder_on_its_way_again(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_inside_b(cx);
    set_in_place(&shell, &mut cx, false);
    let lines = sent();
    let asked = undo_then_list(&lines);
    assert_eq!(asked.len(), 2, "the undo, then /files/B again: {lines:?}");
    assert_eq!(asked[0], UNDO);
    assert_eq!(
        flea::json::field_str(asked[1], "path").as_deref(),
        Some("/files/B")
    );

    // /files/B was read before the undo, so its first answer still holds A open.
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let rows = inside_b(true);
            let listed = Reply::Listed {
                path: "/files/B".into(),
                total: rows.len(),
            };
            let rows = Reply::Rows {
                start: 0,
                rows,
                listing: 3,
            };
            for reply in [listed, rows] {
                shell.receive(0, BackendEvent::Reply(reply), window, cx);
            }
        })
    });
    cx.run_until_parked();
    shell.read_with(&cx, |shell, _| {
        let pane = &shell.panes[0].as_ref().unwrap().pane;
        assert!(pane.busy() && pane.path() == "/files", "A is never drawn");
    });
    undone(&shell, &mut cx, 0);
    land(&shell, &mut cx, "/files/B", inside_b(false), 4);
    assert!(open_rows(&shell, &mut cx, 0).is_empty());

    sent();
    key(&mut cx, "f5");
    let lines = sent();
    let asked = undo_then_list(&lines);
    assert_eq!(asked.len(), 1, "a refresh is a plain list: {lines:?}");
    land(&shell, &mut cx, "/files/B", inside_b(false), 5);
    assert!(open_rows(&shell, &mut cx, 0).is_empty());

    go(&shell, &mut cx, "/files");
    land(&shell, &mut cx, "/files", b_open(), 6);
    assert_eq!(open_rows(&shell, &mut cx, 0), ["B"]);
    sent();
    click_mark(&shell, &mut cx, 1);
    let lines = sent();
    assert!(
        outlines(&lines)[0].contains(r#""rows":[1],"open":false"#),
        "B still closes: {lines:?}"
    );
}

#[gpui::test]
fn outline_off_keeps_an_open_the_nested_folder_drew(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_inside_b(cx);
    drew(&shell, &mut cx, 0, 3, "1", "");
    land(&shell, &mut cx, "/files/B", inside_b(true), 3);
    assert_eq!(open_rows(&shell, &mut cx, 0), ["A"]);
    assert_eq!(outlines(&sent()), [r#"{"c":"outline","settle":[1]}"#]);
    set_in_place(&shell, &mut cx, false);
    let lines = sent();
    assert!(undo_then_list(&lines).is_empty(), "A settled: {lines:?}");
}

#[gpui::test]
fn outline_off_takes_back_an_open_the_nested_folder_could_not_read(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_inside_b(cx);
    drew(&shell, &mut cx, 0, 3, "", "1");
    land(&shell, &mut cx, "/files/B", inside_b(false), 3);
    assert!(outlines(&sent()).is_empty(), "nothing it drew settles");
    set_in_place(&shell, &mut cx, false);
    let lines = sent();
    assert_eq!(undo_then_list(&lines), [UNDO], "{lines:?}");
}

#[gpui::test]
fn outline_off_keeps_a_settled_open_its_parent_closed_over(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root(cx, "default");
    let shut = vec![row("A", true), row("B", true), row("end.txt", false)];
    go(&shell, &mut cx, "/files/B");
    land(&shell, &mut cx, "/files/B", inside_b(false), 1);
    click_mark(&shell, &mut cx, 0);
    go(&shell, &mut cx, "/files");
    sent();
    let mut rows = b_open();
    rows[2].open = true;
    drew(&shell, &mut cx, 0, 3, "1", "");
    land(&shell, &mut cx, "/files", rows, 3);
    assert_eq!(open_rows(&shell, &mut cx, 0), ["B", "B/A"]);
    assert_eq!(outlines(&sent()), [r#"{"c":"outline","settle":[1]}"#]);
    click_mark(&shell, &mut cx, 1);
    drew(&shell, &mut cx, 0, 4, "", "");
    land(&shell, &mut cx, "/files", shut, 4);
    sent();
    set_in_place(&shell, &mut cx, false);
    let lines = sent();
    assert!(undo_then_list(&lines).is_empty(), "A settled: {lines:?}");
}

#[gpui::test]
fn outline_an_abandoned_open_retains_no_folder_history(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root(cx, "default");
    go(&shell, &mut cx, "/");
    land(&shell, &mut cx, "/", vec![row("A", true)], 1);
    click_mark(&shell, &mut cx, 0);
    for visit in 0..64 {
        let (path, listing) = (format!("/other-{visit}"), 3 + visit);
        go(&shell, &mut cx, &path);
        drew(&shell, &mut cx, 0, listing, "", "1");
        land(&shell, &mut cx, &path, vec![row("end.txt", false)], listing);
        shell.read_with(&cx, |shell, _| {
            let host = shell.panes[0].as_ref().unwrap();
            assert_eq!(host.outline_opening.retained(), (1, 0), "after {path}");
        });
    }
    sent();
    set_in_place(&shell, &mut cx, false);
    let lines = sent();
    assert_eq!(undo_then_list(&lines), [UNDO], "{lines:?}");
}

#[gpui::test]
fn outline_off_never_lists_the_root_in_place_of_recent(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root(cx, "default");
    land(&shell, &mut cx, "/files", opened(), 1);
    click_mark(&shell, &mut cx, 0);
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| shell.recent_open(0, Vec::new(), window, cx))
    });
    sent();
    set_in_place(&shell, &mut cx, false);
    let lines = sent();
    let asked = undo_then_list(&lines);
    assert_eq!(asked.len(), 1, "only the undo: {lines:?}");
    assert_eq!(command(asked[0]), "outline");
}
