//! Recursive search (Ctrl+F / f) in the file picker: scoping, results, Enter/Shift+Enter/Ctrl+Enter, Save, reveal, and Escape.
use super::process::{admits, Line, LISTING};
use super::tests::fixture::{fixture, Fixture};
use gpui::TestAppContext;

fn seed_folder(f: &mut Fixture, path: &str) {
    f.listing.say(Line::Reply(format!(
        r#"{{"t":"listed","n":2,"path":"{path}"}}"#
    )));
    f.listing.say(Line::Reply(r#"{"t":"rows","start":0,"listing":1,"rows":[{"n":"a.txt","d":false,"s":3,"m":0,"p":33188,"i":"text-x-generic"},{"n":"sub","d":true,"s":0,"m":0,"p":16877,"i":"folder"}]}"#.into()));
    f.cx.run_until_parked();
    let focus = f.read(|picker| picker.focus.clone());
    f.cx.update(|window, cx| window.focus(&focus, cx));
}

fn reply_search(f: &mut Fixture, base: &str, r#gen: u64, rows_json: &str, n: usize, walking: bool) {
    f.listing.say(Line::Reply(format!(
        r#"{{"t":"listed","n":{n},"scanMs":0.1,"sortMs":0.1,"dev":1,"path":"{base}","writable":true,"gen":{gen}}}"#
    )));
    f.listing.say(Line::Reply(format!(
        r#"{{"t":"rows","start":0,"listing":9,"rows":{rows_json},"gen":{gen}}}"#
    )));
    f.listing.say(Line::Reply(format!(
        r#"{{"t":"searched","n":{n},"scanned":42,"ms":1.5,"cancelled":false,"gen":{gen},"walking":{walking}}}"#
    )));
    f.cx.run_until_parked();
}

#[test]
fn listing_allowlist_admits_read_only_search_commands() {
    for cmd in [
        r#"{"c":"searchopen","path":"/home/test","folder":"/home/test","hidden":false}"#,
        r#"{"c":"searchquery","query":"rep","gen":1,"count":128,"sizes":0}"#,
        r#"{"c":"searchcancel"}"#,
        r#"{"c":"searchclose"}"#,
    ] {
        assert!(admits(LISTING, cmd), "LISTING must admit {cmd}");
    }
    assert!(
        !admits(LISTING, r#"{"c":"transfer","rows":[0],"dest":"/tmp"}"#),
        "LISTING must still refuse mutating commands"
    );
}

#[gpui::test]
fn ctrl_f_opens_search_tab_rescopes_to_home_and_enter_picks_nested_file(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/home/test/sub"}"#, None);
    seed_folder(&mut f, "/home/test/sub");

    f.cx.simulate_keystrokes("ctrl-f");
    f.cx.run_until_parked();
    assert!(f.read(|p| p.search.typing()));
    let sent = f.listing.sent();
    assert!(
        sent.iter().any(|line| line.contains(r#""c":"searchopen""#)
            && line.contains(r#""path":"/home/test/sub""#)),
        "expected folder-scope searchopen, got {sent:?}"
    );

    // Tab cycles from Folder to Home (~).
    f.cx.simulate_keystrokes("tab");
    f.cx.run_until_parked();
    let sent = f.listing.sent();
    assert!(
        sent.last()
            .is_some_and(|line| line.contains(r#""c":"searchopen""#)
                && line.contains(r#""path":"/home/test""#)),
        "Tab should reopen search on Home, got {sent:?}"
    );

    f.cx.simulate_keystrokes("r");
    f.cx.run_until_parked();
    let sent = f.listing.sent();
    assert!(
        sent.last().is_some_and(
            |line| line.contains(r#""c":"searchquery""#) && line.contains(r#""query":"r""#)
        ),
        "typing should send searchquery, got {sent:?}"
    );

    // Stale generation is ignored.
    reply_search(
        &mut f,
        "/home/test",
        99,
        r#"[{"n":"stale.txt","d":false,"s":1,"m":0,"p":33188,"i":"text-x-generic"}]"#,
        1,
        false,
    );
    assert_eq!(f.read(|p| p.listing.names.clone()), vec!["a.txt", "sub"]);

    // Matching generation lands under Home scope while real location stays /home/test/sub.
    reply_search(
        &mut f,
        "/home/test",
        1,
        r#"[{"n":"docs/report.pdf","d":false,"s":99,"m":0,"p":33188,"i":"application-pdf"},{"n":"work","d":true,"s":0,"m":0,"p":16877,"i":"folder"}]"#,
        2,
        false,
    );
    assert_eq!(f.read(|p| p.listing.location.clone()), "/home/test/sub");
    assert_eq!(
        f.read(|p| p.listing.names.clone()),
        vec!["docs/report.pdf", "work"]
    );

    // Single Enter from typing picks the highlighted nested file by its full scope-resolved path.
    f.cx.simulate_keystrokes("enter");
    f.cx.run_until_parked();
    assert!(
        f.checks
            .sent()
            .iter()
            .any(|line| line.contains(r#""op":"mark""#)
                && line.contains(r#""path":"/home/test/docs/report.pdf""#)),
        "Enter should mark /home/test/docs/report.pdf, got {:?}",
        f.checks.sent()
    );
}

#[gpui::test]
fn enter_before_rows_land_activates_once_search_rows_arrive(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/home/test/sub"}"#, None);
    seed_folder(&mut f, "/home/test/sub");

    f.cx.simulate_keystrokes("f r enter");
    f.cx.run_until_parked();
    assert!(
        f.checks.sent().is_empty(),
        "must wait for gen 1 rows before activating"
    );

    reply_search(
        &mut f,
        "/home/test/sub",
        1,
        r#"[{"n":"report.pdf","d":false,"s":12,"m":0,"p":33188,"i":"application-pdf"}]"#,
        1,
        false,
    );
    assert!(
        f.checks
            .sent()
            .iter()
            .any(|line| line.contains(r#""op":"mark""#)
                && line.contains(r#""path":"/home/test/sub/report.pdf""#)),
        "pending Enter should activate once gen 1 rows land, got {:?}",
        f.checks.sent()
    );
}

#[gpui::test]
fn search_folder_results_open_on_enter_and_ignore_files_in_folder_mode(cx: &mut TestAppContext) {
    // Folder mode: Enter on a file result during search does not submit the old folder.
    let mut f = fixture(cx, r#"{"folder":"/home/test/sub","directory":true}"#, None);
    seed_folder(&mut f, "/home/test/sub");
    f.cx.simulate_keystrokes("f tab p");
    f.cx.run_until_parked();
    reply_search(
        &mut f,
        "/home/test",
        1,
        r#"[{"n":"work/plain.txt","d":false,"s":4,"m":0,"p":33188,"i":"text-x-generic"},{"n":"work/proj","d":true,"s":0,"m":0,"p":16877,"i":"folder"}]"#,
        2,
        false,
    );
    f.cx.simulate_keystrokes("enter");
    f.cx.run_until_parked();
    assert!(
        f.checks.sent().is_empty(),
        "Enter on a file result in folder mode must not submit the old folder"
    );

    // Open mode: Down moves through results while typing, and Enter on a folder navigates into it and closes search.
    let mut f = fixture(cx, r#"{"folder":"/home/test/sub"}"#, None);
    seed_folder(&mut f, "/home/test/sub");
    f.cx.simulate_keystrokes("f tab p");
    f.cx.run_until_parked();
    reply_search(
        &mut f,
        "/home/test",
        1,
        r#"[{"n":"work/plain.txt","d":false,"s":4,"m":0,"p":33188,"i":"text-x-generic"},{"n":"work/proj","d":true,"s":0,"m":0,"p":16877,"i":"folder"}]"#,
        2,
        false,
    );
    f.cx.simulate_keystrokes("down enter");
    f.cx.run_until_parked();
    assert_eq!(
        f.read(|p| p.listing.location.clone()),
        "/home/test/work/proj"
    );
    assert!(
        f.listing
            .sent()
            .iter()
            .any(|line| line.contains(r#""c":"searchclose""#)),
        "opening a folder result should close the search session"
    );
}

#[gpui::test]
fn save_mode_ctrl_f_from_filename_and_activating_result_opens_parent_and_sets_name(
    cx: &mut TestAppContext,
) {
    let mut f = fixture(
        cx,
        r#"{"mode":"save","folder":"/home/test/sub","current_name":"draft.txt"}"#,
        None,
    );
    seed_folder(&mut f, "/home/test/sub");
    let focus = f.cx.update(|_, cx| {
        f.picker
            .read(cx)
            .browse
            .filename
            .as_ref()
            .unwrap()
            .read(cx)
            .focus
            .clone()
    });
    f.cx.update(|window, cx| window.focus(&focus, cx));

    // Bare 'f' in Save As stays text, never opening search.
    f.cx.simulate_keystrokes("f");
    f.cx.run_until_parked();
    assert!(!f.read(|p| p.search.active()));

    // Ctrl+F from Save As opens recursive search.
    f.cx.simulate_keystrokes("ctrl-f tab r");
    f.cx.run_until_parked();
    assert!(f.read(|p| p.search.typing()));
    reply_search(
        &mut f,
        "/home/test",
        1,
        r#"[{"n":"docs/report.pdf","d":false,"s":99,"m":0,"p":33188,"i":"application-pdf"}]"#,
        1,
        false,
    );

    // Enter on a search result in Save mode opens its parent folder and sets Filename to its basename.
    f.cx.simulate_keystrokes("enter");
    f.cx.run_until_parked();
    assert_eq!(f.read(|p| p.listing.location.clone()), "/home/test/docs");
    assert_eq!(f.read(|p| p.listing.save_name.clone()), "report.pdf");
}

#[gpui::test]
fn escape_cancels_walk_then_closes_search_before_canceling_picker(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/home/test/sub"}"#, None);
    seed_folder(&mut f, "/home/test/sub");

    f.cx.simulate_keystrokes("f r");
    f.cx.run_until_parked();
    reply_search(
        &mut f,
        "/home/test/sub",
        1,
        r#"[{"n":"report.pdf","d":false,"s":12,"m":0,"p":33188,"i":"application-pdf"}]"#,
        1,
        true,
    );

    // First Escape stops the running walk without leaving search or canceling the picker.
    f.cx.simulate_keystrokes("escape");
    f.cx.run_until_parked();
    assert!(!f.read(|p| p.answered()));
    assert!(f.read(|p| p.search.active()));
    assert!(f
        .listing
        .sent()
        .last()
        .is_some_and(|line| line.contains(r#""c":"searchcancel""#)));

    // Walk settles as cancelled.
    f.listing.say(Line::Reply(
        r#"{"t":"searched","n":1,"scanned":42,"ms":2.0,"cancelled":true,"gen":1,"walking":false,"partial":true,"partial_reason":"cancelled"}"#.into(),
    ));
    f.cx.run_until_parked();

    // Second Escape closes search and relists the original folder (still not canceling picker).
    f.cx.simulate_keystrokes("escape");
    f.cx.run_until_parked();
    assert!(!f.read(|p| p.answered()));
    let sent = f.listing.sent();
    assert!(sent
        .iter()
        .any(|line| line.contains(r#""c":"searchclose""#)));
    assert!(sent.last().is_some_and(
        |line| line.contains(r#""c":"list""#) && line.contains(r#""path":"/home/test/sub""#)
    ));

    // Folder landing clears the search strip cleanly.
    let gen_id =
        f.cx.update(|_, cx| f.picker.read(cx).browse.listing.read(cx).generation());
    f.listing.say(Line::Reply(format!(
        r#"{{"t":"listed","n":2,"path":"/home/test/sub","pickerGen":{gen_id}}}"#
    )));
    f.cx.run_until_parked();
    assert!(!f.read(|p| p.search.active()));

    // Third Escape now cancels the picker.
    f.cx.simulate_keystrokes("escape");
    f.cx.run_until_parked();
    assert!(f.read(|p| p.answered()));
}

#[gpui::test]
fn reveal_o_and_multi_file_marking_resolve_search_scope_paths(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/home/test/sub","multiple":true}"#, None);
    seed_folder(&mut f, "/home/test/sub");

    f.cx.simulate_keystrokes("f tab r");
    f.cx.run_until_parked();
    reply_search(
        &mut f,
        "/home/test",
        1,
        r#"[{"n":"docs/report.pdf","d":false,"s":99,"m":0,"p":33188,"i":"application-pdf"}]"#,
        1,
        false,
    );

    // Commit typing to Results mode and toggle mark with Space.
    f.cx.update(|_, cx| f.picker.update(cx, |p, cx| p.search_commit(cx)));
    f.cx.run_until_parked();
    assert!(!f.read(|p| p.search.typing()));
    assert!(f.read(|p| p.search.active()));

    f.cx.simulate_keystrokes("space");
    f.cx.run_until_parked();
    assert!(
        f.checks
            .sent()
            .iter()
            .any(|line| line.contains(r#""op":"mark""#)
                && line.contains(r#""path":"/home/test/docs/report.pdf""#)),
        "Space should mark by full scope path, got {:?}",
        f.checks.sent()
    );

    // 'o' reveals the file in its parent folder without submitting it.
    let checks_before = f.checks.sent().len();
    f.cx.simulate_keystrokes("o");
    f.cx.run_until_parked();
    assert_eq!(f.read(|p| p.listing.location.clone()), "/home/test/docs");
    assert_eq!(
        f.checks.sent().len(),
        checks_before,
        "reveal must not submit"
    );
    let gen_id =
        f.cx.update(|_, cx| f.picker.read(cx).browse.listing.read(cx).generation());
    f.listing.say(Line::Reply(format!(
        r#"{{"t":"listed","n":1,"path":"/home/test/docs","pickerGen":{gen_id}}}"#
    )));
    f.cx.run_until_parked();
    assert!(
        f.listing
            .sent()
            .iter()
            .any(|line| line.contains(r#""c":"locate""#)
                && line.contains(r#""path":"/home/test/docs/report.pdf""#)),
        "reveal should locate the file after its parent folder lands, got {:?}",
        f.listing.sent()
    );
}
