//! Picker confirmation shortcuts: Ctrl+Enter always confirms and Shift+Enter directly picks a folder in folder mode.
use super::process::Line;
use super::tests::fixture::{fixture, Fixture};
use gpui::TestAppContext;

fn seed(f: &mut Fixture, path: &str) {
    f.listing.say(Line::Reply(format!(
        r#"{{"t":"listed","n":3,"path":"{path}"}}"#
    )));
    f.listing.say(Line::Reply(r#"{"t":"rows","start":0,"listing":1,"rows":[{"n":"a.txt","d":false,"s":3,"m":0,"p":33188,"i":"text-x-generic"},{"n":"b.txt","d":false,"s":7,"m":0,"p":33188,"i":"text-x-generic"},{"n":"sub","d":true,"s":0,"m":0,"p":16877,"i":"folder"}]}"#.into()));
    f.cx.run_until_parked();
    let focus = f.read(|picker| picker.focus.clone());
    f.cx.update(|window, cx| window.focus(&focus, cx));
}

fn seed_empty(f: &mut Fixture, path: &str) {
    f.listing.say(Line::Reply(format!(
        r#"{{"t":"listed","n":0,"path":"{path}"}}"#
    )));
    f.listing.say(Line::Reply(
        r#"{"t":"rows","start":0,"listing":1,"rows":[]}"#.into(),
    ));
    f.cx.run_until_parked();
    let focus = f.read(|picker| picker.focus.clone());
    f.cx.update(|window, cx| window.focus(&focus, cx));
}

#[gpui::test]
fn ctrl_enter_confirms_single_file_and_ignores_folder_in_file_mode(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    seed(&mut f, "/d");
    f.cx.simulate_keystrokes("down down ctrl-enter");
    f.cx.run_until_parked();
    assert_eq!(f.read(|picker| picker.listing.location.clone()), "/d");
    assert!(f.checks.sent().is_empty());

    f.cx.simulate_keystrokes("home ctrl-enter");
    f.cx.run_until_parked();
    assert!(
        f.checks
            .sent()
            .iter()
            .any(|line| line.contains("\"op\":\"mark\"") && line.contains("/d/a.txt")),
        "Ctrl+Enter submits the cursor file"
    );
}

#[gpui::test]
fn ctrl_enter_confirms_marked_files_even_when_cursor_is_on_folder(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d","multiple":true}"#, None);
    seed(&mut f, "/d");
    f.cx.simulate_keystrokes("space");
    f.cx.run_until_parked();
    f.checks.say(Line::Reply(
        r#"{"t":"picker","id":1,"op":"mark","ok":true,"marks":[{"path":"/d/a.txt","bytes":3}],"removed":0}"#
            .into(),
    ));
    f.cx.run_until_parked();

    f.cx.simulate_keystrokes("down down ctrl-enter");
    f.cx.run_until_parked();
    assert!(
        f.checks
            .sent()
            .last()
            .unwrap()
            .contains("\"op\":\"validate\""),
        "Ctrl+Enter validates and submits marked files"
    );
    f.checks.say(Line::Reply(
        r#"{"t":"picker","id":2,"op":"validate","ok":true,"marks":[{"path":"/d/a.txt","bytes":3}],"removed":0}"#
            .into(),
    ));
    f.settle(|f| f.written().is_some());
    assert!(f.written().unwrap().contains("file:///d/a.txt"));
}

#[gpui::test]
fn ctrl_enter_selects_current_folder_in_folder_mode_even_when_empty_or_on_subfolder(
    cx: &mut TestAppContext,
) {
    let mut f = fixture(cx, r#"{"folder":"/d","directory":true}"#, None);
    seed(&mut f, "/d");
    f.cx.simulate_keystrokes("down down ctrl-enter");
    f.cx.run_until_parked();
    assert!(
        f.checks
            .sent()
            .iter()
            .any(|line| line.contains("\"op\":\"mark\"")
                && line.contains("\"/d\"")
                && line.contains("\"directory\":true")),
        "Ctrl+Enter in folder mode picks the current folder"
    );
    f.checks.say(Line::Reply(
        r#"{"t":"picker","id":1,"op":"mark","ok":true,"marks":[{"path":"/d","bytes":0}],"removed":0}"#
            .into(),
    ));
    f.settle(|f| f.written().is_some());
    assert!(f.written().unwrap().contains(r#""uris":["file:///d"]"#));

    let mut f = fixture(cx, r#"{"folder":"/d/empty","directory":true}"#, None);
    seed_empty(&mut f, "/d/empty");
    f.cx.simulate_keystrokes("ctrl-enter");
    f.cx.run_until_parked();
    assert!(
        f.checks
            .sent()
            .iter()
            .any(|line| line.contains("\"/d/empty\"") && line.contains("\"directory\":true")),
        "Ctrl+Enter selects an empty current folder"
    );
}

#[gpui::test]
fn ctrl_enter_saves_immediately_from_listing_in_save_mode(cx: &mut TestAppContext) {
    let mut f = fixture(
        cx,
        r#"{"mode":"save","folder":"/d","name":"out.txt"}"#,
        None,
    );
    seed(&mut f, "/d");
    f.checks.say(Line::Reply(
        r#"{"t":"picker","id":1,"op":"save","ok":true,"collision":false,"review":7,"path":"/d/out.txt"}"#
            .into(),
    ));
    f.cx.run_until_parked();

    let focus = f.read(|picker| picker.focus.clone());
    f.cx.update(|window, cx| window.focus(&focus, cx));
    f.cx.simulate_keystrokes("ctrl-enter");
    f.cx.run_until_parked();
    assert!(
        f.checks
            .sent()
            .iter()
            .any(|line| line.contains("\"op\":\"review\"") && line.contains("\"review\":7")),
        "Ctrl+Enter submits save from the listing"
    );
}

#[gpui::test]
fn ctrl_enter_from_cancel_button_confirms_instead_of_cancelling(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d","directory":true}"#, None);
    seed(&mut f, "/d");
    let cancel = f.read(|picker| picker.chrome.cancel.clone());
    f.cx.update(|window, cx| window.focus(&cancel, cx));
    f.cx.simulate_keystrokes("ctrl-enter");
    f.cx.run_until_parked();
    assert!(
        !f.read(|picker| picker.answered()),
        "Ctrl+Enter does not cancel"
    );
    assert!(
        f.checks
            .sent()
            .iter()
            .any(|line| line.contains("\"op\":\"mark\"") && line.contains("\"/d\"")),
        "Ctrl+Enter confirms even when Cancel has focus"
    );
}

#[gpui::test]
fn shift_enter_picks_highlighted_folder_directly_in_folder_mode(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d","directory":true}"#, None);
    seed(&mut f, "/d");
    f.cx.simulate_keystrokes("shift-enter");
    f.cx.run_until_parked();
    assert!(f.checks.sent().is_empty());

    f.cx.simulate_keystrokes("down down shift-enter");
    f.cx.run_until_parked();
    assert_eq!(
        f.read(|picker| picker.listing.location.clone()),
        "/d",
        "Shift+Enter does not navigate into the folder"
    );
    assert!(
        f.checks
            .sent()
            .iter()
            .any(|line| line.contains("\"/d/sub\"") && line.contains("\"directory\":true")),
        "Shift+Enter submits the highlighted folder directly"
    );
    f.checks.say(Line::Reply(
        r#"{"t":"picker","id":1,"op":"mark","ok":true,"marks":[{"path":"/d/sub","bytes":0}],"removed":0}"#
            .into(),
    ));
    f.settle(|f| f.written().is_some());
    assert!(f.written().unwrap().contains(r#""uris":["file:///d/sub"]"#));
}

#[gpui::test]
fn shift_enter_in_file_mode_does_not_open_or_submit(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    seed(&mut f, "/d");
    f.cx.simulate_keystrokes("down down shift-enter");
    f.cx.run_until_parked();
    assert_eq!(f.read(|picker| picker.listing.location.clone()), "/d");
    assert!(f.checks.sent().is_empty());
}

#[gpui::test]
fn ctrl_enter_and_shift_enter_work_while_filtering(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d","directory":true}"#, None);
    seed(&mut f, "/d");
    f.cx.simulate_keystrokes("/");
    f.cx.simulate_input("s");
    f.cx.run_until_parked();
    f.listing.say(Line::Reply(
        r#"{"t":"filtered","id":1,"query":"s","n":3,"rows":[2],"listing":1}"#.into(),
    ));
    f.cx.run_until_parked();
    assert_eq!(f.read(|picker| picker.listing.cursor), 2);

    f.cx.simulate_keystrokes("shift-enter");
    f.cx.run_until_parked();
    assert!(
        f.checks
            .sent()
            .iter()
            .any(|line| line.contains("\"/d/sub\"") && line.contains("\"directory\":true")),
        "Shift+Enter commits filter and picks the matching folder"
    );

    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    seed(&mut f, "/d");
    f.cx.simulate_keystrokes("/");
    f.cx.simulate_input("b");
    f.cx.run_until_parked();
    f.listing.say(Line::Reply(
        r#"{"t":"filtered","id":1,"query":"b","n":3,"rows":[1],"listing":1}"#.into(),
    ));
    f.cx.run_until_parked();
    assert_eq!(f.read(|picker| picker.listing.cursor), 1);

    f.cx.simulate_keystrokes("ctrl-enter");
    f.cx.run_until_parked();
    assert!(
        f.checks
            .sent()
            .iter()
            .any(|line| line.contains("\"/d/b.txt\"") && line.contains("\"directory\":false")),
        "Ctrl+Enter commits filter and confirms the matching file"
    );
}

#[gpui::test]
fn pending_filter_answer_blocks_ctrl_enter_and_shift_enter_until_settled(cx: &mut TestAppContext) {
    // Ctrl+Enter refuses to submit an older filter match while a newer query is still pending.
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    seed(&mut f, "/d");
    f.cx.simulate_keystrokes("/");
    f.cx.simulate_input("a");
    f.cx.run_until_parked();
    f.listing.say(Line::Reply(
        r#"{"t":"filtered","id":1,"query":"a","n":3,"rows":[0],"listing":1}"#.into(),
    ));
    f.cx.run_until_parked();
    f.cx.simulate_keystrokes("backspace");
    f.cx.simulate_input("b");
    f.cx.run_until_parked();
    assert!(f.read(|picker| picker.find.owner.asked().is_some()));

    f.cx.simulate_keystrokes("ctrl-enter");
    f.cx.run_until_parked();
    assert!(
        f.checks.sent().is_empty(),
        "Ctrl+Enter must not submit stale filter match a.txt while b is pending"
    );

    let id = f.read(|picker| picker.find.owner.asked().unwrap().id);
    f.listing.say(Line::Reply(format!(
        r#"{{"t":"filtered","id":{id},"query":"b","n":3,"rows":[1],"listing":1}}"#
    )));
    f.cx.run_until_parked();
    f.cx.simulate_keystrokes("ctrl-enter");
    f.cx.run_until_parked();
    assert!(
        f.checks
            .sent()
            .iter()
            .any(|line| line.contains("\"/d/b.txt\"")),
        "once newer answer lands, Ctrl+Enter submits b.txt"
    );

    // Shift+Enter refuses to submit an older folder match while a newer query is still pending.
    let mut f = fixture(cx, r#"{"folder":"/d","directory":true}"#, None);
    f.listing
        .say(Line::Reply(r#"{"t":"listed","n":2,"path":"/d"}"#.into()));
    f.listing.say(Line::Reply(r#"{"t":"rows","start":0,"listing":1,"rows":[{"n":"alpha","d":true,"s":0,"m":0,"p":16877,"i":"folder"},{"n":"beta","d":true,"s":0,"m":0,"p":16877,"i":"folder"}]}"#.into()));
    f.cx.run_until_parked();
    let focus = f.read(|picker| picker.focus.clone());
    f.cx.update(|window, cx| window.focus(&focus, cx));

    f.cx.simulate_keystrokes("/");
    f.cx.simulate_input("a");
    f.cx.run_until_parked();
    f.listing.say(Line::Reply(
        r#"{"t":"filtered","id":1,"query":"a","n":2,"rows":[0],"listing":1}"#.into(),
    ));
    f.cx.run_until_parked();
    f.cx.simulate_keystrokes("backspace");
    f.cx.simulate_input("b");
    f.cx.run_until_parked();

    f.cx.simulate_keystrokes("shift-enter");
    f.cx.run_until_parked();
    assert!(
        f.checks.sent().is_empty(),
        "Shift+Enter must not submit stale folder alpha while beta is pending"
    );

    let id = f.read(|picker| picker.find.owner.asked().unwrap().id);
    f.listing.say(Line::Reply(format!(
        r#"{{"t":"filtered","id":{id},"query":"b","n":2,"rows":[1],"listing":1}}"#
    )));
    f.cx.run_until_parked();
    f.cx.simulate_keystrokes("shift-enter");
    f.cx.run_until_parked();
    assert!(
        f.checks
            .sent()
            .iter()
            .any(|line| line.contains("\"/d/beta\"") && line.contains("\"directory\":true")),
        "once newer answer lands, Shift+Enter submits beta"
    );
}
