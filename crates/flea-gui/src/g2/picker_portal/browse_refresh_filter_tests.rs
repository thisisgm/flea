//! Refresh completion and cursor placement with a standing name filter.
use super::commit_tests::set_grid;
use super::*;
use crate::g2::picker_portal::settings_parity_tests::draw;

fn filter(f: &mut Fixture, reply: &str) {
    f.listing.say(Line::Reply(reply.into()));
    f.cx.run_until_parked();
}

fn clear_filter_while_refresh_waits(cx: &mut TestAppContext, edit_key: &str, grid: bool) {
    let names = files();
    let mut f = ready(cx, &names);
    if grid {
        set_grid(&mut f);
    }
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

    draw(&mut f);
    keys(&mut f, edit_key);
    assert!(f.read(|picker| picker.find.owner.query().is_empty()));
    assert_eq!(f.read(|picker| picker.listing.state), "ready");
    draw(&mut f);
    assert!(
        f.update(|picker, cx| picker.browse.listing.read(cx).visible_cursor_offset())
            .is_some(),
        "clearing the filter reveals file-40 before any further key"
    );
    if grid {
        return;
    }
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
fn r6_escape_reveals_list_cursor_before_the_stale_filter_reply(cx: &mut TestAppContext) {
    clear_filter_while_refresh_waits(cx, "escape", false);
}

#[gpui::test]
fn r6_backspace_to_empty_reveals_list_cursor_before_the_stale_filter_reply(
    cx: &mut TestAppContext,
) {
    clear_filter_while_refresh_waits(cx, "backspace", false);
}

#[gpui::test]
fn r6_backspace_to_empty_reveals_narrow_grid_cursor(cx: &mut TestAppContext) {
    clear_filter_while_refresh_waits(cx, "backspace", true);
}

fn typing_file_filter<'a>(cx: &'a mut TestAppContext, names: &[String]) -> Fixture<'a> {
    let mut f = ready(cx, names);
    f.update(|picker, cx| {
        picker.find_begin(cx);
        picker.find.entry.replace(None, "file-4");
        picker.find_changed(cx);
    });
    f.cx.run_until_parked();
    filter(
        &mut f,
        r#"{"t":"filtered","id":1,"query":"file-4","n":44,"rows":[40,41,42,43],"listing":1}"#,
    );
    assert!(f.read(|picker| picker.find.owner.typing()));
    assert_eq!(f.read(|picker| picker.listing.cursor), 40);
    f
}

const RECHECK: &str =
    r#"{"t":"filtered","id":2,"query":"file-4","n":44,"rows":[40,41,42,43],"listing":2}"#;

#[gpui::test]
fn r6_filter_return_drops_deleted_target_and_fresh_return_opens_fallback(cx: &mut TestAppContext) {
    let mut names = files();
    let mut f = typing_file_filter(cx, &names);
    changed(&mut f);
    names.remove(40);
    snapshot(&mut f, &names, 2);
    located(&mut f, "file-40.txt", -1);
    keys(&mut f, "enter");
    assert!(f.checks.sent().is_empty());
    filter(
        &mut f,
        r#"{"t":"filtered","id":2,"query":"file-4","n":43,"rows":[40,41,42],"listing":2}"#,
    );
    assert!(
        f.checks.sent().is_empty(),
        "the queued Return lost its target"
    );
    assert_eq!(
        f.read(|picker| picker.listing.cursor_file.clone())
            .as_deref(),
        Some("file-41.txt")
    );
    keys(&mut f, "enter");
    answer_for(&f, "file-41.txt");
}

#[gpui::test]
fn r6_filter_return_queues_row_activation_and_opens_the_surviving_target(cx: &mut TestAppContext) {
    let names = files();
    let mut f = typing_file_filter(cx, &names);
    changed(&mut f);
    snapshot(&mut f, &names, 2);
    located(&mut f, "file-40.txt", 40);
    keys(&mut f, "enter");
    assert!(f.checks.sent().is_empty());
    let delayed_query_return = f.read(|picker| picker.find.enter_after);
    filter(&mut f, RECHECK);
    answer_for(&f, "file-40.txt");
    assert_eq!(
        delayed_query_return, None,
        "drawn query must use row activation"
    );
}

#[gpui::test]
fn r6_down_cancels_filter_return_on_a_drawn_query(cx: &mut TestAppContext) {
    let names = files();
    let mut f = typing_file_filter(cx, &names);
    changed(&mut f);
    snapshot(&mut f, &names, 2);
    located(&mut f, "file-40.txt", 40);
    keys(&mut f, "enter down");
    located(&mut f, "file-41.txt", 41);
    filter(&mut f, RECHECK);
    assert_eq!(f.read(|picker| picker.listing.cursor), 41);
    assert!(
        f.checks.sent().is_empty(),
        "Down cancelled the prior Return"
    );
}

#[gpui::test]
fn r6_edited_filter_return_waits_for_its_first_answer_unless_moved(cx: &mut TestAppContext) {
    let names = files();
    for (listed, moved) in [(true, false), (true, true), (false, false)] {
        let mut f = typing_file_filter(cx, &names);
        changed(&mut f);
        if listed {
            snapshot(&mut f, &names, 2);
            located(&mut f, "file-40.txt", 40);
        }
        f.cx.simulate_input("1");
        f.cx.run_until_parked();
        keys(&mut f, "enter");
        assert!(f.checks.sent().is_empty());
        if moved {
            keys(&mut f, "down");
            located(&mut f, "file-41.txt", 41);
        }
        let id = if listed {
            filter(&mut f, RECHECK);
            4
        } else {
            filter(
                &mut f,
                r#"{"t":"filtered","id":2,"query":"file-41","n":44,"rows":[41],"listing":1}"#,
            );
            snapshot(&mut f, &names, 2);
            located(&mut f, "file-40.txt", 40);
            located(&mut f, "file-41.txt", 41);
            3
        };
        assert!(f.checks.sent().is_empty());
        filter(
            &mut f,
            &format!(
                r#"{{"t":"filtered","id":{id},"query":"file-41","n":44,"rows":[41],"listing":2}}"#
            ),
        );
        assert_eq!(f.read(|picker| picker.listing.cursor), 41);
        if moved {
            assert!(
                f.checks.sent().is_empty(),
                "Down cancelled the delayed query Return"
            );
        } else {
            answer_for(&f, "file-41.txt");
        }
    }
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

#[gpui::test]
fn staged_filter_waits_for_the_matching_locate(cx: &mut TestAppContext) {
    let mut names = files();
    let mut f = ready(cx, &names);
    f.update(|picker, cx| picker.find_update(|filter, pane| filter.typed("file-4", pane), cx));
    filter(
        &mut f,
        r#"{"t":"filtered","id":1,"query":"file-4","n":44,"rows":[40,41,42,43],"listing":1}"#,
    );
    changed(&mut f);
    names.insert(0, "added.txt".into());
    snapshot(&mut f, &names, 2);
    let generation = f.update(|picker, cx| picker.browse.listing.read(cx).generation());
    filter(
        &mut f,
        r#"{"t":"filtered","id":2,"query":"file-4","n":44,"rows":[40,41,42,43],"listing":1}"#,
    );
    filter(
        &mut f,
        r#"{"t":"filtered","id":3,"query":"file-4","n":45,"rows":[41,42,43,44],"listing":2}"#,
    );
    f.listing.say(Line::Reply(format!(
        r#"{{"t":"located","directory":"/d","path":"/d/file-40.txt","index":40,"listing":1,"pickerGen":{generation}}}"#
    )));
    f.cx.run_until_parked();
    assert_eq!(f.read(|picker| picker.listing.total), 44);
    assert_eq!(f.read(|picker| picker.listing.cursor), 40);

    changed(&mut f);
    located(&mut f, "file-40.txt", 41);
    assert_eq!(f.read(|picker| picker.listing.total), 45);
    assert_eq!(f.read(|picker| picker.listing.shown_total), 4);
    assert_eq!(f.read(|picker| picker.listing.cursor), 41);
    settle_delay(&mut f);
    assert_eq!(lists(&f, "/d"), 3);
}

#[path = "browse_refresh_return_tests.rs"]
mod pending_input;
