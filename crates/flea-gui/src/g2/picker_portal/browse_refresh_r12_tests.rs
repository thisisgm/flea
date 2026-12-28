//! Round 12 controls exercise the sparse refresh through the picker, wire and scroll owners.
use super::*;
use crate::g2::picker_portal::pointer_tests::wheel;
use flea::json;
use gpui::{ScrollDelta, TouchPhase};

fn window_lines(f: &Fixture, after: usize) -> Vec<String> {
    f.listing.sent()[after..]
        .iter()
        .filter(|line| json::field_str(line, "c").as_deref() == Some("window"))
        .cloned()
        .collect()
}

fn drain_windows(f: &mut Fixture, mut after: usize, names: &[String], stamp: usize) -> usize {
    let mut replies = 0;
    while !window_lines(f, after).is_empty() {
        let (start, count) = requested_window(f, after);
        let limit = f.update(|picker, cx| picker.browse.listing.read(cx).window_size());
        assert!((1..=limit).contains(&count), "bounded viewport request");
        assert!(start < names.len());
        assert!(replies < 12, "each bounded reply must make progress");
        replies += 1;
        after = supply_window(f, after, names, stamp);
    }
    replies
}

fn sparse<'a>(
    cx: &'a mut TestAppContext,
    grid: bool,
    matches: &[usize],
    bottom: bool,
) -> (Fixture<'a>, Vec<String>) {
    let names: Vec<_> = (0..1000)
        .map(|i| {
            let suffix = if matches.contains(&i) {
                "-hit"
            } else if (989..999).contains(&i) {
                "-hi"
            } else {
                ""
            };
            format!("{i:03}{suffix}.txt")
        })
        .collect();
    let mut f = open_folder(cx, &names, grid);
    changed(&mut f);
    begin(&mut f, "hit");
    draw(&mut f);
    if bottom {
        drag_scrollbar(&mut f, true);
    }
    listed_window(&mut f, &names, 2);
    located(&mut f, &names[0], 0);
    let after = f.listing.sent().len();
    filter_rows(&mut f, "hit", names.len(), matches, 2);
    drain_windows(&mut f, after, &names, 2);
    assert_eq!(f.read(|picker| picker.listing.state), "ready");
    assert_drawn_rows(&mut f, &names);
    f.update(|picker, cx| assert!(picker.browse.listing.read(cx).listing().held().indexed()));
    (f, names)
}

fn failed_window(cx: &mut TestAppContext, refused: bool) {
    let names: Vec<_> = (0..1000).map(|i| format!("file-{i:03}.txt")).collect();
    let mut f = open_folder(cx, &names, false);
    let old = f.read(|picker| picker.listing.names.clone());
    changed(&mut f);
    drag_scrollbar(&mut f, true);
    let after = f.listing.sent().len();
    listed_window(&mut f, &names, 2);
    located(&mut f, &names[0], 0);
    let lines = window_lines(&f, after);
    let line = lines
        .last()
        .expect("refresh is waiting for the bottom viewport");
    let generation = json::field_usize(line, "pickerGen").expect("tagged window");
    let start = json::field_usize(line, "start").unwrap();
    assert!(start > 0);
    f.update(|picker, _| assert!(picker.queue_refresh_open()));
    let reply = |generation: usize| {
        if refused {
            format!(
                r#"{{"t":"error","where":"window","path":"/d","msg":"mount not responding","pickerGen":{generation}}}"#
            )
        } else {
            format!(
                r#"{{"t":"rows","listing":2,"start":{start},"rows":[],"pickerGen":{generation}}}"#
            )
        }
    };
    let before = f.listing.sent().len();
    f.listing.say(Line::Reply(reply(generation - 1)));
    f.cx.run_until_parked();
    assert_eq!(
        f.read(|picker| picker.listing.state),
        "loading",
        "stale reply"
    );
    assert!(f.read(|picker| picker.refresh_open_queued()));
    assert_eq!(f.listing.sent().len(), before);

    f.listing.say(Line::Reply(reply(generation)));
    f.cx.run_until_parked();
    assert_eq!(
        f.read(|picker| picker.listing.state),
        "ready",
        "window failure releases refresh"
    );
    assert_eq!(f.read(|picker| picker.listing.names.clone()), old);
    assert!(!f.read(|picker| picker.refresh_open_queued()));
    assert!(f.checks.sent().is_empty());
    assert!(window_lines(&f, before).is_empty());
    changed(&mut f);
    assert_eq!(f.read(|picker| picker.listing.state), "loading");
    assert_eq!(
        f.listing.sent()[before..]
            .iter()
            .filter(|line| json::field_str(line, "c").as_deref() == Some("list"))
            .count(),
        1
    );
}

#[gpui::test]
fn r12_refused_window_releases_refresh(cx: &mut TestAppContext) {
    failed_window(cx, true);
}

#[gpui::test]
fn r12_empty_window_releases_refresh(cx: &mut TestAppContext) {
    failed_window(cx, false);
}

fn clear_sparse(cx: &mut TestAppContext, grid: bool, key: &str) {
    let (mut f, names) = sparse(cx, grid, &[0, 999], false);
    assert_eq!(f.read(|picker| picker.listing.cursor), 0);
    let before = f.listing.sent().len();
    keys(&mut f, key);
    assert!(f.read(|picker| picker.find.owner.query().is_empty()));
    assert_eq!(
        drain_windows(&mut f, before, &names, 2),
        1,
        "clear requests a contiguous viewport"
    );
    assert_eq!(assert_drawn_rows(&mut f, &names)[1], 1);
}

#[gpui::test]
fn r12_escape_refills_sparse_list(cx: &mut TestAppContext) {
    clear_sparse(cx, false, "escape");
}

#[gpui::test]
fn r12_escape_refills_sparse_grid(cx: &mut TestAppContext) {
    clear_sparse(cx, true, "escape");
}

#[gpui::test]
fn r12_backspace_refills_sparse_grid(cx: &mut TestAppContext) {
    clear_sparse(cx, true, "backspace backspace backspace");
}

fn scroll_sparse(cx: &mut TestAppContext, grid: bool) {
    let matches: Vec<_> = (1..=400).chain([999]).collect();
    let (mut f, names) = sparse(cx, grid, &matches, true);
    let before = f.listing.sent().len();
    let distance = if grid {
        f.update(|picker, cx| {
            let view = picker.browse.listing.read(cx);
            2. * view
                .grid_view()
                .layout(crate::grid::Shown::All(matches.len()))
                .cell_height
        })
    } else {
        180.
    };
    wheel(
        &mut f,
        ScrollDelta::Pixels(point(px(0.), px(distance))),
        false,
        TouchPhase::Moved,
    );
    assert!(
        drain_windows(&mut f, before, &names, 2) > 0,
        "upward wheel refills filtered rows"
    );
    assert_drawn_rows(&mut f, &names);
    let before = f.listing.sent().len();
    drag_scrollbar(&mut f, true);
    assert!(
        drain_windows(&mut f, before, &names, 2) > 0,
        "downward drag refills filtered rows"
    );
    assert_eq!(assert_drawn_rows(&mut f, &names).last(), Some(&999));
}

#[gpui::test]
fn r12_filtered_scroll_refills_sparse_list(cx: &mut TestAppContext) {
    scroll_sparse(cx, false);
}

#[gpui::test]
fn r12_filtered_scroll_refills_sparse_grid(cx: &mut TestAppContext) {
    scroll_sparse(cx, true);
}

fn widen_sparse(cx: &mut TestAppContext, grid: bool) {
    let (mut f, names) = sparse(cx, grid, &[0, 999], false);
    keys(&mut f, "backspace");
    let before = f.listing.sent().len();
    let matches: Vec<_> = std::iter::once(0).chain(989..1000).collect();
    filter_rows(&mut f, "hi", names.len(), &matches, 2);
    assert!(
        drain_windows(&mut f, before, &names, 2) > 0,
        "widening requests newly visible matches"
    );
    assert!(assert_drawn_rows(&mut f, &names).contains(&989));
}

#[gpui::test]
fn r12_widening_refills_sparse_list(cx: &mut TestAppContext) {
    widen_sparse(cx, false);
}

#[gpui::test]
fn r12_widening_refills_sparse_grid(cx: &mut TestAppContext) {
    widen_sparse(cx, true);
}

fn switch_sparse(cx: &mut TestAppContext, grid: bool) {
    let matches: Vec<_> = (0..400).chain([999]).collect();
    let (mut f, names) = sparse(cx, grid, &matches, true);
    let before = f.listing.sent().len();
    f.update(|picker, cx| picker.set_view(if grid { "list" } else { "grid" }, cx));
    draw(&mut f);
    assert!(
        drain_windows(&mut f, before, &names, 2) > 0,
        "switch refills the new viewport"
    );
    assert_drawn_rows(&mut f, &names);
}

#[gpui::test]
fn r12_list_to_grid_refills(cx: &mut TestAppContext) {
    switch_sparse(cx, false);
}

#[gpui::test]
fn r12_grid_to_list_refills(cx: &mut TestAppContext) {
    switch_sparse(cx, true);
}

#[path = "browse_refresh_r12_readers_tests.rs"]
mod readers;

#[path = "browse_refresh_r13_recovery_tests.rs"]
mod recovery;
#[path = "browse_refresh_r13_viewport_tests.rs"]
mod viewport;

#[path = "browse_refresh_r14_routes_tests.rs"]
mod routes_r14;
#[path = "browse_refresh_r14_viewport_tests.rs"]
mod viewport_r14;

#[path = "browse_refresh_r15_tests.rs"]
mod r15;
#[path = "browse_refresh_r17_tests.rs"]
mod r17;
#[path = "browse_refresh_r18_tests.rs"]
mod r18;
#[path = "browse_refresh_r19_tests.rs"]
mod r19;

#[path = "browse_refresh_r20_tests.rs"]
mod r20;

#[path = "browse_refresh_r21_tests.rs"]
mod r21;

#[path = "browse_refresh_r22_tests.rs"]
mod r22;

#[path = "browse_refresh_r23_tests.rs"]
mod r23;

#[path = "browse_refresh_r24_tests.rs"]
mod r24;

#[path = "browse_refresh_r25_tests.rs"]
mod r25;

#[path = "browse_refresh_r26_tests.rs"]
mod r26;

#[path = "browse_refresh_r27_tests.rs"]
mod r27;

#[path = "browse_refresh_r28_tests.rs"]
mod r28;
