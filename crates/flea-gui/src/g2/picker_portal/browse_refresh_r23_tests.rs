//! Round 23 controls: contiguous held-run reveal on quiet refusal.
use super::*;
use crate::g2::picker_portal::pointer_tests::notch;
use gpui::{px, size, TestAppContext};

fn r23_row(name: &str) -> String {
    format!(r#"{{"n":"{name}","d":false,"s":3,"m":0,"p":33188,"i":"text-x-generic"}}"#)
}

pub(super) fn r23_rows(f: &mut Fixture, start: usize, names: &[String], stamp: usize) {
    let rows: Vec<_> = names.iter().map(|name| r23_row(name.as_str())).collect();
    f.listing.say(Line::Reply(format!(
        r#"{{"t":"rows","start":{start},"rows":[{}],"listing":{stamp}}}"#,
        rows.join(",")
    )));
    f.cx.run_until_parked();
}

pub(super) fn r23_drawn(picker: &Picker, cx: &gpui::App) -> Vec<usize> {
    let view = picker.browse.listing.read(cx);
    if view.view_mode() == "grid" {
        view.grid_state()
            .borrow()
            .drawn()
            .iter()
            .map(|tile| tile.listing)
            .collect()
    } else {
        view.list_state()
            .borrow()
            .visible()
            .iter()
            .map(|row| row.index)
            .collect()
    }
}

pub(super) fn r23_frame(f: &mut Fixture) -> Vec<usize> {
    let picker = f.picker.clone();
    f.cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
        r23_drawn(picker.read(cx), cx)
    })
}

pub(super) fn r23_list_calls(f: &Fixture) -> usize {
    f.listing
        .sent()
        .iter()
        .filter(|line| flea::json::field_str(line, "c").as_deref() == Some("list"))
        .count()
}

pub(super) fn r23_requested_window(f: &Fixture, after: usize) -> Option<(usize, usize)> {
    let sent = f.listing.sent();
    let line = sent[after..]
        .iter()
        .rev()
        .find(|line| flea::json::field_str(line, "c").as_deref() == Some("window"))?;
    Some((
        flea::json::field_usize(line, "start")?,
        flea::json::field_usize(line, "count")?,
    ))
}

pub(super) fn r23_missing_held(f: &mut Fixture, frame: &[usize]) -> Vec<usize> {
    f.update(|picker, cx| {
        let held = picker.browse.listing.read(cx).listing().held();
        frame
            .iter()
            .copied()
            .filter(|&index| held.row(index).is_none())
            .collect()
    })
}

pub(super) fn r23_assert_held(f: &mut Fixture, frame: &[usize], label: &str) {
    assert!(
        r23_missing_held(f, frame).is_empty(),
        "{label} holds every drawn index: {frame:?}"
    );
}

pub(super) fn r23_refused_window(generation: usize) -> String {
    format!(
        concat!(
            r#"{{"t":"error","where":"window","path":"/d","#,
            r#""msg":"mount not responding","pickerGen":{}}}"#
        ),
        generation
    )
}

fn r23_refresh_error_generation(f: &Fixture, before_reply: usize) -> usize {
    let line = f.listing.sent()[before_reply..]
        .iter()
        .rev()
        .find(|line| {
            flea::json::field_str(line, "c").as_deref() == Some("window")
                && flea::json::field_usize(line, "pickerGen").is_some()
        })
        .cloned()
        .expect("refresh window request");
    let start = flea::json::field_usize(&line, "start").unwrap();
    assert!(start > 0, "refresh asks for the bottom window");
    flea::json::field_usize(&line, "pickerGen").unwrap()
}

fn r23_asked_filter(f: &Fixture) -> usize {
    let sent = f.listing.sent();
    let ask = sent
        .iter()
        .rev()
        .find(|line| line.contains(r#""c":"filter""#))
        .expect("filter request");
    flea::json::field_usize(ask, "id").unwrap()
}
pub(super) fn r23_filtered_close(f: &mut Fixture, query: &str, close: &[usize], stamp: usize) {
    let id = r23_asked_filter(f);
    f.listing.say(Line::Reply(format!(
        concat!(
            r#"{{"t":"filtered","id":{},"query":"{}","n":1000,"#,
            r#""rows":[],"close":{:?},"listing":{}}}"#
        ),
        id, query, close, stamp
    )));
    f.cx.run_until_parked();
}

fn r23_close_hits() -> Vec<usize> {
    let mut close = vec![0, 995];
    close.extend([1..=301, 900..=994, 996..=999].into_iter().flatten());
    close
}

#[gpui::test]
fn r23_refusal_held_edge_cursor_fills_list_viewport_without_loading_bars(cx: &mut TestAppContext) {
    for draw_before_refusal in [false, true] {
        let names: Vec<_> = (0..1000).map(|i| format!("file-{i:03}.txt")).collect();
        let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
        f.cx.run_until_parked();
        listed_window(&mut f, &names, 1);
        focus_list(&mut f);
        f.cx.simulate_resize(size(px(1280.), px(800.)));
        f.update(|picker, cx| {
            picker.user_set_view("grid", cx);
            picker.browse.listing.update(cx, |view, _| {
                view.set_thumbnail(crate::grid::geometry::ThumbSize::named("medium"));
            });
        });
        draw(&mut f);
        let mark = f.listing.sent().len();
        f.update(|picker, cx| picker.move_cursor(721, cx));
        draw(&mut f);
        if let Some((start, count)) = r23_requested_window(&f, mark) {
            let end = (start + count).min(names.len());
            r23_rows(&mut f, start, &names[start..end], 1);
            draw(&mut f);
        }
        let scroll_mark = f.listing.sent().len();
        drag_scrollbar(&mut f, true);
        let (start, count) = r23_requested_window(&f, scroll_mark).expect("bottom request");
        let end = (start + count).min(names.len());
        r23_rows(&mut f, start, &names[start..end], 1);
        draw(&mut f);
        let (held_start, held_len) = f.update(|picker, cx| {
            let view = picker.browse.listing.read(cx);
            let held = view.listing().held();
            (held.start, held.rows.len())
        });
        assert_eq!(held_start, 721, "bottom drag holds the cursor's window");
        assert_eq!(held_start + held_len, names.len());
        assert_eq!(f.read(|picker| picker.listing.cursor), 721);
        changed(&mut f);
        let before_reply = f.listing.sent().len();
        f.listing.say(Line::Reply(format!(
            r#"{{"t":"listed","n":{},"path":"/d","listing":2}}"#,
            names.len()
        )));
        f.cx.run_until_parked();
        r23_rows(&mut f, 656, &names[656..786], 2);
        located(&mut f, &names[721], 721);
        let generation = r23_refresh_error_generation(&f, before_reply);
        let reply = r23_refused_window(generation);
        let before_error = r23_list_calls(&f);
        if draw_before_refusal {
            f.update(|picker, cx| picker.user_set_view("list", cx));
            let _ = r23_frame(&mut f);
            f.update(|picker, cx| picker.listing_line(&reply, cx));
        } else {
            f.update(|picker, cx| {
                picker.user_set_view("list", cx);
                picker.listing_line(&reply, cx);
            });
        }
        assert!(f.read(|picker| picker.browse.rows_stale()));
        assert_eq!(r23_list_calls(&f), before_error, "refusal never retries");
        assert_eq!(f.read(|picker| picker.listing.cursor), 721);
        let frame = r23_frame(&mut f);
        assert!(
            frame.contains(&721),
            "first List frame draws 721: {frame:?}"
        );
        r23_assert_held(&mut f, &frame, "first List frame");
        f.cx.run_until_parked();
        let settled = r23_frame(&mut f);
        assert!(
            settled.contains(&721),
            "settled frame draws 721: {settled:?}"
        );
        r23_assert_held(&mut f, &settled, "settled List frame");
        assert_eq!(
            r23_list_calls(&f),
            before_error,
            "first List draw does not rescan"
        );
        notch(&mut f, -3., false);
        assert_eq!(
            r23_list_calls(&f),
            before_error + 1,
            "fresh scroll retries the list once"
        );
    }
}

fn r23_ranked_refusal(cx: &mut TestAppContext, start_grid: bool, draw_before_refusal: bool) {
    let names: Vec<_> = (0..1000).map(|i| format!("file-{i:03}.txt")).collect();
    let close = r23_close_hits();
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    f.cx.run_until_parked();
    listed_window(&mut f, &names, 1);
    focus_list(&mut f);
    f.cx.simulate_resize(size(px(1280.), px(800.)));
    let thumb = if start_grid { "medium" } else { "largest" };
    if start_grid {
        f.update(|picker, cx| picker.user_set_view("grid", cx));
    }
    f.update(|picker, cx| {
        picker.browse.listing.update(cx, |view, _| {
            view.set_thumbnail(crate::grid::geometry::ThumbSize::named(thumb));
        });
    });
    draw(&mut f);
    f.update(|picker, cx| picker.move_cursor(0, cx));
    draw(&mut f);
    begin(&mut f, "f");
    draw(&mut f);
    let after = f.listing.sent().len();
    r23_filtered_close(&mut f, "f", &close, 1);
    drain_windows(&mut f, after, &names, 1);
    assert_eq!(f.read(|picker| picker.listing.cursor), 0);
    let scroll_mark = f.listing.sent().len();
    drag_scrollbar(&mut f, true);
    let (start, count) = r23_requested_window(&f, scroll_mark).expect("bottom request");
    assert!(start > 0, "the bottom window sits below row zero");
    let end = (start + count).min(names.len());
    r23_rows(&mut f, start, &names[start..end], 1);
    draw(&mut f);
    f.update(|picker, cx| {
        let held = picker.browse.listing.read(cx).listing().held();
        assert!(held.row(995).is_some(), "bottom window holds isolated rank");
    });
    changed(&mut f);
    let before_reply = f.listing.sent().len();
    listed_window(&mut f, &names, 2);
    located(&mut f, &names[0], 0);
    r23_filtered_close(&mut f, "f", &close, 2);
    let generation = r23_refresh_error_generation(&f, before_reply);
    let reply = r23_refused_window(generation);
    let before_error = r23_list_calls(&f);
    let dest = if start_grid { "list" } else { "grid" };
    if draw_before_refusal {
        f.update(|picker, cx| picker.user_set_view(dest, cx));
        let _ = r23_frame(&mut f);
        f.update(|picker, cx| picker.listing_line(&reply, cx));
    } else {
        f.update(|picker, cx| {
            picker.user_set_view(dest, cx);
            picker.listing_line(&reply, cx);
        });
    }
    assert!(f.read(|picker| picker.browse.rows_stale()));
    assert_eq!(f.read(|picker| picker.listing.cursor), 0);
    assert_eq!(r23_list_calls(&f), before_error, "refusal never retries");
    let label = if start_grid {
        "grid-to-list"
    } else {
        "list-to-grid"
    };
    let frame = r23_frame(&mut f);
    assert!(!frame.is_empty(), "first switched frame is not empty");
    r23_assert_held(&mut f, &frame, &format!("first {label} frame"));
    f.cx.run_until_parked();
    let settled = r23_frame(&mut f);
    r23_assert_held(&mut f, &settled, &format!("settled {label} frame"));
    assert_eq!(
        r23_list_calls(&f),
        before_error,
        "first draw does not rescan"
    );
    assert_eq!(f.read(|picker| picker.listing.cursor), 0);
}

#[gpui::test]
fn r23_refusal_ranked_filter_both_directions_land_on_contiguous_held_run(cx: &mut TestAppContext) {
    for (start_grid, draw_before_refusal) in
        [(false, false), (false, true), (true, false), (true, true)]
    {
        r23_ranked_refusal(cx, start_grid, draw_before_refusal);
    }
}

#[gpui::test]
fn r23_refusal_list_to_grid_all_thumb_sizes_and_orders(cx: &mut TestAppContext) {
    for (thumb, draw_before_refusal) in [
        ("medium", false),
        ("medium", true),
        ("large", false),
        ("large", true),
        ("largest", false),
        ("largest", true),
    ] {
        let names: Vec<_> = (0..1000).map(|i| format!("file-{i:03}.txt")).collect();
        let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
        f.cx.run_until_parked();
        listed_window(&mut f, &names, 1);
        focus_list(&mut f);
        f.cx.simulate_resize(size(px(1280.), px(800.)));
        f.update(|picker, cx| {
            picker.user_set_view("grid", cx);
            picker.browse.listing.update(cx, |view, _| {
                view.set_thumbnail(crate::grid::geometry::ThumbSize::named(thumb));
            });
        });
        draw(&mut f);
        f.update(|picker, cx| picker.user_set_view("list", cx));
        draw(&mut f);
        f.update(|picker, cx| picker.move_cursor(0, cx));
        draw(&mut f);
        let scroll_mark = f.listing.sent().len();
        drag_scrollbar(&mut f, true);
        let (start, count) = r23_requested_window(&f, scroll_mark).expect("bottom request");
        assert!(start > 0, "the List bottom window sits below row zero");
        let end = (start + count).min(names.len());
        r23_rows(&mut f, start, &names[start..end], 1);
        draw(&mut f);
        assert!(
            f.update(|picker, cx| picker
                .browse
                .listing
                .read(cx)
                .listing()
                .held()
                .row(0)
                .is_none()),
            "row zero is no longer held after scrolling away"
        );
        changed(&mut f);
        let before_reply = f.listing.sent().len();
        f.listing.say(Line::Reply(format!(
            r#"{{"t":"listed","n":{},"path":"/d","listing":2}}"#,
            names.len()
        )));
        f.cx.run_until_parked();
        r23_rows(&mut f, 0, &names[..1], 2);
        located(&mut f, &names[0], 0);
        let generation = r23_refresh_error_generation(&f, before_reply);
        let reply = r23_refused_window(generation);
        let before_error = r23_list_calls(&f);
        if draw_before_refusal {
            f.update(|picker, cx| picker.user_set_view("grid", cx));
            let _ = r23_frame(&mut f);
            f.update(|picker, cx| picker.listing_line(&reply, cx));
        } else {
            f.update(|picker, cx| {
                picker.user_set_view("grid", cx);
                picker.listing_line(&reply, cx);
            });
        }
        assert!(f.read(|picker| picker.browse.rows_stale()));
        assert_eq!(
            r23_list_calls(&f),
            before_error,
            "refused window never retries the list"
        );
        let label = format!("{thumb} draw_before={draw_before_refusal}");
        let frame = r23_frame(&mut f);
        assert!(!frame.is_empty(), "the Grid frame for {thumb} is non-empty");
        r23_assert_held(&mut f, &frame, &format!("first Grid {label}"));
        f.cx.run_until_parked();
        let settled = r23_frame(&mut f);
        r23_assert_held(&mut f, &settled, &format!("settled Grid {label}"));
        assert_eq!(
            r23_list_calls(&f),
            before_error,
            "first Grid draw never restarts the scan"
        );
    }
}
