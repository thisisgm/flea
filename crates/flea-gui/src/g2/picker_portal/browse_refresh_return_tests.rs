//! Return and clear-filter input while the visible and staged listings have different answers.
use super::*;
use crate::g2::picker_portal::pointer_tests::notch;

fn asked_filter(f: &Fixture) -> usize {
    let sent = f.listing.sent();
    let ask = sent
        .iter()
        .rev()
        .find(|line| line.contains(r#""c":"filter""#))
        .expect("filter request");
    flea::json::field_usize(ask, "id").unwrap()
}

fn edit(f: &mut Fixture, text: &str) {
    f.cx.simulate_input(text);
    f.cx.run_until_parked();
}

fn pending_return_draws_match<'a>(cx: &'a mut TestAppContext, names: &[String]) -> Fixture<'a> {
    let mut f = typing_file_filter(cx, names);
    edit(&mut f, "0");
    keys(&mut f, "enter");
    changed(&mut f);
    filter(
        &mut f,
        r#"{"t":"filtered","id":2,"query":"file-40","n":44,"rows":[40,41],"listing":1}"#,
    );
    assert_eq!(f.read(|picker| picker.listing.cursor), 40);
    assert!(f.checks.sent().is_empty());
    f
}

fn matching_pair() -> Vec<String> {
    let mut names = files();
    names[40] = "file-40-a.txt".into();
    names[41] = "file-40-b.txt".into();
    names
}

#[gpui::test]
fn r7_delayed_return_drops_its_deleted_drawn_match(cx: &mut TestAppContext) {
    let mut names = matching_pair();
    let mut f = pending_return_draws_match(cx, &names);
    names.remove(40);
    snapshot(&mut f, &names, 2);
    located(&mut f, "file-40-a.txt", -1);
    filter(
        &mut f,
        r#"{"t":"filtered","id":3,"query":"file-40","n":43,"rows":[40],"listing":2}"#,
    );
    assert_eq!(f.read(|picker| picker.listing.state), "ready");
    assert!(f.checks.sent().is_empty(), "{:?}", f.checks.sent());
}

#[gpui::test]
fn r7_space_cancels_delayed_return_after_its_answer_is_drawn(cx: &mut TestAppContext) {
    let names = matching_pair();
    let mut f = pending_return_draws_match(cx, &names);
    keys(&mut f, "space");
    snapshot(&mut f, &names, 2);
    located(&mut f, "file-40-a.txt", 40);
    filter(
        &mut f,
        r#"{"t":"filtered","id":3,"query":"file-40","n":44,"rows":[40,41],"listing":2}"#,
    );
    assert_eq!(f.read(|picker| picker.listing.state), "ready");
    assert!(f.checks.sent().is_empty(), "{:?}", f.checks.sent());
}

fn fail_scan(f: &mut Fixture) {
    let generation = f.update(|picker, cx| picker.browse.listing.read(cx).generation());
    f.listing.say(Line::Reply(format!(
        r#"{{"t":"error","where":"scan","path":"/d","msg":"not responding","pickerGen":{generation}}}"#
    )));
    f.cx.run_until_parked();
    assert!(f.read(|picker| picker.listing.failed));
}

fn failed_refresh_then_recovery(cx: &mut TestAppContext, down: bool, answered: bool) {
    let names = matching_pair();
    let mut f = if answered {
        pending_return_draws_match(cx, &names)
    } else {
        let mut f = typing_file_filter(cx, &names);
        edit(&mut f, "0");
        keys(&mut f, "enter");
        changed(&mut f);
        f
    };
    fail_scan(&mut f);
    if down {
        keys(&mut f, "down");
    }
    f.cx.executor().advance_clock(Duration::from_secs(60));
    f.cx.run_until_parked();
    assert!(f.checks.sent().is_empty());
    changed(&mut f);
    snapshot(&mut f, &names, 2);
    located(&mut f, "file-40-a.txt", 40);
    let id = asked_filter(&f);
    filter(
        &mut f,
        &format!(
            r#"{{"t":"filtered","id":{id},"query":"file-40","n":44,"rows":[40,41],"listing":2}}"#
        ),
    );
    assert_eq!(f.read(|picker| picker.listing.state), "ready");
    assert!(f.checks.sent().is_empty(), "{:?}", f.checks.sent());
}

#[gpui::test]
fn r7_failed_refresh_drops_return_even_if_the_match_was_drawn(cx: &mut TestAppContext) {
    failed_refresh_then_recovery(cx, false, true);
}

#[gpui::test]
fn r7_down_after_a_failed_refresh_cannot_replay_return(cx: &mut TestAppContext) {
    failed_refresh_then_recovery(cx, true, true);
}

#[gpui::test]
fn r7_failed_refresh_drops_return_waiting_for_an_answer(cx: &mut TestAppContext) {
    failed_refresh_then_recovery(cx, false, false);
}

fn return_on_changed_highlight(cx: &mut TestAppContext, removed: bool) {
    let mut names = vec!["item-000000.txt".to_owned(), "itme.txt".to_owned()];
    let mut f = ready(cx, &names);
    f.update(|picker, cx| {
        picker.find_begin(cx);
        picker.find.entry.replace(None, "itme");
        picker.find_changed(cx);
    });
    f.cx.run_until_parked();
    assert_eq!(asked_filter(&f), 1);
    changed(&mut f);
    filter(
        &mut f,
        r#"{"t":"filtered","id":1,"query":"itme","n":2,"rows":[1],"listing":1}"#,
    );
    draw(&mut f);
    assert_eq!(f.read(|picker| picker.listing.cursor), 1);
    if removed {
        names.pop();
    }
    snapshot(&mut f, &names, 2);
    located(&mut f, "item-000000.txt", 0);
    keys(&mut f, "enter");
    assert!(f.checks.sent().is_empty());
    located(&mut f, "itme.txt", if removed { -1 } else { 1 });
    filter(
        &mut f,
        if removed {
            r#"{"t":"filtered","id":2,"query":"itme","n":1,"rows":[],"close":[0],"listing":2}"#
        } else {
            r#"{"t":"filtered","id":2,"query":"itme","n":2,"rows":[1],"listing":2}"#
        },
    );
    assert_eq!(f.read(|picker| picker.listing.state), "ready");
    if removed {
        assert!(f.checks.sent().is_empty(), "{:?}", f.checks.sent());
        keys(&mut f, "enter");
        answer_for(&f, "item-000000.txt");
    } else {
        answer_for(&f, "itme.txt");
    }
}

#[gpui::test]
fn r7_drawn_return_drops_a_deleted_match_on_the_changed_highlight(cx: &mut TestAppContext) {
    return_on_changed_highlight(cx, true);
}

#[gpui::test]
fn r7_drawn_return_opens_a_surviving_match_on_the_changed_highlight(cx: &mut TestAppContext) {
    return_on_changed_highlight(cx, false);
}

#[gpui::test]
fn r7_drawn_edited_query_opens_the_highlight_through_refresh(cx: &mut TestAppContext) {
    let names = files();
    let mut f = typing_file_filter(cx, &names);
    changed(&mut f);
    edit(&mut f, "1");
    filter(
        &mut f,
        r#"{"t":"filtered","id":2,"query":"file-41","n":44,"rows":[41],"listing":1}"#,
    );
    assert_eq!(f.read(|picker| picker.listing.cursor), 41);
    keys(&mut f, "enter");
    snapshot(&mut f, &names, 2);
    located(&mut f, "file-40.txt", 40);
    located(&mut f, "file-41.txt", 41);
    filter(
        &mut f,
        r#"{"t":"filtered","id":3,"query":"file-41","n":44,"rows":[41],"listing":2}"#,
    );
    answer_for(&f, "file-41.txt");
}

fn list_focused(f: &mut Fixture) -> bool {
    let focus = f.read(|picker| picker.focus.clone());
    f.cx.update(|window, _| focus.is_focused(window))
}

fn tab_out_and_back(f: &mut Fixture) {
    draw(f);
    assert!(list_focused(f));
    keys(f, "tab");
    draw(f);
    assert!(!list_focused(f));
    keys(f, "shift-tab");
    draw(f);
    assert!(list_focused(f));
}

#[gpui::test]
fn r7_tab_round_trip_cancels_delayed_return(cx: &mut TestAppContext) {
    let names = files();
    let mut f = typing_file_filter(cx, &names);
    changed(&mut f);
    snapshot(&mut f, &names, 2);
    located(&mut f, "file-40.txt", 40);
    edit(&mut f, "1");
    keys(&mut f, "enter");
    tab_out_and_back(&mut f);
    filter(&mut f, RECHECK);
    filter(
        &mut f,
        r#"{"t":"filtered","id":4,"query":"file-41","n":44,"rows":[41],"listing":2}"#,
    );
    assert_eq!(f.read(|picker| picker.listing.state), "ready");
    assert!(f.checks.sent().is_empty(), "{:?}", f.checks.sent());
    keys(&mut f, "enter");
    answer_for(&f, "file-41.txt");
}

fn clear_during_scan(cx: &mut TestAppContext, key: &str, grid: bool, wheel: bool) {
    let names = files();
    let mut f = ready(cx, &names);
    if grid {
        set_grid(&mut f);
    }
    f.update(|picker, cx| picker.find_begin(cx));
    edit(&mut f, "4");
    filter(
        &mut f,
        r#"{"t":"filtered","id":1,"query":"4","n":44,"rows":[40,41,42,43],"listing":1}"#,
    );
    changed(&mut f);
    if wheel {
        keys(&mut f, "down up");
        assert_eq!(f.read(|picker| picker.listing.cursor), 40);
    }
    keys(&mut f, key);
    draw(&mut f);
    assert!(f.read(|picker| picker.find.owner.query().is_empty()));
    assert_eq!(f.read(|picker| picker.listing.state), "loading");
    let pending_offset =
        f.update(|picker, cx| picker.browse.listing.read(cx).visible_cursor_offset());

    if wheel {
        for _ in 0..80 {
            notch(&mut f, 3., false);
        }
        assert_eq!(scroll(&mut f), 0.);
    }
    snapshot(&mut f, &names, 2);
    located(&mut f, "file-40.txt", 40);
    draw(&mut f);
    assert_eq!(f.read(|picker| picker.listing.state), "ready");
    if wheel {
        assert_eq!(scroll(&mut f), 0., "refresh reversed the wheel scroll");
    }
    assert!(
        pending_offset.is_some(),
        "focus is off-screen during the scan"
    );
    let landed_offset =
        f.update(|picker, cx| picker.browse.listing.read(cx).visible_cursor_offset());
    assert_eq!(landed_offset.is_some(), !wheel);
}

#[gpui::test]
fn r7_escape_reveals_list_focus_with_snapshot_and_locate_held(cx: &mut TestAppContext) {
    clear_during_scan(cx, "escape", false, false);
}

#[gpui::test]
fn r7_backspace_reveals_list_focus_with_snapshot_and_locate_held(cx: &mut TestAppContext) {
    clear_during_scan(cx, "backspace", false, false);
}

#[gpui::test]
fn r7_escape_reveals_narrow_grid_focus_with_snapshot_and_locate_held(cx: &mut TestAppContext) {
    clear_during_scan(cx, "escape", true, false);
}

#[gpui::test]
fn r7_backspace_reveals_narrow_grid_focus_with_snapshot_and_locate_held(cx: &mut TestAppContext) {
    clear_during_scan(cx, "backspace", true, false);
}

#[gpui::test]
fn r7_wheel_after_escape_keeps_the_viewport_on_commit(cx: &mut TestAppContext) {
    clear_during_scan(cx, "escape", false, true);
}

#[gpui::test]
fn r7_return_waits_for_the_edited_query_window_unless_cancelled(cx: &mut TestAppContext) {
    for cancel in ["tab", "space", "down", ""] {
        let names = files();
        let mut f = typing_file_filter(cx, &names);
        changed(&mut f);
        f.listing.say(Line::Reply(
            r#"{"t":"listed","n":44,"path":"/d","listing":2}"#.into(),
        ));
        super::super::move_tests::reply_rows(&mut f, 0, &names[..41], 2);
        located(&mut f, "file-40.txt", 40);
        edit(&mut f, "1");
        filter(&mut f, RECHECK);
        let before = f.listing.sent().len();
        filter(
            &mut f,
            r#"{"t":"filtered","id":4,"query":"file-41","n":44,"rows":[41],"listing":2}"#,
        );
        assert!(f.listing.sent()[before..]
            .iter()
            .any(|line| line.contains(r#""c":"window""#)));
        assert_eq!(
            f.read(|picker| (picker.listing.cursor, picker.listing.state)),
            (40, "loading")
        );
        assert!(f.read(|picker| picker.find.owner.asked().is_none()));
        keys(&mut f, "enter");
        if cancel == "tab" {
            tab_out_and_back(&mut f);
        } else if !cancel.is_empty() {
            keys(&mut f, cancel);
            if cancel == "down" {
                located(&mut f, "file-41.txt", 41);
            }
        }
        assert!(f.checks.sent().is_empty());
        super::super::move_tests::reply_rows(&mut f, 0, &names, 2);
        assert_eq!(f.read(|picker| picker.listing.state), "ready");
        if !cancel.is_empty() {
            assert!(
                f.checks.sent().is_empty(),
                "{cancel}: {:?}",
                f.checks.sent()
            );
            keys(&mut f, "enter");
        }
        answer_for(&f, "file-41.txt");
    }
}

#[path = "browse_refresh_activation_tests.rs"]
mod activation;

#[path = "browse_refresh_reveal_tests.rs"]
mod reveal;
