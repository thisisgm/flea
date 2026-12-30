//! Recent lists its files over "/", so an older answer about that folder can pass for its own.
use super::{nested::go, *};
use crate::backend::Backend;

fn wire(shell: &Entity<Shell>, cx: &mut VisualTestContext, lines: &[String]) {
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            for line in lines {
                shell.receive(0, Backend::test_wire_line(line), window, cx);
            }
        })
    });
    for _ in 0..4 {
        cx.advance_clock(std::time::Duration::from_millis(400));
        cx.run_until_parked();
    }
}

// Sample output: {"t":"rows","start":0,"listing":4,"rows":[{"n":"files","d":true,"s":0,"m":0,"p":16877,"i":"folder"}]}
fn rows(listing: usize, names: &[&str]) -> String {
    let rows: Vec<String> = names
        .iter()
        .map(|name| format!(r#"{{"n":"{name}","d":false,"s":0,"m":0,"p":33188,"i":"file"}}"#))
        .collect();
    let rows = rows.join(",");
    format!(r#"{{"t":"rows","start":0,"listing":{listing},"rows":[{rows}]}}"#)
}

/// The line as the backend echoes it for a numbered request.
fn numbered(line: &str, request: usize) -> String {
    format!(r#"{},"pickerGen":{request}}}"#, &line[..line.len() - 1])
}

/// Opens Recent with one open still out, switches the setting off, and answers Recent's request number.
fn recent_then_off(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> usize {
    sent();
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let visit = flea::ui_logic_rail_places::recent::Visit {
                path: "/files/seen.txt".into(),
                stamp: "2026-12-22T10:00:00Z".into(),
            };
            shell.recent_open(0, vec![visit], window, cx)
        })
    });
    let lines = sent();
    let asked = lines.iter().find(|line| command(line) == "listpaths");
    let request = flea::json::field_usize(asked.expect("Recent asks for its paths"), "pickerGen");
    set_in_place(shell, cx, false);
    let lines = sent();
    assert_eq!(undo_then_list(&lines), [UNDO], "{lines:?}");
    request.expect("Recent numbers its request")
}

fn waits(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shell.read_with(cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(host.recent.on && host.pane.busy(), "Recent still waits");
        let pending = host.pane.swap.pending.as_ref().unwrap();
        assert!(pending.total.is_none() && pending.ready.is_none());
        assert_ne!(host.pane.state.kind, crate::pane::Kind::Error);
        assert_ne!(host.pane.state.kind, crate::pane::Kind::Locked);
    });
}

/// The paths were asked for before the undo, so their answer comes first and is the one to draw.
fn history_lands(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    request: usize,
    listing: usize,
) {
    let stands = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |shell, _| {
            let host = shell.panes[0].as_ref().unwrap();
            assert!(host.recent.on && !host.pane.busy());
            assert_eq!(host.pane.held.listing, listing);
            assert_eq!(host.pane.held.rows.len(), 1);
            assert_eq!(host.pane.held.rows[0].name, "files/seen.txt");
        })
    };
    let pair = [
        numbered(r#"{"t":"listed","n":1,"path":"/"}"#, request),
        numbered(&rows(listing, &["files/seen.txt"]), request),
    ];
    wire(shell, cx, &pair);
    stands(cx);
    undone(shell, cx, 0);
    cx.run_until_parked();
    stands(cx);
    let lines = sent();
    assert!(undo_then_list(&lines).is_empty(), "no root scan: {lines:?}");
}

/// "/" with an open out from listing 1, then Recent; the open's own scan answers as `scan` says.
fn passes_over_a_scan(cx: &mut TestAppContext, scan: &[String]) {
    let (shell, mut cx) = open_root(cx, "default");
    go(&shell, &mut cx, "/");
    land(&shell, &mut cx, "/", vec![row("A", true)], 1);
    click_mark(&shell, &mut cx, 0);
    let request = recent_then_off(&shell, &mut cx);
    drew(&shell, &mut cx, 0, 2, "1", "");
    wire(&shell, &mut cx, scan);
    waits(&shell, &mut cx);
    history_lands(&shell, &mut cx, request, 3);
}

#[gpui::test]
fn outline_off_draws_no_scan_of_the_root_in_recent(cx: &mut TestAppContext) {
    let listed = r#"{"t":"listed","n":2,"path":"/","listing":2,"folderDev":1,"folderIno":2}"#;
    passes_over_a_scan(cx, &[listed.into(), rows(2, &["A", "A/late.txt"])]);
}

// The folder's own metadata could not be read, so its scan names no identity.
#[gpui::test]
fn outline_off_draws_no_scan_of_a_root_without_an_identity_in_recent(cx: &mut TestAppContext) {
    let listed = r#"{"t":"listed","n":2,"path":"/","listing":2}"#;
    passes_over_a_scan(cx, &[listed.into(), rows(2, &["A", "A/late.txt"])]);
}

#[gpui::test]
fn outline_off_draws_no_scan_with_a_malformed_stamp_in_recent(cx: &mut TestAppContext) {
    let listed = r#"{"t":"listed","n":2,"path":"/","listing":"2","pickerGen":"3"}"#;
    passes_over_a_scan(cx, &[listed.into(), rows(2, &["A", "A/late.txt"])]);
}

#[gpui::test]
fn outline_off_draws_no_older_numbered_scan_in_recent(cx: &mut TestAppContext) {
    let listed = r#"{"t":"listed","n":1,"path":"/","listing":2,"folderDev":1,"folderIno":2}"#;
    let pair = [listed.to_owned(), rows(2, &["A"])].map(|line| numbered(&line, 1));
    passes_over_a_scan(cx, &pair);
}

#[gpui::test]
fn outline_off_keeps_waiting_for_recent_past_a_late_scan_error(cx: &mut TestAppContext) {
    let error = r#"{"t":"error","where":"scan","path":"/","msg":"Permission denied"}"#;
    passes_over_a_scan(cx, &[error.into(), numbered(error, 1)]);
}

#[gpui::test]
fn outline_off_draws_no_late_sort_of_the_root_in_recent(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root(cx, "default");
    land(&shell, &mut cx, "/files", opened(), 1);
    click_mark(&shell, &mut cx, 0);
    go(&shell, &mut cx, "/");
    drew(&shell, &mut cx, 0, 3, "", "1");
    land(&shell, &mut cx, "/", vec![row("files", true)], 3);
    sent();
    sort_reverse(&shell, &mut cx);
    let request = recent_then_off(&shell, &mut cx);

    // The sort names "/" as Recent does, and carries no request number.
    let listed = r#"{"t":"listed","n":1,"path":"/"}"#.to_owned();
    wire(&shell, &mut cx, &[listed.clone(), rows(4, &["files"])]);
    waits(&shell, &mut cx);
    history_lands(&shell, &mut cx, request, 5);

    // Once Recent stands, a sort of its own rows answers the same way and lands.
    sort_reverse(&shell, &mut cx);
    wire(&shell, &mut cx, &[listed, rows(6, &["files/seen.txt"])]);
    shell.read_with(&cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(host.recent.on && !host.pane.busy());
        assert_eq!(host.pane.held.listing, 6, "the sort of Recent lands");
        assert_eq!(host.pane.held.rows[0].name, "files/seen.txt");
    });
}

fn sort_reverse(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let step = crate::window::navigate::Step::SortReverse;
            assert!(shell.step(0, step, window, cx).unwrap());
        })
    });
    let lines = sent();
    assert!(
        lines.iter().any(|line| command(line) == "sort"),
        "{lines:?}"
    );
}

// The root itself listed again after the undo: both requests are numbered, and only the second is drawn.
#[gpui::test]
fn outline_off_drops_a_numbered_root_answer_from_before_the_undo(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root(cx, "default");
    land(&shell, &mut cx, "/files", opened(), 1);
    click_mark(&shell, &mut cx, 0);
    sent();
    go(&shell, &mut cx, "/");
    let number = |lines: &[String]| {
        let list = lines.iter().find(|line| command(line) == "list");
        flea::json::field_usize(list.expect("a list of the root"), "pickerGen").unwrap()
    };
    let first = number(&sent());
    set_in_place(&shell, &mut cx, false);
    let lines = sent();
    assert_eq!(undo_then_list(&lines).len(), 2, "{lines:?}");
    let again = number(&lines);
    let listed = r#"{"t":"listed","n":1,"path":"/","folderDev":1,"folderIno":2}"#;
    let pair = |listing, request| {
        [listed.to_owned(), rows(listing, &["files"])].map(|line| numbered(&line, request))
    };
    wire(&shell, &mut cx, &pair(3, first));
    let landed = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |shell, _| {
            let pane = &shell.panes[0].as_ref().unwrap().pane;
            (!pane.busy()).then_some(pane.held.listing)
        })
    };
    assert_eq!(landed(&mut cx), None, "read before the undo");
    undone(&shell, &mut cx, 0);
    wire(&shell, &mut cx, &pair(4, again));
    assert_eq!(landed(&mut cx), Some(4));
}

/// A row of the root as the backend writes it, with `rest` holding its depth and open state.
fn facts(name: &str, dir: bool, rest: &str) -> String {
    let mode = if dir { 16877 } else { 33188 };
    format!(r#"{{"n":"{name}","d":{dir},"s":0,"m":0,"p":{mode},"i":"file"{rest}}}"#)
}

/// The backend's pair for the root, echoing `request` on both lines.
fn root_answer(shell: &Entity<Shell>, cx: &mut VisualTestContext, request: usize, rows: &[String]) {
    let listing = 1 + shell.read_with(cx, |shell, _| {
        shell.panes[0].as_ref().unwrap().pane.held.listing
    });
    let total = rows.len();
    let rows = rows.join(",");
    let pair = [
        format!(r#"{{"t":"listed","n":{total},"path":"/","folderDev":1,"folderIno":2}}"#),
        format!(r#"{{"t":"rows","start":0,"listing":{listing},"rows":[{rows}]}}"#),
    ];
    wire(shell, cx, &pair.map(|line| numbered(&line, request)));
}

/// The one listing request among `lines`, which must be a `kind`, and the number it asks by.
fn asked_once(lines: &[String], kind: &str) -> (String, usize) {
    let asked = undo_then_list(lines);
    assert_eq!(asked.len(), 1, "{lines:?}");
    assert_eq!(command(asked[0]), kind, "{lines:?}");
    let request = flea::json::field_usize(asked[0], "pickerGen");
    let request = request.unwrap_or_else(|| panic!("{kind} at / names its request: {lines:?}"));
    (asked[0].clone(), request)
}

fn stands(shell: &Entity<Shell>, cx: &mut VisualTestContext, names: &[&str], open: &[&str]) {
    shell.read_with(cx, |shell, _| {
        let pane = &shell.panes[0].as_ref().unwrap().pane;
        assert!(!pane.busy(), "the answer lands");
        let held: Vec<&str> = pane.held.rows.iter().map(|row| row.name.as_str()).collect();
        assert_eq!(held, names);
    });
    assert_eq!(open_rows(shell, cx, 0), open);
}

// The root numbers its lists, so an open or a close there has to be asked for by number too.
#[gpui::test]
fn outline_marks_at_the_root_open_and_still_close_once_off(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root(cx, "default");
    land(&shell, &mut cx, "/files", opened(), 1);
    sent();
    let closed = [facts("A", true, "")];
    let open = [
        facts("A", true, r#","depth":0,"open":true"#),
        facts("A/late.txt", false, r#","depth":1,"open":false"#),
    ];
    go(&shell, &mut cx, "/");
    let (_, first) = asked_once(&sent(), "list");
    root_answer(&shell, &mut cx, first, &closed);
    stands(&shell, &mut cx, &["A"], &[]);
    sent();

    click_mark(&shell, &mut cx, 0);
    let (_, second) = asked_once(&sent(), "outline");
    drew(&shell, &mut cx, 0, 3, "1", "");
    // An answer under the number of the list before it is dropped, so the pane would wait for good.
    root_answer(&shell, &mut cx, first, &open);
    shell.read_with(&cx, |shell, _| {
        assert!(shell.panes[0].as_ref().unwrap().pane.busy());
    });
    root_answer(&shell, &mut cx, second, &open);
    stands(&shell, &mut cx, &["A", "A/late.txt"], &["A"]);
    assert_eq!(outlines(&sent()), [r#"{"c":"outline","settle":[1]}"#]);

    set_in_place(&shell, &mut cx, false);
    let lines = sent();
    assert!(undo_then_list(&lines).is_empty(), "A settled: {lines:?}");
    click_mark(&shell, &mut cx, 0);
    let (line, third) = asked_once(&sent(), "outline");
    assert!(line.contains(r#""rows":[0],"open":false"#), "{line}");
    root_answer(&shell, &mut cx, third, &closed);
    stands(&shell, &mut cx, &["A"], &[]);
    assert!(first < second && second < third);
}

#[path = "outline_view_swap_tests.rs"]
mod view_swap;
