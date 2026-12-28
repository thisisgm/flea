//! Open and Return resolve the held highlight against the incoming listing.
use super::super::super::move_tests::reply_rows;
use super::*;

pub(super) fn filter_rows(
    f: &mut Fixture,
    query: &str,
    total: usize,
    rows: &[usize],
    stamp: usize,
) {
    let id = asked_filter(f);
    filter(
        f,
        &format!(
            r#"{{"t":"filtered","id":{id},"query":"{query}","n":{total},"rows":{rows:?},"listing":{stamp}}}"#
        ),
    );
}

fn start_query(f: &mut Fixture, query: &str) {
    f.update(|picker, cx| picker.find_begin(cx));
    edit(f, query);
}

#[gpui::test]
fn r8_open_while_typing_waits_for_the_highlighted_file(cx: &mut TestAppContext) {
    let names = files();
    let mut f = ready(cx, &names);
    start_query(&mut f, "file-41");
    changed(&mut f);
    filter_rows(&mut f, "file-41", 44, &[41], 1);
    draw(&mut f);
    assert_eq!(f.read(|picker| picker.listing.cursor), 41);
    assert!(f.read(|picker| picker.find.owner.typing()));
    assert!(f.read(Picker::can_accept));
    click_open(&mut f);
    assert!(f.checks.sent().is_empty(), "{:?}", f.checks.sent());

    snapshot(&mut f, &names, 2);
    locate_requested_row(&mut f, &names);
    filter_rows(&mut f, "file-41", 44, &[41], 2);
    answer_for(&f, "file-41.txt");
}

fn open_after_key(cx: &mut TestAppContext, key: &str, removed: bool, listed: bool) {
    let mut names = vec!["item-000000.txt".to_owned(), "itme.txt".to_owned()];
    let mut f = ready(cx, &names);
    start_query(&mut f, "itme");
    changed(&mut f);
    filter_rows(&mut f, "itme", 2, &[1], 1);
    assert_eq!(f.read(|picker| picker.listing.cursor), 1);
    if removed {
        names.pop();
    }
    if listed {
        snapshot(&mut f, &names, 2);
        located(&mut f, "item-000000.txt", 0);
    }

    keys(&mut f, key);
    draw(&mut f);
    assert!(f.read(Picker::can_accept));
    click_open(&mut f);
    assert!(f.checks.sent().is_empty(), "{:?}", f.checks.sent());
    if !listed {
        snapshot(&mut f, &names, 2);
    }
    // Deliver both replies so the test also exercises rejection of an older anchor.
    located(&mut f, "item-000000.txt", 0);
    located(&mut f, "itme.txt", if removed { -1 } else { 1 });
    if removed {
        let id = asked_filter(&f);
        filter(
            &mut f,
            &format!(
                r#"{{"t":"filtered","id":{id},"query":"itme","n":1,"rows":[],"close":[0],"listing":2}}"#
            ),
        );
        assert_eq!(f.read(|picker| picker.listing.state), "ready");
        assert!(f.checks.sent().is_empty(), "{:?}", f.checks.sent());
    } else {
        filter_rows(&mut f, "itme", 2, &[1], 2);
        answer_for(&f, "itme.txt");
    }
}

#[gpui::test]
fn r8_open_after_return_drops_a_deleted_highlight(cx: &mut TestAppContext) {
    open_after_key(cx, "enter", true, false);
}

#[gpui::test]
fn r8_open_after_return_drops_a_deleted_highlight_after_listed(cx: &mut TestAppContext) {
    open_after_key(cx, "enter", true, true);
}

#[gpui::test]
fn r8_open_after_space_drops_a_deleted_highlight(cx: &mut TestAppContext) {
    open_after_key(cx, "enter space", true, false);
}

#[gpui::test]
fn r8_open_after_return_opens_the_surviving_highlight_once(cx: &mut TestAppContext) {
    open_after_key(cx, "enter", false, false);
}

#[gpui::test]
fn r8_down_then_query_edit_allows_return_and_open(cx: &mut TestAppContext) {
    let names = files();
    for open in [false, true] {
        let mut f = typing_file_filter(cx, &names);
        changed(&mut f);
        keys(&mut f, "down");
        assert_eq!(f.read(|picker| picker.listing.cursor), 41);
        start_query(&mut f, "3");
        if !open {
            keys(&mut f, "enter");
        }
        snapshot(&mut f, &names, 2);
        locate_requested_row(&mut f, &names);
        filter_rows(&mut f, "file-43", 44, &[43], 2);
        assert_eq!(f.read(|picker| picker.listing.cursor), 43);
        if open {
            draw(&mut f);
            assert!(f.read(Picker::can_accept));
            click_open(&mut f);
        }
        answer_for(&f, "file-43.txt");
    }
}

fn listed_prefix(f: &mut Fixture, names: &[String], stamp: usize) {
    f.listing.say(Line::Reply(format!(
        r#"{{"t":"listed","n":{},"path":"/d","listing":{stamp}}}"#,
        names.len()
    )));
    reply_rows(f, 0, &names[..41], stamp);
}

fn return_on_unheld_match(cx: &mut TestAppContext, early: bool, cancel: &str) {
    let names = files();
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    f.cx.run_until_parked();
    listed_prefix(&mut f, &names, 1);
    focus_list(&mut f);
    start_query(&mut f, "file-41");
    if early {
        keys(&mut f, "enter");
    }
    changed(&mut f);
    filter_rows(&mut f, "file-41", 44, &[41], 1);
    assert_eq!(f.read(|picker| picker.listing.cursor), 41);
    assert!(f.update(|picker, cx| picker
        .browse
        .listing
        .read(cx)
        .listing()
        .held()
        .row(41)
        .is_none()));
    if !early {
        keys(&mut f, "enter");
    }

    if cancel == "scan failure" {
        fail_scan(&mut f);
        changed(&mut f);
        snapshot(&mut f, &names, 2);
        if !f.read(|picker| picker.browse.route.leaf.is_empty()) {
            locate_requested_row(&mut f, &names);
        }
        filter_rows(&mut f, "file-41", 44, &[41], 2);
        assert_eq!(f.read(|picker| picker.listing.state), "ready");
        assert!(f.checks.sent().is_empty(), "{:?}", f.checks.sent());
        return;
    }
    if cancel == "tab" {
        tab_out_and_back(&mut f);
    } else if !cancel.is_empty() {
        keys(&mut f, cancel);
    }
    assert!(f.checks.sent().is_empty());
    listed_prefix(&mut f, &names, 2);
    if !f.read(|picker| picker.browse.route.leaf.is_empty()) {
        locate_requested_row(&mut f, &names);
    }
    let before = f.listing.sent().len();
    if cancel == "escape" {
        assert_eq!(f.read(|picker| picker.listing.state), "loading");
    } else {
        filter_rows(&mut f, "file-41", 44, &[41], 2);
        assert!(f.listing.sent()[before..]
            .iter()
            .any(|line| line.contains(r#""c":"window""#)));
        assert!(f.checks.sent().is_empty());
    }
    reply_rows(&mut f, 0, &names, 2);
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
fn r8_return_before_unheld_answer_waits_unless_cancelled(cx: &mut TestAppContext) {
    for cancel in ["tab", "space", "down", "escape", "scan failure", ""] {
        return_on_unheld_match(cx, true, cancel);
    }
}

#[gpui::test]
fn r8_return_after_unheld_answer_waits_for_the_window(cx: &mut TestAppContext) {
    return_on_unheld_match(cx, false, "");
}

#[path = "browse_refresh_unheld_tests.rs"]
mod unheld;
