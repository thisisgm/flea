use super::*;

fn listed_window(f: &mut Fixture, names: &[String], stamp: usize) {
    let count = f.update(|picker, cx| picker.browse.listing.read(cx).window_size());
    f.listing.say(Line::Reply(format!(
        r#"{{"t":"listed","n":{},"path":"/d","listing":{stamp}}}"#,
        names.len()
    )));
    reply_rows(f, 0, &names[..count], stamp);
}

fn open_folder<'a>(cx: &'a mut TestAppContext, names: &[String], grid: bool) -> Fixture<'a> {
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    f.cx.run_until_parked();
    listed_window(&mut f, names, 1);
    focus_list(&mut f);
    if grid {
        set_grid(&mut f);
    }
    draw(&mut f);
    f
}

fn commit_filter(f: &mut Fixture, names: &[String]) {
    begin(f, "file-");
    let matches: Vec<_> = (0..names.len()).collect();
    filter_rows(f, "file-", names.len(), &matches, 1);
    f.update(|picker, cx| {
        picker.find_update(
            |owner, pane| {
                owner.commit(pane);
                None
            },
            cx,
        );
    });
    draw(f);
}

fn supply_window(f: &mut Fixture, after: usize, names: &[String], stamp: usize) -> usize {
    let (start, count) = requested_window(f, after);
    let before = f.listing.sent().len();
    reply_rows(
        f,
        start,
        &names[start..(start + count).min(names.len())],
        stamp,
    );
    before
}

fn first_ready(f: &mut Fixture, mut after: usize, names: &[String]) {
    for _ in 0..3 {
        if f.read(|picker| picker.listing.state) == "ready" {
            break;
        }
        after = supply_window(f, after, names, 2);
    }
    assert_eq!(f.read(|picker| picker.listing.state), "ready");
}

fn drawn_indices(f: &mut Fixture) -> Vec<usize> {
    f.update(|picker, cx| {
        let view = picker.browse.listing.read(cx);
        let held = view.listing().held();
        let shown = view.shown();
        let (_, drawn) =
            view.refreshed_viewport(&held, shown, picker.listing.cursor, None, false, false);
        drawn.map(|at| shown.map_or(at, |rows| rows[at])).collect()
    })
}

fn assert_drawn_rows(f: &mut Fixture, names: &[String]) -> Vec<usize> {
    draw(f);
    let indices = drawn_indices(f);
    assert!(!indices.is_empty());
    f.update(|picker, cx| {
        let held = picker.browse.listing.read(cx).listing().held();
        for &index in &indices {
            assert_eq!(
                held.row(index).map(|row| row.name.as_str()),
                Some(names[index].as_str()),
                "missing drawn directory row {index} at ready"
            );
        }
    });
    indices
}

fn delete_offscreen_focus(cx: &mut TestAppContext, grid: bool, filtered: bool, during: bool) {
    let mut names: Vec<_> = (0..1000).map(|i| format!("file-{i:03}.txt")).collect();
    let mut f = open_folder(cx, &names, grid);
    if during {
        assert!(visible(&mut f));
        changed(&mut f);
    }
    let before = f.listing.sent().len();
    drag_scrollbar(&mut f, true);
    if !during {
        supply_window(&mut f, before, &names, 1);
    }
    if filtered {
        commit_filter(&mut f, &names);
    }
    assert!(!visible(&mut f));
    if !during {
        assert_drawn_rows(&mut f, &names);
        changed(&mut f);
    }
    names.remove(0);
    listed_window(&mut f, &names, 2);
    let before = f.listing.sent().len();
    located(&mut f, "file-000.txt", -1);
    if filtered {
        let matches: Vec<_> = (0..names.len()).collect();
        filter_rows(&mut f, "file-", names.len(), &matches, 2);
    }
    first_ready(&mut f, before, &names);
    assert_eq!(f.read(|picker| picker.listing.cursor), 0);
    assert_eq!(
        f.read(|picker| picker.listing.cursor_file.clone())
            .as_deref(),
        Some("file-001.txt")
    );
    assert_eq!(assert_drawn_rows(&mut f, &names).last(), Some(&998));
    assert!(!visible(&mut f));
}

#[gpui::test]
fn r11_filtered_list_keeps_rows_when_offscreen_focus_is_deleted(cx: &mut TestAppContext) {
    delete_offscreen_focus(cx, false, true, false);
}

#[gpui::test]
fn r11_filtered_grid_keeps_rows_when_offscreen_focus_is_deleted(cx: &mut TestAppContext) {
    delete_offscreen_focus(cx, true, true, false);
}

#[gpui::test]
fn r11_plain_list_keeps_rows_when_offscreen_focus_is_deleted(cx: &mut TestAppContext) {
    delete_offscreen_focus(cx, false, false, false);
}

#[gpui::test]
fn r11_plain_grid_keeps_rows_when_offscreen_focus_is_deleted(cx: &mut TestAppContext) {
    delete_offscreen_focus(cx, true, false, false);
}

#[gpui::test]
fn r11_scrolled_anchor_keeps_rows_when_focus_is_deleted(cx: &mut TestAppContext) {
    delete_offscreen_focus(cx, false, false, true);
}

fn clear_then_drag(cx: &mut TestAppContext, grid: bool) {
    let names: Vec<_> = (0..1000).map(|i| format!("file-{i:03}.txt")).collect();
    let mut f = open_folder(cx, &names, grid);
    commit_filter(&mut f, &names);
    changed(&mut f);
    keys(&mut f, "end");
    assert_eq!(f.read(|picker| picker.listing.cursor), 999);
    keys(&mut f, "escape");
    assert!(f.read(|picker| picker.find.owner.query().is_empty()));
    assert!(visible(&mut f));
    drag_scrollbar_to_top(&mut f);

    let before = f.listing.sent().len();
    listed_window(&mut f, &names, 2);
    let (start, _) = requested_window(&f, before);
    assert!(start > 0);
    let after = supply_window(&mut f, before, &names, 2);
    assert_eq!(f.read(|picker| picker.listing.state), "loading");
    let (start, _) = requested_window(&f, after);
    assert_eq!(start, 0);
    supply_window(&mut f, after, &names, 2);

    assert_eq!(f.read(|picker| picker.listing.state), "ready");
    assert_eq!(f.read(|picker| picker.listing.cursor), 999);
    assert_eq!(scroll(&mut f), 0.);
    assert_eq!(assert_drawn_rows(&mut f, &names).first(), Some(&0));
}

#[gpui::test]
fn r11_list_keeps_rows_after_filtered_end_escape_and_drag(cx: &mut TestAppContext) {
    clear_then_drag(cx, false);
}

#[gpui::test]
fn r11_grid_keeps_rows_after_filtered_end_escape_and_drag(cx: &mut TestAppContext) {
    clear_then_drag(cx, true);
}

fn sparse_hits(cx: &mut TestAppContext, grid: bool) {
    let matches: Vec<_> = (1..=400).chain([999]).collect();
    let names: Vec<_> = (0..1000)
        .map(|i| {
            if (1..=400).contains(&i) || i == 999 {
                format!("{i:03}-hit.txt")
            } else {
                format!("{i:03}.txt")
            }
        })
        .collect();
    let mut f = open_folder(cx, &names, grid);
    changed(&mut f);
    begin(&mut f, "hit");
    draw(&mut f);
    drag_scrollbar(&mut f, true);
    let expected_scroll = f.update(|picker, cx| {
        let view = picker.browse.listing.read(cx);
        let held = view.listing().held();
        assert!(599 > view.window_size());
        view.refreshed_viewport(&held, Some(&matches), 1, None, false, false)
            .0
    });
    listed_window(&mut f, &names, 2);
    located(&mut f, &names[0], 0);
    let before = f.listing.sent().len();
    filter_rows(&mut f, "hit", names.len(), &matches, 2);
    first_ready(&mut f, before, &names);

    assert_eq!(scroll(&mut f), expected_scroll);
    assert_eq!(f.read(|picker| picker.listing.cursor), 1);
    let drawn = assert_drawn_rows(&mut f, &names);
    assert!(drawn.contains(&400));
    assert_eq!(drawn.last(), Some(&999));
    f.update(|picker, cx| {
        let held = picker.browse.listing.read(cx).listing().held();
        assert_eq!(held.rows.len(), drawn.len(), "only drawn rows are retained");
    });
}

#[gpui::test]
fn r11_sparse_filtered_list_keeps_all_drawn_matches(cx: &mut TestAppContext) {
    sparse_hits(cx, false);
}

#[gpui::test]
fn r11_sparse_filtered_grid_keeps_all_drawn_matches(cx: &mut TestAppContext) {
    sparse_hits(cx, true);
}

#[path = "browse_refresh_r12_tests.rs"]
mod r12;
