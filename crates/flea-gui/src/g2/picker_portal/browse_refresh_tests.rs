use super::*;

const CHANGED: &str = r#"{"t":"changed","path":"/d"}"#;

fn files() -> Vec<String> {
    (0..44).map(|i| format!("file-{i:02}.txt")).collect()
}

fn snapshot(f: &mut Fixture, names: &[String], stamp: usize) {
    let rows: Vec<_> = names.iter().map(|name| row(name, false)).collect();
    f.listing.say(Line::Reply(format!(
        r#"{{"t":"listed","n":{},"path":"/d","listing":{stamp}}}"#,
        rows.len()
    )));
    f.listing.say(Line::Reply(format!(
        r#"{{"t":"rows","start":0,"rows":[{}],"listing":{stamp}}}"#,
        rows.join(",")
    )));
    f.cx.run_until_parked();
}

fn changed(f: &mut Fixture) {
    f.listing.say(Line::Reply(CHANGED.into()));
    f.cx.run_until_parked();
}

fn located(f: &mut Fixture, name: &str, index: i64) {
    f.listing.say(Line::Reply(format!(
        r#"{{"t":"located","directory":"/d","path":"/d/{name}","index":{index}}}"#
    )));
    f.cx.run_until_parked();
}

fn scroll(f: &mut Fixture) -> f32 {
    f.update(|picker, cx| picker.browse.listing.read(cx).scroll_y())
}

fn set_scroll(f: &mut Fixture, y: f32) {
    f.update(|picker, cx| {
        picker
            .browse
            .listing
            .update(cx, |view, _| view.set_scroll_y(y));
    });
}

fn preserves_focus(cx: &mut TestAppContext, grid: bool) {
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    f.cx.run_until_parked();
    let mut names = files();
    if grid {
        names.extend((0..80).map(|i| format!("other-{i:02}.txt")));
    }
    snapshot(&mut f, &names, 1);
    focus_list(&mut f);
    if grid {
        f.cx.simulate_keystrokes("ctrl-3");
        super::super::super::ey313_tests::draw(&mut f);
        assert_eq!(
            f.update(|picker, cx| picker.browse.listing.read(cx).view_mode()),
            "grid"
        );
    }
    f.update(|picker, cx| picker.move_cursor(40, cx));
    let offset = f.update(|picker, cx| {
        picker
            .browse
            .listing
            .read(cx)
            .visible_cursor_offset()
            .unwrap()
    });

    names.insert(0, "added.txt".into());
    for stamp in 2..=4 {
        changed(&mut f);
        snapshot(&mut f, &names, stamp);
        located(&mut f, "file-40.txt", 41);
        assert_eq!(
            f.read(|picker| picker.listing.cursor_file.clone())
                .as_deref(),
            Some("file-40.txt")
        );
        assert_eq!(f.read(|picker| picker.listing.cursor), 41);
        assert_eq!(
            f.update(|picker, cx| picker.browse.listing.read(cx).visible_cursor_offset()),
            Some(offset)
        );
    }
    if grid {
        f.update(|picker, cx| picker.accept(cx));
    } else {
        f.cx.simulate_keystrokes("enter");
        f.cx.run_until_parked();
    }
    assert_eq!(
        f.checks.sent(),
        [
            r#"{"op":"mark","path":"/d/file-40.txt","directory":false,"multiple":false,"c":"picker","id":1}"#
        ]
    );
}

#[gpui::test]
fn changed_keeps_the_list_cursor_and_keyboard_target(cx: &mut TestAppContext) {
    preserves_focus(cx, false);
}

#[gpui::test]
fn changed_keeps_the_grid_cursor_and_open_target(cx: &mut TestAppContext) {
    preserves_focus(cx, true);
}

#[gpui::test]
fn changed_reapplies_the_typed_filter_to_the_new_numbering(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    f.cx.run_until_parked();
    let mut names = files();
    snapshot(&mut f, &names, 1);
    f.update(|picker, cx| {
        picker.find_update(|filter, pane| filter.typed("file-4", pane), cx);
        picker.find_update(
            |filter, pane| {
                filter.commit(pane);
                None
            },
            cx,
        );
    });
    f.listing.say(Line::Reply(
        r#"{"t":"filtered","id":1,"query":"file-4","n":44,"rows":[40,41,42,43],"listing":1}"#
            .into(),
    ));
    f.cx.run_until_parked();
    f.update(|picker, cx| picker.move_cursor(42, cx));
    assert_eq!(f.read(|picker| picker.listing.shown_total), 4);

    changed(&mut f);
    names.insert(0, "added.txt".into());
    snapshot(&mut f, &names, 2);
    located(&mut f, "file-42.txt", 43);
    assert_eq!(
        f.read(|picker| picker.find.owner.query().to_owned()),
        "file-4"
    );
    assert!(f
        .listing
        .sent()
        .iter()
        .any(|line| line == r#"{"c":"filter","query":"file-4","id":2}"#));
    f.listing.say(Line::Reply(
        r#"{"t":"filtered","id":2,"query":"file-4","n":45,"rows":[41,42,43,44],"listing":2}"#
            .into(),
    ));
    f.cx.run_until_parked();
    assert_eq!(f.read(|picker| picker.listing.shown_total), 4);
    assert_eq!(
        f.read(|picker| picker.listing.cursor_file.clone())
            .as_deref(),
        Some("file-42.txt")
    );
}

#[gpui::test]
fn changed_clamps_the_cursor_if_the_focused_entry_is_deleted(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    f.cx.run_until_parked();
    let mut names = files();
    snapshot(&mut f, &names, 1);
    f.update(|picker, cx| picker.move_cursor(40, cx));

    changed(&mut f);
    names.truncate(40);
    snapshot(&mut f, &names, 2);
    located(&mut f, "file-40.txt", -1);
    assert_eq!(f.read(|picker| picker.listing.cursor), 39);
    assert_eq!(
        f.read(|picker| picker.listing.cursor_file.clone())
            .as_deref(),
        Some("file-39.txt")
    );
    assert!(f.read(|picker| picker.message.is_none()));
}

#[gpui::test]
fn changed_coalesces_a_burst_and_return_waits_for_the_focused_file(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    f.cx.run_until_parked();
    let mut names = files();
    snapshot(&mut f, &names, 1);
    focus_list(&mut f);
    f.update(|picker, cx| picker.move_cursor(40, cx));

    let before = f.listing.sent().len();
    changed(&mut f);
    changed(&mut f);
    changed(&mut f);
    assert_eq!(f.listing.sent().len(), before + 1);
    names.insert(0, "added.txt".into());
    snapshot(&mut f, &names, 2);
    assert_eq!(
        f.read(|picker| picker.listing.cursor_file.clone())
            .as_deref(),
        Some("file-40.txt")
    );
    located(&mut f, "file-40.txt", 41);

    f.cx.executor()
        .advance_clock(std::time::Duration::from_millis(100));
    f.cx.run_until_parked();
    assert_eq!(
        f.listing.sent()[before..]
            .iter()
            .filter(|line| line.contains(r#""c":"list""#))
            .count(),
        2
    );
    names.insert(0, "another.txt".into());
    snapshot(&mut f, &names, 3);
    f.cx.simulate_keystrokes("enter");
    f.cx.run_until_parked();
    assert!(f.checks.sent().is_empty());
    located(&mut f, "file-40.txt", 42);
    assert_eq!(
        f.checks.sent(),
        [
            r#"{"op":"mark","path":"/d/file-40.txt","directory":false,"multiple":false,"c":"picker","id":1}"#
        ]
    );
}

#[gpui::test]
fn changed_preserves_marks_and_the_typed_save_name(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d","multiple":true}"#, None);
    f.cx.run_until_parked();
    let mut names = files();
    snapshot(&mut f, &names, 1);
    f.update(|picker, cx| picker.toggle_mark(40, cx));
    f.checks.say(Line::Reply(r#"{"t":"picker","id":1,"op":"mark","ok":true,"marks":[{"path":"/d/file-40.txt","bytes":3}]}"#.into()));
    f.cx.run_until_parked();
    assert_eq!(f.read(|picker| picker.marks.len()), 1);
    changed(&mut f);
    names.insert(0, "added.txt".into());
    snapshot(&mut f, &names, 2);
    located(&mut f, "file-00.txt", 1);
    assert_eq!(
        f.read(|picker| picker.marks[0].path.clone()),
        "/d/file-40.txt"
    );

    let mut save = fixture(
        cx,
        r#"{"mode":"save","folder":"/d","name":"draft.txt"}"#,
        None,
    );
    save.cx.run_until_parked();
    snapshot(&mut save, &names, 1);
    save.cx.simulate_input("edited");
    save.cx.run_until_parked();
    assert_eq!(filename_state(&mut save).0, "edited.txt");
    changed(&mut save);
    snapshot(&mut save, &names, 2);
    located(&mut save, "added.txt", 0);
    assert_eq!(filename_state(&mut save).0, "edited.txt");
}

#[path = "browse_refresh_race_tests.rs"]
mod races;
