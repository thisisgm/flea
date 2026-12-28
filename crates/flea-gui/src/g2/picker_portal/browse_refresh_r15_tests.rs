//! Post-layout refills recover stale numbering after a refused refresh window.
use super::recovery::sent;
use super::*;

fn refuse_window(f: &mut Fixture, before: usize) -> bool {
    let Some(line) = window_lines(f, before).pop() else {
        return false;
    };
    let generation = json::field_usize(&line, "pickerGen").expect("tagged window");
    let requests = f.listing.sent().len();
    f.listing.say(Line::Reply(format!(
        r#"{{"t":"error","where":"window","path":"/d","msg":"mount not responding","pickerGen":{generation}}}"#
    )));
    f.cx.run_until_parked();
    assert_eq!(
        f.listing.sent().len(),
        requests,
        "abort must not retry on its own"
    );
    true
}

fn stale_cursor_500<'a>(cx: &'a mut TestAppContext) -> (Fixture<'a>, Vec<String>) {
    let mut names: Vec<_> = (0..1000).map(|i| format!("file-{i:03}.txt")).collect();
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    f.cx.run_until_parked();
    listed_window(&mut f, &names, 1);
    focus_list(&mut f);
    draw(&mut f);
    let before = f.listing.sent().len();
    f.update(|p, cx| p.move_cursor(500, cx));
    assert!(
        drain_windows(&mut f, before, &names, 1) > 0,
        "cursor window"
    );
    draw(&mut f);
    changed(&mut f);
    names.insert(0, "a.txt".to_owned());
    let before = f.listing.sent().len();
    listed_window(&mut f, &names, 2);
    located(&mut f, &names[501], 501);
    assert!(refuse_window(&mut f, before), "refresh window asked");
    assert_eq!(f.read(|p| p.listing.state), "ready");
    assert!(f.read(|p| p.browse.rows_stale()));
    assert_eq!(f.read(|p| p.find.stamp), Some(1));
    (f, names)
}

#[gpui::test]
fn r15_list_to_grid_after_refusal_refills(cx: &mut TestAppContext) {
    let (mut f, names) = stale_cursor_500(cx);
    let before = f.listing.sent().len();
    f.cx.simulate_resize(gpui::size(px(1280.), px(800.)));
    f.update(|p, cx| p.user_set_view("grid", cx));
    draw(&mut f);
    if !sent(&f, before, "list").is_empty() {
        listed_window(&mut f, &names, 3);
        located(&mut f, &names[501], 501);
        drain_windows(&mut f, before, &names, 3);
    }
    let drawn = assert_drawn_rows(&mut f, &names);
    assert_eq!(
        sent(&f, before, "list").len(),
        1,
        "List to Grid must re-list once after refusal"
    );
    assert_eq!(drawn.len(), 35, "all visible Grid tiles must be populated");
}

fn grid_bottom_after_refusal<'a>(cx: &'a mut TestAppContext) -> (Fixture<'a>, Vec<String>) {
    let names: Vec<_> = (0..1000).map(|i| format!("file-{i:03}.txt")).collect();
    let mut f = open_folder(cx, &names, true);
    f.cx.simulate_resize(gpui::size(px(1280.), px(800.)));
    draw(&mut f);
    changed(&mut f);
    drag_scrollbar(&mut f, true);
    let before = f.listing.sent().len();
    listed_window(&mut f, &names, 2);
    located(&mut f, &names[0], 0);
    drain_windows(&mut f, before, &names, 2);
    assert_eq!(assert_drawn_rows(&mut f, &names), [996, 997, 998, 999]);
    changed(&mut f);
    let before = f.listing.sent().len();
    listed_window(&mut f, &names, 3);
    located(&mut f, &names[0], 0);
    assert!(refuse_window(&mut f, before), "bottom refresh window asked");
    assert_eq!(f.read(|p| p.listing.state), "ready");
    assert!(f.read(|p| p.browse.rows_stale()));
    assert_eq!(f.read(|p| p.find.stamp), Some(2));
    (f, names)
}

#[gpui::test]
fn r15_narrow_grid_after_refusal_refills(cx: &mut TestAppContext) {
    let (mut f, names) = grid_bottom_after_refusal(cx);
    let before = f.listing.sent().len();
    f.cx.simulate_resize(gpui::size(px(560.), px(800.)));
    draw(&mut f);
    if !sent(&f, before, "list").is_empty() {
        listed_window(&mut f, &names, 4);
        located(&mut f, &names[0], 0);
        drain_windows(&mut f, before, &names, 4);
    }
    let drawn = assert_drawn_rows(&mut f, &names);
    assert_eq!(
        sent(&f, before, "list").len(),
        1,
        "narrow Grid must re-list once after refusal"
    );
    assert_eq!(
        drawn,
        [332, 333, 334],
        "narrow Grid repopulates its three visible filenames"
    );
}

#[gpui::test]
fn r15_taller_window_after_refusal_refills(cx: &mut TestAppContext) {
    let (mut f, names) = stale_cursor_500(cx);
    draw(&mut f);
    let visible = drawn_indices(&mut f).len();
    let before = f.listing.sent().len();
    f.cx.simulate_resize(gpui::size(px(900.), px(4000.)));
    draw(&mut f);
    let exposed = drawn_indices(&mut f).len();
    assert!(exposed > visible, "taller window exposes new rows");
    if !sent(&f, before, "list").is_empty() {
        listed_window(&mut f, &names, 3);
        located(&mut f, &names[501], 501);
        drain_windows(&mut f, before, &names, 3);
    }
    let drawn = assert_drawn_rows(&mut f, &names);
    assert_eq!(
        sent(&f, before, "list").len(),
        1,
        "taller window must re-list once after refusal"
    );
    assert_eq!(drawn.len(), exposed, "all newly exposed rows stay drawn");
}

#[gpui::test]
fn r16_list_to_grid_after_refusal_reveals_focused_file(cx: &mut TestAppContext) {
    let (mut f, names) = stale_cursor_500(cx);
    let before = f.listing.sent().len();
    f.cx.simulate_resize(gpui::size(px(1280.), px(800.)));
    f.update(|p, cx| p.user_set_view("grid", cx));
    draw(&mut f);
    if !sent(&f, before, "list").is_empty() {
        listed_window(&mut f, &names, 3);
        located(&mut f, &names[501], 501);
        drain_windows(&mut f, before, &names, 3);
    }
    let drawn = assert_drawn_rows(&mut f, &names);
    assert_eq!(f.read(|p| p.listing.cursor), 501);
    assert!(drawn.contains(&501), "focused file missing from {drawn:?}");
    assert_eq!(drawn.len(), 35, "all visible Grid tiles must be populated");
    assert_eq!(
        f.read(|p| p.listing.cursor_file.clone()).as_deref(),
        Some("file-500.txt")
    );
    click_open(&mut f);
    let checks = f.checks.sent();
    assert_eq!(checks.len(), 1, "one open path check");
    assert_eq!(
        json::field_str(&checks[0], "path").as_deref(),
        Some("/d/file-500.txt")
    );
    assert_eq!(
        sent(&f, before, "list").len(),
        1,
        "List to Grid must re-list once after refusal"
    );
}

#[gpui::test]
fn r16_scroll_after_view_switch_overrides_pending_reveal(cx: &mut TestAppContext) {
    let names: Vec<_> = (0..1000).map(|i| format!("file-{i:03}.txt")).collect();
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    f.cx.run_until_parked();
    listed_window(&mut f, &names, 1);
    focus_list(&mut f);
    draw(&mut f);
    let before = f.listing.sent().len();
    f.update(|p, cx| p.move_cursor(500, cx));
    assert!(
        drain_windows(&mut f, before, &names, 1) > 0,
        "cursor window"
    );
    reply_rows(&mut f, 0, &names[..540], 1);
    draw(&mut f);
    f.cx.simulate_resize(gpui::size(px(1280.), px(800.)));
    f.update(|p, cx| p.user_set_view("grid", cx));
    f.update(|p, cx| {
        p.browse.listing.update(cx, |view, _| view.set_scroll_y(0.));
    });
    draw(&mut f);
    let drawn = assert_drawn_rows(&mut f, &names);
    let scroll = f.update(|p, cx| p.browse.listing.read(cx).scroll_y());
    assert_eq!(scroll, 0., "explicit scroll survives the deferred reveal");
    assert!(
        !drawn.contains(&500),
        "focused off-screen row stayed hidden"
    );
}

#[gpui::test]
fn r16_normal_list_to_grid_reveals_focused_file(cx: &mut TestAppContext) {
    let names: Vec<_> = (0..1000).map(|i| format!("file-{i:03}.txt")).collect();
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    f.cx.run_until_parked();
    listed_window(&mut f, &names, 1);
    focus_list(&mut f);
    draw(&mut f);
    let before = f.listing.sent().len();
    f.update(|p, cx| p.move_cursor(500, cx));
    assert!(
        drain_windows(&mut f, before, &names, 1) > 0,
        "cursor window"
    );
    draw(&mut f);
    let before = f.listing.sent().len();
    f.cx.simulate_resize(gpui::size(px(1280.), px(800.)));
    f.update(|p, cx| p.user_set_view("grid", cx));
    draw(&mut f);
    drain_windows(&mut f, before, &names, 1);
    let drawn = assert_drawn_rows(&mut f, &names);
    assert_eq!(f.read(|p| p.listing.cursor), 500);
    assert!(drawn.contains(&500), "focused file missing from {drawn:?}");
    assert_eq!(drawn.len(), 35, "all visible Grid tiles must be populated");
}
