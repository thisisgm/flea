//! Edge-case tests for picker recursive search: dead backend Escape, Ctrl+L -> Escape, file-type filters, and query pointer editing.
use super::process::Line;
use super::tests::fixture::{fixture, Fixture};
use gpui::{Modifiers, MouseButton, Point, TestAppContext};

fn seed_folder(f: &mut Fixture, path: &str) {
    f.listing.say(Line::Reply(format!(
        r#"{{"t":"listed","n":2,"path":"{path}"}}"#
    )));
    f.listing.say(Line::Reply(r#"{"t":"rows","start":0,"listing":1,"rows":[{"n":"a.txt","d":false,"s":3,"m":0,"p":33188,"i":"text-x-generic"},{"n":"sub","d":true,"s":0,"m":0,"p":16877,"i":"folder"}]}"#.into()));
    f.cx.run_until_parked();
    let focus = f.read(|picker| picker.focus.clone());
    f.cx.update(|window, cx| window.focus(&focus, cx));
}

fn reply_search(f: &mut Fixture, base: &str, r#gen: u64, rows_json: &str, n: usize, walking: bool) {
    f.listing.say(Line::Reply(format!(
        r#"{{"t":"listed","n":{n},"scanMs":0.1,"sortMs":0.1,"dev":1,"path":"{base}","writable":true,"gen":{gen}}}"#
    )));
    f.listing.say(Line::Reply(format!(
        r#"{{"t":"rows","start":0,"listing":9,"rows":{rows_json},"gen":{gen}}}"#
    )));
    f.listing.say(Line::Reply(format!(
        r#"{{"t":"searched","n":{n},"scanned":42,"ms":1.5,"cancelled":false,"gen":{gen},"walking":{walking}}}"#
    )));
    f.cx.run_until_parked();
}

#[gpui::test]
fn dead_listing_backend_mid_walk_clears_search_so_escape_cancels_picker(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/home/test/sub"}"#, None);
    seed_folder(&mut f, "/home/test/sub");

    f.cx.simulate_keystrokes("f r");
    f.cx.run_until_parked();
    reply_search(
        &mut f,
        "/home/test/sub",
        1,
        r#"[{"n":"report.pdf","d":false,"s":12,"m":0,"p":33188,"i":"application-pdf"}]"#,
        1,
        true,
    );
    assert!(f.read(|p| p.search.active()));

    // Listing child dies while the walk is still running.
    f.listing.say(Line::Failed("exited".into()));
    f.cx.run_until_parked();
    assert!(
        !f.read(|p| p.search.active()),
        "listing failure must clear the search session so Escape cannot wedge"
    );

    f.cx.simulate_keystrokes("escape");
    f.cx.run_until_parked();
    assert!(
        f.read(|p| p.answered()),
        "Escape must cancel the picker once the listing child died"
    );
}

#[gpui::test]
fn ctrl_l_during_search_followed_by_escape_never_wedges_search(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/home/test/sub"}"#, None);
    seed_folder(&mut f, "/home/test/sub");

    f.cx.simulate_keystrokes("f r");
    f.cx.run_until_parked();
    reply_search(
        &mut f,
        "/home/test/sub",
        1,
        r#"[{"n":"report.pdf","d":false,"s":12,"m":0,"p":33188,"i":"application-pdf"}]"#,
        1,
        false,
    );

    // Ctrl+L opens the path bar without putting search into an orphaned leaving state.
    f.cx.simulate_keystrokes("ctrl-l");
    f.cx.run_until_parked();
    let editing =
        f.cx.update(|_, cx| f.picker.read(cx).browse.path_view(cx).read(cx).editing());
    assert!(editing, "Ctrl+L should open the path bar");
    assert!(f.read(|p| p.search.active() && !p.search.owner.session.leaving));

    // Escape closes the path bar; focus returns to the picker with search still cleanly exitable.
    f.cx.simulate_keystrokes("escape");
    f.cx.run_until_parked();
    f.cx.update(|window, _| window.refresh());
    f.cx.run_until_parked();
    let editing =
        f.cx.update(|_, cx| f.picker.read(cx).browse.path_view(cx).read(cx).editing());
    assert!(!editing, "first Escape should close the path bar");
    assert!(!f.read(|p| p.answered()));

    // Next Escape closes search and requests a relist of /home/test/sub.
    f.cx.simulate_keystrokes("escape");
    f.cx.run_until_parked();
    assert!(!f.read(|p| p.answered()));
    let gen_id =
        f.cx.update(|_, cx| f.picker.read(cx).browse.listing.read(cx).generation());
    f.listing.say(Line::Reply(format!(
        r#"{{"t":"listed","n":2,"path":"/home/test/sub","pickerGen":{gen_id}}}"#
    )));
    f.cx.run_until_parked();
    assert!(
        !f.read(|p| p.search.active()),
        "search must clear once the folder relist lands"
    );

    // Final Escape cancels the picker.
    f.cx.simulate_keystrokes("escape");
    f.cx.run_until_parked();
    assert!(f.read(|p| p.answered()));
}

#[gpui::test]
fn searchopen_carries_caller_glob_and_mime_filters(cx: &mut TestAppContext) {
    let mut f = fixture(
        cx,
        r#"{"folder":"/home/test/sub","filters":[{"label":"Images","globs":["*.png"],"mimes":["image/*"]}]}"#,
        None,
    );
    seed_folder(&mut f, "/home/test/sub");

    f.cx.simulate_keystrokes("ctrl-f");
    f.cx.run_until_parked();
    let open = f
        .listing
        .sent()
        .into_iter()
        .rev()
        .find(|line| line.contains(r#""c":"searchopen""#))
        .expect("searchopen sent");
    assert!(
        open.contains(r#""pickerGlobs":["*.png"]"#)
            && open.contains(r#""pickerMimes":["image/*"]"#),
        "searchopen must carry active glob and MIME filters: {open}"
    );

    // Rescoping with Tab preserves the caller's file-type filter.
    f.cx.simulate_keystrokes("tab");
    f.cx.run_until_parked();
    let open = f
        .listing
        .sent()
        .into_iter()
        .rev()
        .find(|line| line.contains(r#""c":"searchopen""#))
        .expect("rescoped searchopen sent");
    assert!(
        open.contains(r#""pickerGlobs":["*.png"]"#)
            && open.contains(r#""pickerMimes":["image/*"]"#),
        "rescoped searchopen must keep filters: {open}"
    );

    // Switching the chip to All files (-1) clears the filter on subsequent searches.
    f.cx.update(|_, cx| f.picker.update(cx, |p, cx| p.choose_filter(-1, cx)));
    f.cx.run_until_parked();
    let gen_id =
        f.cx.update(|_, cx| f.picker.read(cx).browse.listing.read(cx).generation());
    f.listing.say(Line::Reply(format!(
        r#"{{"t":"listed","n":2,"path":"/home/test/sub","pickerGen":{gen_id}}}"#
    )));
    f.cx.run_until_parked();
    f.cx.simulate_keystrokes("ctrl-f");
    f.cx.run_until_parked();
    let open = f
        .listing
        .sent()
        .into_iter()
        .rev()
        .find(|line| line.contains(r#""c":"searchopen""#))
        .expect("all-files searchopen sent");
    assert!(
        !open.contains("pickerGlobs") && !open.contains("pickerMimes"),
        "All files chip must not attach file-type filters: {open}"
    );
}

#[gpui::test]
fn pointer_click_shift_click_and_drag_edit_search_query_caret_and_selection(
    cx: &mut TestAppContext,
) {
    let mut f = fixture(cx, r#"{"folder":"/home/test/sub"}"#, None);
    seed_folder(&mut f, "/home/test/sub");

    f.cx.simulate_keystrokes("f a b c d e f");
    f.cx.run_until_parked();
    f.cx.update(|window, _| window.refresh());
    f.cx.run_until_parked();

    let point_at = |f: &mut Fixture, byte_index: usize| -> Point<gpui::Pixels> {
        f.read(|p| {
            let strip = p.search.strip.borrow();
            let bounds = strip.edit.bounds.get().expect("query bounds drawn");
            let line = strip.edit.line.borrow();
            let x = bounds.left() + line.x_for(byte_index) - line.scroll;
            let y = bounds.center().y;
            Point::new(x, y)
        })
    };

    // Single click between letters moves the caret to byte 2.
    let p2 = point_at(&mut f, 2);
    f.cx.simulate_mouse_down(p2, MouseButton::Left, Modifiers::none());
    f.cx.simulate_mouse_up(p2, MouseButton::Left, Modifiers::none());
    f.cx.run_until_parked();
    assert_eq!(f.read(|p| p.search.owner.entry.borrow().cursor()), 2);
    assert!(f.read(|p| p.search.owner.entry.borrow().selected.is_empty()));

    // Shift-click at byte 5 extends selection across 2..5 ("cde").
    let p5 = point_at(&mut f, 5);
    f.cx.simulate_mouse_down(
        p5,
        MouseButton::Left,
        Modifiers {
            shift: true,
            ..Modifiers::none()
        },
    );
    f.cx.simulate_mouse_up(p5, MouseButton::Left, Modifiers::none());
    f.cx.run_until_parked();
    assert_eq!(
        f.read(|p| p.search.owner.entry.borrow().selected.clone()),
        2..5
    );

    // Typing replaces the selected span and sends the updated searchquery.
    f.cx.simulate_keystrokes("x");
    f.cx.run_until_parked();
    assert_eq!(f.read(|p| p.search.owner.session.query.clone()), "abxf");

    // Dragging from byte 1 to byte 3 selects "bx" (1..3).
    f.cx.update(|window, _| window.refresh());
    f.cx.run_until_parked();
    let p1 = point_at(&mut f, 1);
    let p3 = point_at(&mut f, 3);
    f.cx.simulate_mouse_down(p1, MouseButton::Left, Modifiers::none());
    f.cx.update(|window, _| window.refresh());
    f.cx.run_until_parked();
    f.cx.simulate_mouse_move(p3, Some(MouseButton::Left), Modifiers::none());
    f.cx.simulate_mouse_up(p3, MouseButton::Left, Modifiers::none());
    f.cx.run_until_parked();
    assert_eq!(
        f.read(|p| p.search.owner.entry.borrow().selected.clone()),
        1..3
    );
}
