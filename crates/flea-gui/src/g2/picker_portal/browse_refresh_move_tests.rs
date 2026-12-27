//! Cursor moves that change the refresh anchor or outlive its disappearance.
use super::*;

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

#[gpui::test]
fn end_during_refresh_reaches_a_row_outside_the_held_window(cx: &mut TestAppContext) {
    let names = files();
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    f.cx.run_until_parked();
    f.listing.say(Line::Reply(
        r#"{"t":"listed","n":44,"path":"/d","listing":1}"#.into(),
    ));
    f.listing.say(Line::Reply(format!(
        r#"{{"t":"rows","start":0,"rows":[{}],"listing":1}}"#,
        row("file-00.txt", false)
    )));
    f.cx.run_until_parked();
    focus_list(&mut f);
    changed(&mut f);
    keys(&mut f, "end enter");
    assert!(f.checks.sent().is_empty());
    snapshot(&mut f, &names, 2);
    answer_for(&f, "file-43.txt");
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
