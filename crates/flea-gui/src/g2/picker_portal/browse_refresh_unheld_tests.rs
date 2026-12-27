//! Return and clear while the highlighted filter result is still outside the held rows.
use super::*;

fn partial_query<'a>(cx: &'a mut TestAppContext, names: &[String], query: &str) -> Fixture<'a> {
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    f.cx.run_until_parked();
    listed_prefix(&mut f, names, 1);
    focus_list(&mut f);
    start_query(&mut f, query);
    f
}

fn deliver_unheld_hit(f: &mut Fixture, query: &str, total: usize, early: bool) {
    if early {
        keys(f, "enter");
    }
    filter_rows(f, query, total, &[41], 1);
    if !early {
        keys(f, "enter");
    }
    assert_eq!(f.read(|picker| picker.listing.cursor), 41);
    assert!(f.read(|picker| picker.listing.cursor_file.is_none()));
    assert!(f.checks.sent().is_empty());
}

fn exact_disappears(cx: &mut TestAppContext, early: bool) {
    let mut names: Vec<_> = (0..40).map(|i| format!("b-{i:03}.txt")).collect();
    names.extend(["notes.txt".into(), "ntoes.txt".into()]);
    let mut f = partial_query(cx, &names, "ntoes");
    changed(&mut f);
    deliver_unheld_hit(&mut f, "ntoes", names.len(), early);
    names.pop();
    snapshot(&mut f, &names, 2);
    located(&mut f, "b-000.txt", 0);
    close_match(&mut f, 40, 41, 2);
    assert_eq!(f.read(|picker| picker.listing.state), "ready");
    assert_eq!(f.read(|picker| picker.listing.cursor), 40);
    assert!(f.checks.sent().is_empty(), "{:?}", f.checks.sent());
    keys(&mut f, "enter");
    answer_for(&f, "notes.txt");
}

fn close_match(f: &mut Fixture, hit: usize, total: usize, stamp: usize) {
    let id = asked_filter(f);
    filter(
        f,
        &format!(
            r#"{{"t":"filtered","id":{id},"query":"ntoes","n":{total},"rows":[],"close":[{hit}],"listing":{stamp}}}"#
        ),
    );
}

#[gpui::test]
fn r9_guard_deliberate_close_return_waits_for_rows(cx: &mut TestAppContext) {
    let mut names: Vec<_> = (0..41).map(|i| format!("b-{i:03}.txt")).collect();
    names.push("notes.txt".into());
    let mut f = partial_query(cx, &names, "ntoes");
    changed(&mut f);
    close_match(&mut f, 41, names.len(), 1);
    assert_eq!(f.read(|picker| picker.listing.cursor), 41);
    keys(&mut f, "enter");
    listed_prefix(&mut f, &names, 2);
    located(&mut f, "b-000.txt", 0);
    close_match(&mut f, 41, names.len(), 2);
    assert!(f.checks.sent().is_empty());
    reply_rows(&mut f, 15, &names[15..], 2);
    answer_for(&f, "notes.txt");
}

#[gpui::test]
fn r9_early_return_rejects_a_close_replacement(cx: &mut TestAppContext) {
    exact_disappears(cx, true);
}

#[gpui::test]
fn r9_late_return_rejects_a_close_replacement(cx: &mut TestAppContext) {
    exact_disappears(cx, false);
}

fn refresh_before_window(cx: &mut TestAppContext, early: bool, cancel: &str) {
    let names = files();
    let mut f = partial_query(cx, &names, "file-41");
    deliver_unheld_hit(&mut f, "file-41", names.len(), early);
    assert_eq!(f.read(|picker| picker.find.enter_window), Some((1, 41)));
    changed(&mut f);
    if cancel == "tab" {
        tab_out_and_back(&mut f);
    } else if cancel == "scan failure" {
        fail_scan(&mut f);
        changed(&mut f);
    } else if !cancel.is_empty() {
        keys(&mut f, cancel);
    }
    listed_prefix(&mut f, &names, 2);
    located(&mut f, "file-00.txt", 0);
    if cancel != "escape" {
        filter_rows(&mut f, "file-41", names.len(), &[41], 2);
    }
    assert!(f.checks.sent().is_empty());
    reply_rows(&mut f, 15, &names[15..], 2);
    assert_eq!(f.read(|picker| picker.listing.state), "ready");
    if cancel.is_empty() {
        answer_for(&f, "file-41.txt");
    } else {
        assert!(
            f.checks.sent().is_empty(),
            "{cancel}: {:?}",
            f.checks.sent()
        );
    }
}

#[gpui::test]
fn r9_refresh_keeps_early_return_waiting_for_the_window(cx: &mut TestAppContext) {
    refresh_before_window(cx, true, "");
}

#[gpui::test]
fn r9_refresh_keeps_late_return_waiting_for_the_window(cx: &mut TestAppContext) {
    refresh_before_window(cx, false, "");
}

#[gpui::test]
fn r9_guard_transferred_return_still_cancels(cx: &mut TestAppContext) {
    for cancel in ["tab", "space", "down", "escape", "scan failure"] {
        refresh_before_window(cx, true, cancel);
    }
}

fn clear_unheld_hit(cx: &mut TestAppContext, clear: &str, enter: bool) {
    let names = files();
    let mut f = partial_query(cx, &names, "4");
    changed(&mut f);
    if enter {
        keys(&mut f, "enter");
    }
    filter_rows(&mut f, "4", names.len(), &[41], 1);
    assert_eq!(f.read(|picker| picker.listing.cursor), 41);
    assert!(f.read(|picker| picker.listing.cursor_file.is_none()));
    if clear == "backspace" && enter {
        // Backspace becomes a query edit again when the filter entry is reopened.
        f.update(|picker, cx| picker.find_begin(cx));
    }
    keys(&mut f, clear);
    assert!(f.read(|picker| picker.find.owner.query().is_empty()));
    listed_prefix(&mut f, &names, 2);
    located(&mut f, "file-00.txt", 0);
    if f.read(|picker| picker.listing.state) == "loading" {
        reply_rows(&mut f, 15, &names[15..], 2);
    }
    assert_eq!(f.read(|picker| picker.listing.state), "ready");
    assert_eq!(f.read(|picker| picker.listing.cursor), 41);
    assert_eq!(
        f.read(|picker| picker.listing.cursor_file.clone())
            .as_deref(),
        Some("file-41.txt")
    );
    assert!(super::super::reveal::visible(&mut f));
    assert!(f.checks.sent().is_empty());
}

#[gpui::test]
fn r9_escape_keeps_unheld_focus(cx: &mut TestAppContext) {
    clear_unheld_hit(cx, "escape", false);
}

#[gpui::test]
fn r9_escape_keeps_unheld_focus_and_cancels_return(cx: &mut TestAppContext) {
    clear_unheld_hit(cx, "escape", true);
}

#[gpui::test]
fn r9_backspace_keeps_unheld_focus(cx: &mut TestAppContext) {
    clear_unheld_hit(cx, "backspace", false);
}

#[gpui::test]
fn r9_backspace_keeps_unheld_focus_after_return(cx: &mut TestAppContext) {
    clear_unheld_hit(cx, "backspace", true);
}
