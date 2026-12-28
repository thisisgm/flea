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

fn shifted_unheld_return(cx: &mut TestAppContext, watch_first: bool, early: bool, insert: bool) {
    let mut names: Vec<_> = (0..41).map(|i| format!("a-{i:02}.txt")).collect();
    names.extend((41..44).map(|i| format!("z-{i}.txt")));
    let mut f = partial_query(cx, &names, "z-");
    if insert {
        f.update(|picker, cx| picker.move_cursor(42, cx));
    }
    if watch_first {
        changed(&mut f);
    }
    if early {
        keys(&mut f, "enter");
    }
    filter_rows(&mut f, "z-", names.len(), &[41, 42, 43], 1);
    if !early {
        keys(&mut f, "enter");
    }
    if !watch_first {
        changed(&mut f);
    }
    assert_eq!(
        f.read(|picker| picker.listing.cursor),
        if insert { 42 } else { 41 }
    );
    assert!(f.read(|picker| picker.listing.cursor_file.is_none()));
    assert!(f.checks.sent().is_empty());

    let first = if insert {
        names.insert(5, "a-04b.txt".into());
        42
    } else {
        names.remove(5);
        40
    };
    listed_prefix(&mut f, &names, 2);
    if !f.read(|picker| picker.browse.route.leaf.is_empty()) {
        locate_requested_row(&mut f, &names);
    }
    filter_rows(&mut f, "z-", names.len(), &[first, first + 1, first + 2], 2);
    if f.read(|picker| picker.listing.state) == "loading" {
        reply_rows(&mut f, 0, &names, 2);
    }
    assert_eq!(f.read(|picker| picker.listing.state), "ready");
    answer_for(&f, if insert { "z-42.txt" } else { "z-41.txt" });
}

#[gpui::test]
fn r10_answer_return_watch_keeps_unheld_match_after_deletion(cx: &mut TestAppContext) {
    shifted_unheld_return(cx, false, false, false);
}

#[gpui::test]
fn r10_return_answer_watch_keeps_unheld_match_after_deletion(cx: &mut TestAppContext) {
    shifted_unheld_return(cx, false, true, false);
}

#[gpui::test]
fn r10_watch_answer_return_keeps_unheld_match_after_deletion(cx: &mut TestAppContext) {
    shifted_unheld_return(cx, true, false, false);
}

#[gpui::test]
fn r10_watch_return_answer_keeps_unheld_match_after_deletion(cx: &mut TestAppContext) {
    shifted_unheld_return(cx, true, true, false);
}

#[gpui::test]
fn r10_return_keeps_the_second_unheld_match_after_insertion(cx: &mut TestAppContext) {
    shifted_unheld_return(cx, false, false, true);
}

fn cancel_unheld_before_watch(cx: &mut TestAppContext, cancel: &str) {
    let names = files();
    let mut f = partial_query(cx, &names, "file-4");
    let rows: &[_] = if cancel == "down up" {
        &[41, 42]
    } else {
        &[41]
    };
    filter_rows(&mut f, "file-4", names.len(), rows, 1);
    keys(&mut f, "enter");
    assert_eq!(f.read(|picker| picker.find.enter_window), Some((1, 41)));
    if cancel == "down up" {
        keys(&mut f, "down");
        assert_eq!(f.read(|picker| picker.listing.cursor), 42);
        keys(&mut f, "up");
    } else {
        keys(&mut f, cancel);
    }
    assert_eq!(f.read(|picker| picker.listing.cursor), 41);
    changed(&mut f);
    listed_prefix(&mut f, &names, 2);
    filter_rows(&mut f, "file-4", names.len(), rows, 2);
    reply_rows(&mut f, 15, &names[15..], 2);
    assert_eq!(f.read(|picker| picker.listing.state), "ready");
    assert!(
        f.checks.sent().is_empty(),
        "{cancel}: {:?}",
        f.checks.sent()
    );
}

#[gpui::test]
fn r10_space_cancels_unheld_return_before_watch(cx: &mut TestAppContext) {
    cancel_unheld_before_watch(cx, "space");
}

#[gpui::test]
fn r10_down_at_the_only_hit_cancels_unheld_return_before_watch(cx: &mut TestAppContext) {
    cancel_unheld_before_watch(cx, "down");
}

#[gpui::test]
fn r10_move_away_and_back_cancels_unheld_return_before_watch(cx: &mut TestAppContext) {
    cancel_unheld_before_watch(cx, "down up");
}

fn clear_after_unheld_move(cx: &mut TestAppContext, key: &str, clear: &str, target: usize) {
    let names: Vec<_> = if key == "down" {
        files()
    } else {
        (0..120).map(|i| format!("file-{i:03}.txt")).collect()
    };
    let mut f = partial_query(cx, &names, "x");
    draw(&mut f);
    let page = f.update(|picker, cx| picker.browse.listing.read(cx).list_visible_rows() / 2);
    let rows: Vec<_> = match key {
        "down" => (40..44).collect(),
        "pagedown" => (0..page.max(1)).chain(70..80).collect(),
        _ => (0..5).chain(60..80).collect(),
    };
    filter_rows(&mut f, "x", names.len(), &rows, 1);
    f.update(|picker, cx| {
        picker.find_update(
            |owner, pane| {
                owner.commit(pane);
                None
            },
            cx,
        );
    });
    changed(&mut f);
    keys(&mut f, key);
    assert_eq!(f.read(|picker| picker.listing.cursor), target);
    assert!(f.read(|picker| picker.listing.cursor_file.is_none()));
    if clear == "backspace" {
        f.update(|picker, cx| picker.find_begin(cx));
    }
    keys(&mut f, clear);
    assert!(f.read(|picker| picker.find.owner.query().is_empty()));
    assert_eq!(f.read(|picker| picker.listing.cursor), target);
    snapshot(&mut f, &names, 2);
    assert_eq!(f.read(|picker| picker.listing.state), "ready");
    assert_eq!(f.read(|picker| picker.listing.cursor), target);
    assert_eq!(
        f.read(|picker| picker.listing.cursor_file.clone())
            .as_deref(),
        Some(names[target].as_str())
    );
    assert!(f.checks.sent().is_empty());
}

#[gpui::test]
fn r10_clear_after_down_keeps_unheld_directory_index(cx: &mut TestAppContext) {
    clear_after_unheld_move(cx, "down", "backspace", 41);
    clear_after_unheld_move(cx, "down", "escape", 41);
}

#[gpui::test]
fn r10_clear_after_page_down_keeps_unheld_directory_index(cx: &mut TestAppContext) {
    clear_after_unheld_move(cx, "pagedown", "backspace", 70);
    clear_after_unheld_move(cx, "pagedown", "escape", 70);
}

#[gpui::test]
fn r10_clear_after_end_keeps_unheld_directory_index(cx: &mut TestAppContext) {
    clear_after_unheld_move(cx, "end", "backspace", 79);
    clear_after_unheld_move(cx, "end", "escape", 79);
}

#[path = "browse_refresh_match_count_tests.rs"]
mod match_count;
