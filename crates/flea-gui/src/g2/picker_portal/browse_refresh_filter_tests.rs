//! Refresh completion and cursor placement with a standing name filter.
use super::*;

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
