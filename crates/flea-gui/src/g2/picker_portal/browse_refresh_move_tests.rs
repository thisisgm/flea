//! Cursor moves that change the refresh anchor or outlive its disappearance.
use super::*;
use crate::g2::picker_portal::paste_tests::{paste, peek, peeked, FILE};

#[gpui::test]
fn vanished_clicked_target_cannot_open_the_old_row_during_the_next_refresh(
    cx: &mut TestAppContext,
) {
    let mut names = files();
    let mut f = ready(cx, &names);
    let bounds = f.cx.debug_bounds("pk2-listing").unwrap();
    let second = bounds.origin + point(px(80.), px(46.5));
    changed(&mut f);
    changed(&mut f);
    f.cx.simulate_click(second, Modifiers::none());
    click_open(&mut f);
    names.remove(1);
    snapshot(&mut f, &names, 2);
    located(&mut f, "file-01.txt", -1);
    assert!(f.checks.sent().is_empty());
    focus_list(&mut f);
    keys(&mut f, "enter");
    click_open(&mut f);
    assert!(f.checks.sent().is_empty());

    settle_delay(&mut f);
    keys(&mut f, "enter");
    click_open(&mut f);
    snapshot(&mut f, &names, 3);
    locate_requested_row(&mut f, &names);
    keys(&mut f, "enter");
    click_open(&mut f);
    assert!(f.checks.sent().is_empty());

    f.cx.simulate_click(second, Modifiers::none());
    click_open(&mut f);
    answer_for(&f, "file-02.txt");
}

pub(super) fn reply_rows(f: &mut Fixture, start: usize, names: &[String], stamp: usize) {
    let rows: Vec<_> = names.iter().map(|name| row(name, false)).collect();
    f.listing.say(Line::Reply(format!(
        r#"{{"t":"rows","start":{start},"rows":[{}],"listing":{stamp}}}"#,
        rows.join(",")
    )));
    f.cx.run_until_parked();
}

fn list_with_first_row(f: &mut Fixture, names: &[String], stamp: usize) {
    f.listing.say(Line::Reply(format!(
        r#"{{"t":"listed","n":{},"path":"/d","listing":{stamp}}}"#,
        names.len()
    )));
    reply_rows(f, 0, &names[..1], stamp);
}

fn first_row_held<'a>(cx: &'a mut TestAppContext, names: &[String]) -> Fixture<'a> {
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    f.cx.run_until_parked();
    list_with_first_row(&mut f, names, 1);
    focus_list(&mut f);
    f
}

fn end_after_insert(cx: &mut TestAppContext, needs_window: bool) {
    let mut names = files();
    let mut f = first_row_held(cx, &names);
    changed(&mut f);
    keys(&mut f, "end enter");
    assert!(f.checks.sent().is_empty());
    names.insert(0, "added.txt".into());

    if needs_window {
        let before = f.listing.sent().len();
        list_with_first_row(&mut f, &names, 2);
        assert!(f.checks.sent().is_empty());
        let sent = f.listing.sent();
        let window = sent[before..]
            .iter()
            .find(|line| line.contains(r#""c":"window""#))
            .expect("End requested the remaining rows");
        let start = flea::json::field_usize(window, "start").unwrap();
        let count = flea::json::field_usize(window, "count").unwrap();
        reply_rows(
            &mut f,
            start,
            &names[start..(start + count).min(names.len())],
            2,
        );
    } else {
        snapshot(&mut f, &names, 2);
    }
    answer_for(&f, "file-43.txt");
}

#[gpui::test]
fn r4_end_during_refresh_uses_the_new_last_row(cx: &mut TestAppContext) {
    end_after_insert(cx, false);
}

#[gpui::test]
fn r4_end_during_refresh_waits_for_the_new_last_row_window(cx: &mut TestAppContext) {
    end_after_insert(cx, true);
}

#[gpui::test]
fn r4_refresh_position_beyond_the_new_total_does_not_open_the_fallback(cx: &mut TestAppContext) {
    let mut names = files();
    let mut f = first_row_held(cx, &names);
    changed(&mut f);
    keys(&mut f, "down down enter");
    assert_eq!(f.read(|picker| picker.listing.cursor), 2);
    assert!(f.checks.sent().is_empty());

    names.truncate(2);
    snapshot(&mut f, &names, 2);
    assert_eq!(f.read(|picker| picker.listing.cursor), 1);
    keys(&mut f, "enter");
    assert!(f.checks.sent().is_empty(), "{:?}", f.checks.sent());
    assert!(!f.read(Picker::can_accept));
}

fn deleted_click_target(cx: &mut TestAppContext) -> Fixture<'_> {
    let mut names = files();
    let mut f = ready(cx, &names);
    let bounds = f.cx.debug_bounds("pk2-listing").unwrap();
    let second = bounds.origin + point(px(80.), px(46.5));
    changed(&mut f);
    f.cx.simulate_click(second, Modifiers::none());
    names.remove(1);
    snapshot(&mut f, &names, 2);
    located(&mut f, "file-01.txt", -1);
    assert!(f.read(Picker::refresh_target_missing));
    assert!(!f.read(Picker::can_accept));
    focus_list(&mut f);
    f
}

#[gpui::test]
fn r4_same_folder_paste_recovers_from_a_missing_refresh_target(cx: &mut TestAppContext) {
    let mut f = deleted_click_target(cx);
    assert_eq!(paste(&mut f, "/d/file-03.txt"), [peek("/d/file-03.txt")]);
    peeked(&mut f, "/d/file-03.txt", FILE);
    located(&mut f, "file-03.txt", 2);
    assert_eq!(f.read(|picker| picker.listing.cursor), 2);
    assert!(f.checks.sent().is_empty(), "the paste waits for Enter");
    let open_enabled = f.read(Picker::can_accept);
    keys(&mut f, "enter");
    answer_for(&f, "file-03.txt");
    assert!(open_enabled);
}

#[gpui::test]
fn r4_failed_or_cancelled_paste_keeps_the_refresh_fallback_protected(cx: &mut TestAppContext) {
    let mut f = deleted_click_target(cx);
    for cancel in [false, true] {
        assert_eq!(paste(&mut f, "/d/file-03.txt"), [peek("/d/file-03.txt")]);
        peeked(&mut f, "/d/file-03.txt", FILE);
        if cancel {
            assert!(paste(&mut f, "").is_empty());
        }
        located(&mut f, "file-03.txt", if cancel { 2 } else { -1 });
        assert!(f.read(Picker::refresh_target_missing));
        assert!(!f.read(Picker::can_accept));
        keys(&mut f, "enter");
        assert!(f.checks.sent().is_empty());
    }
}

#[gpui::test]
fn a_later_move_replaces_the_locate_already_in_flight(cx: &mut TestAppContext) {
    let names = files();
    let mut f = ready(cx, &names);
    f.update(|picker, cx| picker.move_cursor(3, cx));
    changed(&mut f);
    snapshot(&mut f, &names, 2);
    keys(&mut f, "down down enter");
    located(&mut f, "file-03.txt", 3);
    located(&mut f, "file-04.txt", 4);
    assert!(f.checks.sent().is_empty());
    located(&mut f, "file-05.txt", 5);
    answer_for(&f, "file-05.txt");
}

#[gpui::test]
fn refresh_holds_the_viewport_until_rows_arrive_for_an_offscreen_focus(cx: &mut TestAppContext) {
    let mut names: Vec<_> = (0..300).map(|i| format!("file-{i:03}.txt")).collect();
    let mut f = ready(cx, &names);
    f.update(|picker, cx| picker.move_cursor(240, cx));
    set_scroll(&mut f, 0.);
    changed(&mut f);
    names.insert(0, "added.txt".into());
    f.listing.say(Line::Reply(
        r#"{"t":"listed","n":301,"path":"/d","listing":2}"#.into(),
    ));
    reply_rows(&mut f, 200, &names[200..], 2);
    located(&mut f, "file-240.txt", 241);
    assert_eq!(f.read(|picker| picker.listing.total), 300);
    let sent = f.listing.sent();
    let window = sent.last().unwrap();
    assert!(window.contains(r#""c":"window""#), "{window}");
    assert_eq!(flea::json::field_usize(window, "start"), Some(0));
    let count = flea::json::field_usize(window, "count").unwrap();
    reply_rows(&mut f, 0, &names[..count.min(names.len())], 2);
    assert_eq!(f.read(|picker| picker.listing.total), 301);
    assert_eq!(scroll(&mut f), 0.);
    keys(&mut f, "enter");
    answer_for(&f, "file-240.txt");
}
