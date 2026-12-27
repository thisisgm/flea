//! Input and backend replies that can arrive out of order during a folder refresh.
use super::*;
use crate::g2::picker_portal::paste_tests::{paste, peek, peeked, FILE, MISSING};
use gpui::{point, px, Modifiers};
use std::time::Duration;

fn ready<'a>(cx: &'a mut TestAppContext, names: &[String]) -> Fixture<'a> {
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    f.cx.run_until_parked();
    snapshot(&mut f, names, 1);
    focus_list(&mut f);
    f
}

fn keys(f: &mut Fixture, keys: &str) {
    f.cx.simulate_keystrokes(keys);
    f.cx.run_until_parked();
}

fn settle_delay(f: &mut Fixture) {
    f.cx.executor().advance_clock(Duration::from_millis(100));
    f.cx.run_until_parked();
}

fn lists(f: &Fixture, path: &str) -> usize {
    let prefix = format!(r#"{{"c":"list","path":"{path}","#);
    f.listing
        .sent()
        .iter()
        .filter(|line| line.starts_with(&prefix))
        .count()
}

fn answer_for(f: &Fixture, name: &str) {
    assert_eq!(
        f.checks.sent(),
        [format!(
            r#"{{"op":"mark","path":"/d/{name}","directory":false,"multiple":false,"c":"picker","id":1}}"#
        )]
    );
}

fn click_open(f: &mut Fixture) {
    let open = f.cx.debug_bounds("picker-answer").unwrap();
    f.cx.simulate_click(open.center(), Modifiers::none());
    f.cx.run_until_parked();
}

fn locate_requested_row(f: &mut Fixture, names: &[String]) {
    let path = f
        .listing
        .sent()
        .iter()
        .rev()
        .filter(|line| flea::json::field_str(line, "c").as_deref() == Some("locate"))
        .find_map(|line| {
            flea::json::field_str(line, "path")?
                .strip_prefix("/d/")
                .map(str::to_owned)
        })
        .expect("refresh requested a locate");
    let index = names.iter().position(|name| *name == path).unwrap();
    located(f, &path, index as i64);
}

#[gpui::test]
fn r3_down_during_refresh_then_return_after(cx: &mut TestAppContext) {
    let mut names = files();
    let mut f = ready(cx, &names);
    f.update(|picker, cx| picker.move_cursor(40, cx));
    changed(&mut f);
    keys(&mut f, "down");
    names.insert(0, "added.txt".into());
    snapshot(&mut f, &names, 2);
    locate_requested_row(&mut f, &names);
    keys(&mut f, "enter");
    answer_for(&f, "file-41.txt");
}

#[gpui::test]
fn r3_down_in_one_refresh_then_return_in_the_next(cx: &mut TestAppContext) {
    let names = files();
    let mut f = ready(cx, &names);
    f.update(|picker, cx| picker.move_cursor(40, cx));
    changed(&mut f);
    changed(&mut f);
    keys(&mut f, "down");
    snapshot(&mut f, &names, 2);
    locate_requested_row(&mut f, &names);
    settle_delay(&mut f);
    keys(&mut f, "enter");
    assert!(f.checks.sent().is_empty());
    snapshot(&mut f, &names, 3);
    locate_requested_row(&mut f, &names);
    answer_for(&f, "file-41.txt");
}

#[gpui::test]
fn r3_click_during_refresh_then_open_after(cx: &mut TestAppContext) {
    let mut names = files();
    let mut f = ready(cx, &names);
    let bounds = f.cx.debug_bounds("pk2-listing").unwrap();
    let second = bounds.origin + point(px(80.), px(46.5));
    changed(&mut f);
    f.cx.simulate_click(second, Modifiers::none());
    f.cx.run_until_parked();
    names.insert(0, "added.txt".into());
    snapshot(&mut f, &names, 2);
    locate_requested_row(&mut f, &names);
    click_open(&mut f);
    answer_for(&f, "file-01.txt");
}

fn keeps_arrow_target_through_return(cx: &mut TestAppContext, arrow: &str, expected: usize) {
    let names = files();
    let mut f = ready(cx, &names);
    f.update(|picker, cx| picker.move_cursor(40, cx));
    changed(&mut f);
    keys(&mut f, &format!("{arrow} enter"));
    snapshot(&mut f, &names, 2);
    located(&mut f, &names[expected], expected as i64);
    answer_for(&f, &names[expected]);
}

#[gpui::test]
fn down_then_return_during_refresh_cannot_answer_with_the_old_file(cx: &mut TestAppContext) {
    keeps_arrow_target_through_return(cx, "down", 41);
}

#[gpui::test]
fn up_then_return_during_refresh_cannot_answer_with_the_old_file(cx: &mut TestAppContext) {
    keeps_arrow_target_through_return(cx, "up", 39);
}

#[gpui::test]
fn click_replaces_the_row_for_queued_return(cx: &mut TestAppContext) {
    let names = files();
    let mut f = ready(cx, &names);
    let bounds = f.cx.debug_bounds("pk2-listing").unwrap();
    let second = bounds.origin + point(px(80.), px(46.5));
    changed(&mut f);
    keys(&mut f, "enter");
    f.cx.simulate_click(second, Modifiers::none());
    keys(&mut f, "enter");
    snapshot(&mut f, &names, 2);
    located(&mut f, "file-01.txt", 1);
    answer_for(&f, "file-01.txt");
}

#[gpui::test]
fn open_during_refresh_waits_for_the_moved_cursor(cx: &mut TestAppContext) {
    let names = files();
    let mut f = ready(cx, &names);
    f.update(|picker, cx| picker.move_cursor(40, cx));
    changed(&mut f);
    keys(&mut f, "down");
    click_open(&mut f);
    assert!(f.checks.sent().is_empty(), "Open waits for the locate");
    snapshot(&mut f, &names, 2);
    located(&mut f, "file-41.txt", 41);
    answer_for(&f, "file-41.txt");
}

#[gpui::test]
fn changed_during_a_failed_peek_relists_the_current_folder_once(cx: &mut TestAppContext) {
    let names = files();
    let mut f = ready(cx, &names);
    f.update(|picker, cx| {
        picker.path_out(
            crate::path::view::Out::Open {
                side: 0,
                path: "/d/gone".into(),
            },
            cx,
        );
    });
    assert_eq!(f.listing.sent().last(), Some(&peek("/d/gone")));
    changed(&mut f);
    changed(&mut f);
    assert_eq!(lists(&f, "/d"), 1);
    peeked(&mut f, "/d/gone", MISSING);
    settle_delay(&mut f);
    assert_eq!(lists(&f, "/d"), 2);
    snapshot(&mut f, &names, 2);
    located(&mut f, "file-00.txt", 0);
    settle_delay(&mut f);
    assert_eq!(lists(&f, "/d"), 2);
}

#[gpui::test]
fn changed_during_leaf_locate_relists_once_only_in_the_same_folder(cx: &mut TestAppContext) {
    let names = files();
    let mut f = ready(cx, &names);

    // Navigation while the locate is pending supersedes that folder's notification.
    assert_eq!(paste(&mut f, "/d/file-03.txt"), [peek("/d/file-03.txt")]);
    peeked(&mut f, "/d/file-03.txt", FILE);
    changed(&mut f);
    f.update(|picker, cx| picker.open_folder("/elsewhere", cx));
    listed(&mut f, "/elsewhere", &[("other.txt", false)]);
    located(&mut f, "file-03.txt", 3);
    settle_delay(&mut f);
    assert_eq!(lists(&f, "/d"), 1);
    assert_eq!(lists(&f, "/elsewhere"), 1);

    f.update(|picker, cx| picker.open_folder("/d", cx));
    snapshot(&mut f, &names, 3);
    settle_delay(&mut f);
    assert_eq!(lists(&f, "/d"), 2, "no change followed the route back");
    assert_eq!(paste(&mut f, "/d/file-03.txt"), [peek("/d/file-03.txt")]);
    peeked(&mut f, "/d/file-03.txt", FILE);
    assert_eq!(
        f.listing.sent().last().map(String::as_str),
        Some(r#"{"c":"locate","path":"/d/file-03.txt"}"#)
    );
    changed(&mut f);
    changed(&mut f);
    assert_eq!(lists(&f, "/d"), 2);
    located(&mut f, "file-03.txt", 3);
    assert_eq!(f.read(|picker| picker.listing.cursor), 3);
    settle_delay(&mut f);
    assert_eq!(lists(&f, "/d"), 3);
    snapshot(&mut f, &names, 4);
    located(&mut f, "file-03.txt", 3);
    settle_delay(&mut f);
    assert_eq!(lists(&f, "/d"), 3);
    assert!(f.checks.sent().is_empty());
}

#[gpui::test]
fn r3_grid_shortcut_after_completed_paste_keeps_refresh_leaf(cx: &mut TestAppContext) {
    let mut names = files();
    let mut f = ready(cx, &names);
    f.update(|picker, cx| picker.open_folder("/elsewhere", cx));
    listed(&mut f, "/elsewhere", &[("other.txt", false)]);
    f.update(|picker, cx| picker.open_folder("/d", cx));
    snapshot(&mut f, &names, 3);
    assert_eq!(paste(&mut f, "/d/file-03.txt"), [peek("/d/file-03.txt")]);
    peeked(&mut f, "/d/file-03.txt", FILE);
    changed(&mut f);
    located(&mut f, "file-03.txt", 3);
    assert_eq!(f.read(|picker| picker.listing.cursor), 3);
    settle_delay(&mut f);
    assert_eq!(lists(&f, "/d"), 3);

    keys(&mut f, "ctrl-3");
    names.insert(0, "added.txt".into());
    let before = f.listing.sent().len();
    snapshot(&mut f, &names, 4);
    assert!(
        f.listing.sent()[before..]
            .iter()
            .any(|line| line.starts_with(r#"{"c":"locate","path":"/d/file-03.txt","pickerGen":"#)),
        "the refresh must locate the file again"
    );
    located(&mut f, "file-03.txt", 4);
    assert_eq!(f.read(|picker| picker.listing.cursor), 4);
    click_open(&mut f);
    answer_for(&f, "file-03.txt");
}

fn commit_during_dirty_refresh(f: &mut Fixture, names: &[String], path: &str) {
    keys(f, "ctrl-l");
    let view = f.update(|picker, cx| picker.browse.path_view(cx));
    f.cx.update(|_, cx| view.update(cx, |view, _| view.entry.begin(path)));
    changed(f);
    snapshot(f, names, 2);
    changed(f);
    f.cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            assert!(view.holds_keyboard(window));
            view.commit(cx);
        });
    });
    f.cx.run_until_parked();
    assert_eq!(f.listing.sent().last(), Some(&peek(path)));
    located(f, "file-00.txt", 0);
}

#[gpui::test]
fn r3_missing_path_during_dirty_refresh_recovers_rows_and_relists(cx: &mut TestAppContext) {
    let names = files();
    let mut f = ready(cx, &names);
    commit_during_dirty_refresh(&mut f, &names, "/d/gone");
    peeked(&mut f, "/d/gone", MISSING);
    let state = f.read(|picker| picker.listing.state);
    settle_delay(&mut f);
    assert_eq!((state, lists(&f, "/d")), ("ready", 3));

    snapshot(&mut f, &names, 3);
    located(&mut f, "file-00.txt", 0);
    settle_delay(&mut f);
    assert_eq!(lists(&f, "/d"), 3, "drains only one pending list");

    focus_list(&mut f);
    let bounds = f.cx.debug_bounds("pk2-listing").unwrap();
    let second = bounds.origin + point(px(80.), px(46.5));
    f.cx.simulate_click(second, Modifiers::none());
    click_open(&mut f);
    answer_for(&f, "file-01.txt");
}

#[gpui::test]
fn typed_navigation_during_dirty_refresh_discards_the_old_folder_list(cx: &mut TestAppContext) {
    let names = files();
    let mut f = ready(cx, &names);
    commit_during_dirty_refresh(&mut f, &names, "/elsewhere");
    peeked(&mut f, "/elsewhere", r#","mode":16877"#);
    listed(&mut f, "/elsewhere", &[("other.txt", false)]);
    settle_delay(&mut f);
    assert_eq!(lists(&f, "/d"), 2);
    assert_eq!(lists(&f, "/elsewhere"), 1);
    assert_eq!(
        f.read(|picker| picker.listing.location.clone()),
        "/elsewhere"
    );
}

#[gpui::test]
fn location_takes_ownership_from_return_queued_during_refresh(cx: &mut TestAppContext) {
    let names = files();
    let mut f = ready(cx, &names);
    f.update(|picker, cx| picker.move_cursor(40, cx));
    changed(&mut f);
    keys(&mut f, "enter ctrl-l");
    let path = f.update(|picker, cx| picker.browse.path_view(cx));
    f.cx.update(|window, cx| assert!(path.read(cx).holds_keyboard(window)));
    snapshot(&mut f, &names, 2);
    located(&mut f, "file-40.txt", 40);
    assert_eq!(f.read(|picker| picker.listing.state), "ready");
    assert!(f.checks.sent().is_empty(), "location owns the keyboard");
    f.cx.update(|window, cx| assert!(path.read(cx).holds_keyboard(window)));
}

#[path = "browse_refresh_commit_tests.rs"]
mod commit_tests;
#[path = "browse_refresh_filter_tests.rs"]
mod filter_tests;
#[path = "browse_refresh_move_tests.rs"]
mod move_tests;
