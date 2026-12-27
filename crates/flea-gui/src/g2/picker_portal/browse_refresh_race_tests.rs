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

fn refuses_old_file_after_arrow(cx: &mut TestAppContext, arrow: &str, expected: usize) {
    let names = files();
    let mut f = ready(cx, &names);
    f.update(|picker, cx| picker.move_cursor(40, cx));
    changed(&mut f);
    keys(&mut f, &format!("{arrow} enter"));
    snapshot(&mut f, &names, 2);
    located(&mut f, "file-40.txt", 40);
    assert!(f.checks.sent().is_empty(), "the old row must not answer");
    keys(&mut f, arrow);
    assert_eq!(f.read(|picker| picker.listing.cursor), expected);
    keys(&mut f, "enter");
    assert!(f.checks.sent()[0].contains(&format!("/d/{}", names[expected])));
}

#[gpui::test]
fn down_then_return_during_refresh_cannot_answer_with_the_old_file(cx: &mut TestAppContext) {
    refuses_old_file_after_arrow(cx, "down", 41);
}

#[gpui::test]
fn up_then_return_during_refresh_cannot_answer_with_the_old_file(cx: &mut TestAppContext) {
    refuses_old_file_after_arrow(cx, "up", 39);
}

#[gpui::test]
fn click_on_another_row_cancels_return_during_refresh(cx: &mut TestAppContext) {
    let names = files();
    let mut f = ready(cx, &names);
    let bounds = f.cx.debug_bounds("pk2-listing").unwrap();
    let second = bounds.origin + point(px(80.), px(46.5));
    changed(&mut f);
    keys(&mut f, "enter");
    f.cx.simulate_click(second, Modifiers::none());
    keys(&mut f, "enter");
    f.update(|picker, cx| picker.accept(cx));
    snapshot(&mut f, &names, 2);
    located(&mut f, "file-00.txt", 0);
    assert!(f.checks.sent().is_empty(), "the old row must not answer");
    f.cx.simulate_click(second, Modifiers::none());
    f.cx.run_until_parked();
    assert_eq!(f.read(|picker| picker.listing.cursor), 1);
}

#[gpui::test]
fn open_cannot_answer_with_the_old_file_after_a_refused_move(cx: &mut TestAppContext) {
    let names = files();
    let mut f = ready(cx, &names);
    f.update(|picker, cx| picker.move_cursor(40, cx));
    changed(&mut f);
    keys(&mut f, "down");
    let open = f.cx.debug_bounds("picker-answer").unwrap();
    f.cx.simulate_click(open.center(), Modifiers::none());
    f.cx.run_until_parked();
    assert!(
        f.checks.sent().is_empty(),
        "Open must not accept the old row"
    );
    snapshot(&mut f, &names, 2);
    located(&mut f, "file-40.txt", 40);
    assert!(f.read(|picker| picker.can_accept()));
}

fn filter(f: &mut Fixture, reply: &str) {
    f.listing.say(Line::Reply(reply.into()));
    f.cx.run_until_parked();
}

fn clear_filter_while_refresh_waits(cx: &mut TestAppContext, edit_key: &str) {
    let names = files();
    let mut f = ready(cx, &names);
    f.update(|picker, cx| picker.find_begin(cx));
    f.cx.run_until_parked();
    f.cx.simulate_input("4");
    f.cx.run_until_parked();
    filter(
        &mut f,
        r#"{"t":"filtered","id":1,"query":"4","n":44,"rows":[40,41,42,43],"listing":1}"#,
    );
    if edit_key == "escape" {
        // Down commits the filter without accepting a row. Put the cursor back on file-40.
        keys(&mut f, "down");
        f.update(|picker, cx| picker.move_cursor(40, cx));
        assert!(!f.read(|picker| picker.find.owner.typing()));
    } else {
        assert!(f.read(|picker| picker.find.owner.typing()));
    }
    changed(&mut f);
    snapshot(&mut f, &names, 2);
    located(&mut f, "file-40.txt", 40);
    assert_eq!(f.read(|picker| picker.listing.state), "loading");
    assert!(f
        .listing
        .sent()
        .iter()
        .any(|line| line == r#"{"c":"filter","query":"4","id":2}"#));

    keys(&mut f, edit_key);
    assert!(f.read(|picker| picker.find.owner.query().is_empty()));
    assert_eq!(f.read(|picker| picker.listing.state), "ready");
    keys(&mut f, "down");
    assert_eq!(f.read(|picker| picker.listing.cursor), 41);
    changed(&mut f);
    assert_eq!(lists(&f, "/d"), 3);
    snapshot(&mut f, &names, 3);
    located(&mut f, "file-41.txt", 41);

    filter(
        &mut f,
        r#"{"t":"filtered","id":2,"query":"4","n":44,"rows":[40,41,42,43],"listing":2}"#,
    );
    assert_eq!(f.read(|picker| picker.listing.state), "ready");
    keys(&mut f, "down");
    assert_eq!(f.read(|picker| picker.listing.cursor), 42);
    changed(&mut f);
    assert_eq!(lists(&f, "/d"), 4);
}

#[gpui::test]
fn escape_ends_refresh_before_the_stale_filter_reply(cx: &mut TestAppContext) {
    clear_filter_while_refresh_waits(cx, "escape");
}

#[gpui::test]
fn backspace_to_empty_ends_refresh_before_the_stale_filter_reply(cx: &mut TestAppContext) {
    clear_filter_while_refresh_waits(cx, "backspace");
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

#[gpui::test]
fn deleting_a_ranked_filter_hit_preserves_the_visible_position(cx: &mut TestAppContext) {
    let mut names = files();
    let mut f = ready(cx, &names);
    f.update(|picker, cx| picker.find_update(|filter, pane| filter.typed("file-x", pane), cx));
    f.cx.run_until_parked();
    filter(
        &mut f,
        r#"{"t":"filtered","id":1,"query":"file-x","n":44,"rows":[],"close":[40,42,3,2,1],"listing":1}"#,
    );
    assert_eq!(f.read(|picker| picker.listing.cursor), 40);
    changed(&mut f);
    names.remove(40);
    snapshot(&mut f, &names, 2);
    located(&mut f, "file-40.txt", -1);
    filter(
        &mut f,
        r#"{"t":"filtered","id":2,"query":"file-x","n":43,"rows":[],"close":[41,3,2,1],"listing":2}"#,
    );
    assert_eq!(f.read(|picker| picker.listing.cursor), 41);
    assert_eq!(
        f.read(|picker| picker.listing.cursor_file.clone())
            .as_deref(),
        Some("file-42.txt")
    );

    f.update(|picker, cx| picker.move_cursor(3, cx));
    changed(&mut f);
    names.remove(3);
    snapshot(&mut f, &names, 3);
    located(&mut f, "file-03.txt", -1);
    filter(
        &mut f,
        r#"{"t":"filtered","id":3,"query":"file-x","n":42,"rows":[],"close":[40,2,3],"listing":3}"#,
    );
    assert_eq!(
        f.read(|picker| picker.listing.cursor),
        2,
        "another hit now has the deleted file's row number"
    );
}
