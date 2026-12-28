//! Round 22 controls: quiet refusal top alignment on both views and List scroll clamping.
use super::*;
use crate::g2::picker_portal::pointer_tests::notch;
use crate::g2::quick_look_overlay::scroller::overlay::Owner;
use gpui::{px, size, TestAppContext};

fn r22_row(name: &str) -> String {
    format!(r#"{{"n":"{name}","d":false,"s":3,"m":0,"p":33188,"i":"text-x-generic"}}"#)
}

fn r22_rows(f: &mut Fixture, start: usize, names: &[String], stamp: usize) {
    let rows: Vec<_> = names.iter().map(|name| r22_row(name.as_str())).collect();
    f.listing.say(Line::Reply(format!(
        r#"{{"t":"rows","start":{start},"rows":[{}],"listing":{stamp}}}"#,
        rows.join(",")
    )));
    f.cx.run_until_parked();
}

fn r22_drawn(picker: &Picker, cx: &gpui::App) -> Vec<usize> {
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

fn r22_frame(f: &mut Fixture) -> Vec<usize> {
    let picker = f.picker.clone();
    f.cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
        r22_drawn(picker.read(cx), cx)
    })
}

fn r22_list_calls(f: &Fixture) -> usize {
    f.listing
        .sent()
        .iter()
        .filter(|line| flea::json::field_str(line, "c").as_deref() == Some("list"))
        .count()
}

fn r22_requested_window(f: &Fixture, after: usize) -> Option<(usize, usize)> {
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

fn r22_missing_held(f: &mut Fixture, frame: &[usize]) -> Vec<usize> {
    f.update(|picker, cx| {
        let held = picker.browse.listing.read(cx).listing().held();
        frame
            .iter()
            .copied()
            .filter(|&index| held.row(index).is_none())
            .collect()
    })
}

fn r22_refused_window(generation: usize) -> String {
    format!(
        concat!(
            r#"{{"t":"error","where":"window","path":"/d","#,
            r#""msg":"mount not responding","pickerGen":{}}}"#
        ),
        generation
    )
}

fn r22_refresh_error_generation(f: &Fixture, before_reply: usize) -> usize {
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

#[gpui::test]
fn r22_refusal_grid_to_list_populates_every_drawn_row_across_thumb_sizes_and_frame_timing(
    cx: &mut TestAppContext,
) {
    for (thumb_name, draw_before_refusal) in [
        ("medium", false),
        ("large", false),
        ("largest", true),
        ("medium", true),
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
                view.set_thumbnail(crate::grid::geometry::ThumbSize::named(thumb_name));
            });
        });
        draw(&mut f);
        f.update(|picker, cx| picker.move_cursor(0, cx));
        draw(&mut f);
        let scroll_mark = f.listing.sent().len();
        drag_scrollbar(&mut f, true);
        let (start, count) = requested_window(&f, scroll_mark);
        assert!(start > 0, "the grid window sits below row zero");
        let end = (start + count).min(names.len());
        r22_rows(&mut f, start, &names[start..end], 1);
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
        r22_rows(&mut f, 0, &names[..1], 2);
        located(&mut f, &names[0], 0);
        let generation = r22_refresh_error_generation(&f, before_reply);
        let before_error = r22_list_calls(&f);
        let reply = r22_refused_window(generation);
        if draw_before_refusal {
            f.update(|picker, cx| picker.user_set_view("list", cx));
            let _ = r22_frame(&mut f);
            f.update(|picker, cx| picker.listing_line(&reply, cx));
        } else {
            f.update(|picker, cx| {
                picker.user_set_view("list", cx);
                picker.listing_line(&reply, cx);
            });
        }
        assert!(f.read(|picker| picker.browse.rows_stale()));
        assert_eq!(
            r22_list_calls(&f),
            before_error,
            "refused window never retries the list"
        );
        let frame = r22_frame(&mut f);
        assert!(
            !frame.is_empty(),
            "the List frame is non-empty for {thumb_name} draw_before_refusal={draw_before_refusal}"
        );
        let missing = r22_missing_held(&mut f, &frame);
        assert!(
            missing.is_empty(),
            "the List frame holds every drawn row for {thumb_name}: {missing:?}"
        );
        f.cx.run_until_parked();
        let settled = r22_frame(&mut f);
        assert!(
            !settled.is_empty(),
            "the settled List frame is non-empty for {thumb_name}"
        );
        let missing = r22_missing_held(&mut f, &settled);
        assert!(
            missing.is_empty(),
            "the settled List frame holds every drawn row for {thumb_name}: {missing:?}"
        );
        assert_eq!(
            r22_list_calls(&f),
            before_error,
            "first List draw never restarts the scan"
        );
        notch(&mut f, -3., false);
        assert_eq!(
            r22_list_calls(&f),
            before_error + 1,
            "fresh scroll retries the list once"
        );
    }
}

#[gpui::test]
fn r22_refusal_list_to_grid_populates_every_drawn_tile(cx: &mut TestAppContext) {
    let names: Vec<_> = (0..1000).map(|i| format!("file-{i:03}.txt")).collect();
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    f.cx.run_until_parked();
    listed_window(&mut f, &names, 1);
    focus_list(&mut f);
    f.cx.simulate_resize(size(px(1280.), px(800.)));
    draw(&mut f);
    f.update(|picker, cx| {
        picker.user_set_view("grid", cx);
        picker.browse.listing.update(cx, |view, _| {
            view.set_thumbnail(crate::grid::geometry::ThumbSize::named("largest"));
        });
    });
    draw(&mut f);
    f.update(|picker, cx| picker.user_set_view("list", cx));
    draw(&mut f);
    f.update(|picker, cx| picker.move_cursor(0, cx));
    draw(&mut f);
    let scroll_mark = f.listing.sent().len();
    drag_scrollbar(&mut f, true);
    let (start, count) = requested_window(&f, scroll_mark);
    assert!(start > 0, "the List window sits below row zero");
    let end = (start + count).min(names.len());
    r22_rows(&mut f, start, &names[start..end], 1);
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
    r22_rows(&mut f, 0, &names[..1], 2);
    located(&mut f, &names[0], 0);
    let generation = r22_refresh_error_generation(&f, before_reply);
    let before_error = r22_list_calls(&f);
    let reply = r22_refused_window(generation);
    f.update(|picker, cx| {
        picker.user_set_view("grid", cx);
        picker.listing_line(&reply, cx);
    });
    assert!(f.read(|picker| picker.browse.rows_stale()));
    assert_eq!(
        r22_list_calls(&f),
        before_error,
        "refused window never retries the list"
    );
    let frame = r22_frame(&mut f);
    assert!(!frame.is_empty(), "the Grid frame is non-empty");
    let missing = r22_missing_held(&mut f, &frame);
    assert!(
        missing.is_empty(),
        "the Grid frame holds every drawn tile: {missing:?}"
    );
    f.cx.run_until_parked();
    assert_eq!(
        r22_list_calls(&f),
        before_error,
        "first Grid draw never restarts the scan"
    );
}

#[gpui::test]
fn r22_out_of_range_list_scrollbar_during_switch_clamps_without_blank_frame(
    cx: &mut TestAppContext,
) {
    let names: Vec<_> = (0..1000).map(|i| format!("file-{i:03}.txt")).collect();
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    f.cx.run_until_parked();
    listed_window(&mut f, &names, 1);
    focus_list(&mut f);
    f.cx.simulate_resize(size(px(1280.), px(800.)));
    draw(&mut f);
    f.update(|picker, cx| {
        picker.user_set_view("grid", cx);
        picker.browse.listing.update(cx, |view, _| {
            view.set_thumbnail(crate::grid::geometry::ThumbSize::named("largest"));
        });
    });
    draw(&mut f);
    changed(&mut f);
    f.listing.say(Line::Reply(format!(
        r#"{{"t":"listed","n":{},"path":"/d","listing":2}}"#,
        names.len()
    )));
    f.cx.run_until_parked();
    let count = f.update(|picker, cx| picker.browse.listing.read(cx).window_size());
    r22_rows(&mut f, 0, &names[..count.min(names.len())], 2);
    let located_reply = format!(
        r#"{{"t":"located","directory":"/d","path":"/d/{}","index":0}}"#,
        names[0]
    );
    let mut mark = f.listing.sent().len();
    f.update(|picker, cx| {
        picker.user_set_view("list", cx);
        picker.listing_line(&located_reply, cx);
        picker.browse.listing.update(cx, |view, cx| {
            Owner::position(view, (0., 90_000.), cx);
        });
    });
    let frame = r22_frame(&mut f);
    assert!(
        !frame.is_empty(),
        "the first List frame after an out-of-range scroll is not blank"
    );
    for _ in 0..12 {
        f.cx.run_until_parked();
        if f.read(|picker| picker.listing.state) == "ready" {
            break;
        }
        if let Some((start, count)) = r22_requested_window(&f, mark) {
            let next = f.listing.sent().len();
            let end = (start + count).min(names.len());
            r22_rows(&mut f, start, &names[start..end], 2);
            mark = next;
            continue;
        }
        let _ = r22_frame(&mut f);
        f.cx.run_until_parked();
        if f.read(|picker| picker.listing.state) == "ready" {
            break;
        }
        if r22_requested_window(&f, mark).is_none() {
            break;
        }
    }
    assert_eq!(f.read(|picker| picker.listing.state), "ready");
    assert!(f.read(|picker| picker.browse.refresh.is_none()));
    assert!(
        scroll(&mut f) <= 40_000.,
        "List scroll clamps inside its extent"
    );
}
