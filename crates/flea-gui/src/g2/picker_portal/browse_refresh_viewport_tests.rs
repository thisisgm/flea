//! Edited filters and manual scroll across refresh windows.
use super::super::super::super::move_tests::reply_rows;
use super::super::activation::filter_rows;
use super::*;

fn requested_window(f: &Fixture, after: usize) -> (usize, usize) {
    let sent = f.listing.sent();
    let line = sent[after..]
        .iter()
        .rev()
        .find(|line| flea::json::field_str(line, "c").as_deref() == Some("window"))
        .expect("requested window");
    (
        flea::json::field_usize(line, "start").unwrap(),
        flea::json::field_usize(line, "count").unwrap(),
    )
}

fn end_then_drag(cx: &mut TestAppContext, grid: bool, filtered: bool) {
    let names: Vec<_> = (0..1000).map(|i| format!("file-{i:03}.txt")).collect();
    let matches: Vec<_> = (0..names.len()).collect();
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    f.cx.run_until_parked();
    let first_window = |f: &mut Fixture, stamp| {
        let count = f.update(|picker, cx| picker.browse.listing.read(cx).window_size());
        f.listing.say(Line::Reply(format!(
            r#"{{"t":"listed","n":1000,"path":"/d","listing":{stamp}}}"#
        )));
        reply_rows(f, 0, &names[..count], stamp);
    };
    first_window(&mut f, 1);
    focus_list(&mut f);
    if grid {
        set_grid(&mut f);
    }
    if filtered {
        begin(&mut f, "file-");
        filter_rows(&mut f, "file-", names.len(), &matches, 1);
        f.update(|picker, cx| {
            picker.find_update(
                |owner, pane| {
                    owner.commit(pane);
                    None
                },
                cx,
            );
        });
    }
    changed(&mut f);
    keys(&mut f, "end");
    assert_eq!(f.read(|picker| picker.listing.cursor), 999);
    assert!(visible(&mut f));
    drag_scrollbar_to_top(&mut f);
    assert_eq!(scroll(&mut f), 0.);

    let before = f.listing.sent().len();
    first_window(&mut f, 2);
    if filtered {
        filter_rows(&mut f, "file-", names.len(), &matches, 2);
    }
    let mut window = requested_window(&f, before);
    assert!((window.0..window.0 + window.1).contains(&999));
    for _ in 0..2 {
        let before = f.listing.sent().len();
        let (start, count) = window;
        reply_rows(
            &mut f,
            start,
            &names[start..(start + count).min(names.len())],
            2,
        );
        if f.read(|picker| picker.listing.state) == "ready" {
            break;
        }
        window = requested_window(&f, before);
        assert_eq!(window.0, 0);
    }
    assert_eq!(f.read(|picker| picker.listing.state), "ready");
    assert_eq!(scroll(&mut f), 0.);
    assert_eq!(f.read(|picker| picker.listing.cursor), 999);
    assert_eq!(
        f.read(|picker| picker.listing.cursor_file.clone())
            .as_deref(),
        Some("file-999.txt")
    );
    assert!(f.update(|picker, cx| picker
        .browse
        .listing
        .read(cx)
        .listing()
        .held()
        .row(0)
        .is_some()));
}

#[gpui::test]
fn r9_filtered_list_keeps_visible_rows_after_end_and_drag(cx: &mut TestAppContext) {
    end_then_drag(cx, false, true);
}

#[gpui::test]
fn r9_filtered_grid_keeps_visible_rows_after_end_and_drag(cx: &mut TestAppContext) {
    end_then_drag(cx, true, true);
}

#[gpui::test]
fn r10_unfiltered_list_keeps_visible_rows_after_end_and_drag(cx: &mut TestAppContext) {
    end_then_drag(cx, false, false);
}

#[gpui::test]
fn r10_unfiltered_grid_keeps_visible_rows_after_end_and_drag(cx: &mut TestAppContext) {
    end_then_drag(cx, true, false);
}

fn edit_then_scroll(cx: &mut TestAppContext, grid: bool, cursor_held: bool) {
    let mut names: Vec<_> = (0..1000).map(|i| format!("file-{i:03}.txt")).collect();
    let (old_cursor, target, matches) = if cursor_held {
        names[0] = "a-000.txt".into();
        (0, 1, (1..1000).collect::<Vec<_>>())
    } else {
        names[999] = "other.txt".into();
        (999, 0, (0..999).collect())
    };
    let mut f = ready(cx, &names);
    if grid {
        set_grid(&mut f);
    }
    f.update(|picker, cx| picker.move_cursor(old_cursor, cx));
    assert!(visible(&mut f));
    changed(&mut f);
    begin(&mut f, "file-");
    draw(&mut f);
    if cursor_held {
        drag_scrollbar(&mut f, true);
    } else {
        let before = scroll(&mut f);
        notch(&mut f, 3., false);
        assert!(scroll(&mut f) < before);
    }
    let (count, expected_scroll, top) = f.update(|picker, cx| {
        let view = picker.browse.listing.read(cx);
        let (scroll, drawn) = view.refreshed_viewport(
            &view.listing().held(),
            Some(&matches),
            target,
            None,
            false,
            false,
        );
        (view.window_size(), scroll, matches[drawn.start])
    });
    assert!(top > count);

    let start = if cursor_held { 0 } else { names.len() - count };
    f.listing.say(Line::Reply(
        r#"{"t":"listed","n":1000,"path":"/d","listing":2}"#.into(),
    ));
    reply_rows(&mut f, start, &names[start..start + count], 2);
    locate_requested_row(&mut f, &names);
    let mut before = f.listing.sent().len();
    filter_rows(&mut f, "file-", names.len(), &matches, 2);
    if !cursor_held {
        let (start, count) = requested_window(&f, before);
        assert_eq!(start, target);
        before = f.listing.sent().len();
        reply_rows(&mut f, start, &names[start..start + count], 2);
    }
    assert_eq!(
        f.read(|picker| picker.listing.state),
        "loading",
        "visible rows are still out"
    );
    let (start, count) = requested_window(&f, before);
    assert!((start..start + count).contains(&top));
    reply_rows(
        &mut f,
        start,
        &names[start..(start + count).min(names.len())],
        2,
    );

    assert_eq!(f.read(|picker| picker.listing.state), "ready");
    assert_eq!(scroll(&mut f), expected_scroll);
    assert_eq!(f.read(|picker| picker.listing.cursor), target);
    assert_eq!(
        f.read(|picker| picker.listing.cursor_file.clone())
            .as_deref(),
        Some(names[target].as_str())
    );
    assert!(f.update(|picker, cx| picker
        .browse
        .listing
        .read(cx)
        .listing()
        .held()
        .row(top)
        .is_some()));
    assert!(!visible(&mut f));
}

#[gpui::test]
fn r10_list_edit_waits_for_visible_rows_with_cursor_held(cx: &mut TestAppContext) {
    edit_then_scroll(cx, false, true);
}

#[gpui::test]
fn r10_grid_edit_waits_for_visible_rows_with_cursor_held(cx: &mut TestAppContext) {
    edit_then_scroll(cx, true, true);
}

#[gpui::test]
fn r10_list_edit_waits_for_visible_rows_after_resolving_cursor(cx: &mut TestAppContext) {
    edit_then_scroll(cx, false, false);
}

#[gpui::test]
fn r10_grid_edit_waits_for_visible_rows_after_resolving_cursor(cx: &mut TestAppContext) {
    edit_then_scroll(cx, true, false);
}

fn edit_reveal(
    cx: &mut TestAppContext,
    grid: bool,
    held_answer: bool,
    move_during_refresh: bool,
    manual: bool,
) {
    let names: Vec<_> = (0..200)
        .map(|i| format!("{}-{i:03}.txt", if i < 60 { "a" } else { "z" }))
        .collect();
    let mut f = ready(cx, &names);
    if grid {
        set_grid(&mut f);
    }
    if move_during_refresh {
        changed(&mut f);
        f.update(|picker, cx| picker.move_cursor(150, cx));
    } else {
        f.update(|picker, cx| picker.move_cursor(60, cx));
        if !held_answer {
            changed(&mut f);
        }
    }
    assert!(visible(&mut f));
    assert!(scroll(&mut f) > 0.);
    let (query, rows, target) = if move_during_refresh {
        ("a", (0..60).collect::<Vec<_>>(), 0)
    } else {
        ("z", (60..200).collect::<Vec<_>>(), 60)
    };
    begin(&mut f, query);
    if held_answer {
        changed(&mut f);
    }
    if manual {
        let before = scroll(&mut f);
        notch(&mut f, 3., false);
        assert_ne!(scroll(&mut f), before);
    }
    if held_answer {
        filter_rows(&mut f, query, names.len(), &rows, 1);
        assert_eq!(f.read(|picker| picker.listing.cursor), target);
        assert_eq!(visible(&mut f), !manual, "held filter answer");
    }
    snapshot(&mut f, &names, 2);
    locate_requested_row(&mut f, &names);
    filter_rows(&mut f, query, names.len(), &rows, 2);
    assert_eq!(f.read(|picker| picker.listing.state), "ready");
    assert_eq!(f.read(|picker| picker.listing.cursor), target);
    assert_eq!(visible(&mut f), !manual, "staged filter answer");
}

#[gpui::test]
fn r9_staged_list_edit_reveals_focus_after_a_move(cx: &mut TestAppContext) {
    edit_reveal(cx, false, false, true, false);
}

#[gpui::test]
fn r9_staged_grid_edit_reveals_focus_after_a_move(cx: &mut TestAppContext) {
    edit_reveal(cx, true, false, true, false);
}

#[gpui::test]
fn r9_held_list_edit_keeps_the_same_file_visible(cx: &mut TestAppContext) {
    edit_reveal(cx, false, true, false, false);
}

#[gpui::test]
fn r9_held_grid_edit_keeps_the_same_file_visible(cx: &mut TestAppContext) {
    edit_reveal(cx, true, true, false, false);
}

#[gpui::test]
fn r9_staged_list_edit_keeps_the_same_file_visible(cx: &mut TestAppContext) {
    edit_reveal(cx, false, false, false, false);
}

#[gpui::test]
fn r9_staged_grid_edit_keeps_the_same_file_visible(cx: &mut TestAppContext) {
    edit_reveal(cx, true, false, false, false);
}

#[gpui::test]
fn r9_guard_manual_scroll_overrides_filter_reveal(cx: &mut TestAppContext) {
    for grid in [false, true] {
        edit_reveal(cx, grid, false, true, true);
        edit_reveal(cx, grid, false, false, true);
        edit_reveal(cx, grid, true, false, true);
    }
}

#[path = "browse_refresh_visible_rows_tests.rs"]
mod visible_rows;
