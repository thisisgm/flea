//! Round 21 controls: user scroll during a pending switch refresh and refused-row reveal.
use super::*;
use crate::g2::quick_look_overlay::scroller::overlay::Owner;
use gpui::{px, size, TestAppContext};

fn r21_row(name: &str) -> String {
    format!(r#"{{"n":"{name}","d":false,"s":3,"m":0,"p":33188,"i":"text-x-generic"}}"#)
}

fn r21_rows(f: &mut Fixture, start: usize, names: &[String], stamp: usize) {
    let rows: Vec<_> = names.iter().map(|name| r21_row(name.as_str())).collect();
    f.listing.say(Line::Reply(format!(
        r#"{{"t":"rows","start":{start},"rows":[{}],"listing":{stamp}}}"#,
        rows.join(",")
    )));
    f.cx.run_until_parked();
}

fn r21_drawn(picker: &Picker, cx: &gpui::App) -> Vec<usize> {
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

fn r21_frame(f: &mut Fixture) -> Vec<usize> {
    let picker = f.picker.clone();
    f.cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
        r21_drawn(picker.read(cx), cx)
    })
}

fn r21_list_calls(f: &Fixture) -> usize {
    f.listing
        .sent()
        .iter()
        .filter(|line| flea::json::field_str(line, "c").as_deref() == Some("list"))
        .count()
}

fn r21_requested_window(f: &Fixture, after: usize) -> Option<(usize, usize)> {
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

fn r21_missing_held(f: &mut Fixture, frame: &[usize]) -> Vec<usize> {
    f.update(|picker, cx| {
        let held = picker.browse.listing.read(cx).listing().held();
        frame
            .iter()
            .copied()
            .filter(|&index| held.row(index).is_none())
            .collect()
    })
}

fn r21_finish_frame(f: &mut Fixture, names: &[String], mut mark: usize) -> Vec<usize> {
    for _ in 0..12 {
        f.cx.run_until_parked();
        if f.read(|picker| picker.listing.state) == "ready" {
            return r21_frame(f);
        }
        if let Some((start, count)) = r21_requested_window(f, mark) {
            let next = f.listing.sent().len();
            let end = (start + count).min(names.len());
            r21_rows(f, start, &names[start..end], 2);
            mark = next;
            continue;
        }
        let _ = r21_frame(f);
        f.cx.run_until_parked();
        if f.read(|picker| picker.listing.state) == "ready" {
            return r21_frame(f);
        }
        if r21_requested_window(f, mark).is_none() {
            break;
        }
    }
    panic!("refresh stayed loading: {}", f.read(|p| p.listing.state));
}

fn r21_switched_fixture<'a>(
    cx: &'a mut TestAppContext,
    start_grid: bool,
) -> (Fixture<'a>, Vec<String>) {
    let old: Vec<_> = (0..1000).map(|i| format!("file-{i:03}.txt")).collect();
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    f.cx.run_until_parked();
    listed_window(&mut f, &old, 1);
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
    if !start_grid {
        f.update(|picker, cx| picker.user_set_view("list", cx));
        draw(&mut f);
    }
    let mut names = vec!["new.txt".to_owned()];
    names.extend(old);
    (f, names)
}

fn r21_stage_switch(f: &mut Fixture, names: &[String]) {
    changed(f);
    assert_eq!(
        f.read(|picker| picker.listing.state),
        "loading",
        "watch refresh starts"
    );
    f.listing.say(Line::Reply(format!(
        r#"{{"t":"listed","n":{},"path":"/d","listing":2}}"#,
        names.len()
    )));
    f.cx.run_until_parked();
    let count = f.update(|picker, cx| picker.browse.listing.read(cx).window_size());
    r21_rows(f, 0, &names[..count.min(names.len())], 2);
}

#[gpui::test]
fn r21_wheel_before_first_switched_draw_finishes_refresh_in_list_and_grid(cx: &mut TestAppContext) {
    for start_grid in [false, true] {
        let (mut f, names) = r21_switched_fixture(cx, start_grid);
        let mode = if start_grid { "list" } else { "grid" };
        r21_stage_switch(&mut f, &names);
        let at = f.cx.debug_bounds("pk2-listing").unwrap().center();
        let mark = f.listing.sent().len();
        let located_reply = format!(
            r#"{{"t":"located","directory":"/d","path":"/d/{}","index":1}}"#,
            names[1]
        );
        f.update(|picker, cx| {
            picker.user_set_view(mode, cx);
            picker.listing_line(&located_reply, cx);
            assert_eq!(
                picker.listing.state, "loading",
                "staged refresh waits for the first switched draw"
            );
            picker.listing_wheel(
                &gpui::ScrollEvent {
                    position: at,
                    delta: gpui::ScrollDelta::Lines(gpui::point(0., -3.)),
                    modifiers: gpui::Modifiers::none(),
                    touch_phase: gpui::TouchPhase::Moved,
                    source: gpui::ScrollSource::Pointer,
                },
                cx,
            );
            assert!(
                picker.browse.listing.read(cx).scroll_y() > 0.,
                "wheel scroll lands before the first switched draw"
            );
        });
        let frame = r21_finish_frame(&mut f, &names, mark);
        assert!(!frame.is_empty(), "first switched frame draws rows");
        assert_eq!(f.read(|picker| picker.listing.state), "ready");
        assert!(f.read(|picker| picker.browse.refresh.is_none()));
        assert!(scroll(&mut f) > 0., "user scroll position survives commit");
        assert!(
            f.read(|picker| picker.listing.names.iter().any(|name| name == "new.txt")),
            "new file is present in the committed window"
        );
    }
}

#[gpui::test]
fn r21_scrollbar_before_first_switched_draw_finishes_refresh_in_list_and_grid(
    cx: &mut TestAppContext,
) {
    for start_grid in [false, true] {
        let (mut f, names) = r21_switched_fixture(cx, start_grid);
        let mode = if start_grid { "list" } else { "grid" };
        r21_stage_switch(&mut f, &names);
        let mark = f.listing.sent().len();
        let located_reply = format!(
            r#"{{"t":"located","directory":"/d","path":"/d/{}","index":1}}"#,
            names[1]
        );
        f.update(|picker, cx| {
            picker.user_set_view(mode, cx);
            picker.listing_line(&located_reply, cx);
            assert_eq!(
                picker.listing.state, "loading",
                "staged refresh waits for the first switched draw"
            );
            picker.browse.listing.update(cx, |view, cx| {
                Owner::position(view, (0., 480.), cx);
            });
            assert!(
                picker.browse.listing.read(cx).scroll_y() > 0.,
                "scrollbar position lands before the first switched draw"
            );
        });
        let frame = r21_finish_frame(&mut f, &names, mark);
        assert!(!frame.is_empty(), "first switched frame draws rows");
        assert_eq!(f.read(|picker| picker.listing.state), "ready");
        assert!(f.read(|picker| picker.browse.refresh.is_none()));
        assert!(scroll(&mut f) > 0., "user scroll position survives commit");
        assert!(
            f.read(|picker| picker.listing.names.iter().any(|name| name == "new.txt")),
            "new file is present in the committed window"
        );
    }
}

#[gpui::test]
fn r21_refusal_with_unheld_cursor_draws_populated_committed_list_rows(cx: &mut TestAppContext) {
    let names: Vec<_> = (0..1000).map(|i| format!("file-{i:03}.txt")).collect();
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    f.cx.run_until_parked();
    listed_window(&mut f, &names, 1);
    focus_list(&mut f);
    f.cx.simulate_resize(size(px(1280.), px(800.)));
    f.update(|picker, cx| {
        picker.user_set_view("grid", cx);
        picker.browse.listing.update(cx, |view, _| {
            view.set_thumbnail(crate::grid::geometry::ThumbSize::named("largest"));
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
    r21_rows(&mut f, start, &names[start..end], 1);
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
    let before_refresh = r21_list_calls(&f);
    changed(&mut f);
    assert_eq!(
        r21_list_calls(&f),
        before_refresh + 1,
        "watch refresh lists"
    );
    let before_reply = f.listing.sent().len();
    f.listing.say(Line::Reply(format!(
        r#"{{"t":"listed","n":{},"path":"/d","listing":2}}"#,
        names.len()
    )));
    f.cx.run_until_parked();
    r21_rows(&mut f, 0, &names[..1], 2);
    located(&mut f, &names[0], 0);
    let line = f.listing.sent()[before_reply..]
        .iter()
        .rev()
        .find(|line| {
            flea::json::field_str(line, "c").as_deref() == Some("window")
                && flea::json::field_usize(line, "pickerGen").is_some()
        })
        .cloned()
        .expect("refresh window request");
    assert!(
        flea::json::field_usize(&line, "start").unwrap() > 0,
        "refresh asks for the bottom window"
    );
    let generation = flea::json::field_usize(&line, "pickerGen").unwrap();
    let before_error = r21_list_calls(&f);
    let reply = format!(
        concat!(
            r#"{{"t":"error","where":"window","path":"/d","#,
            r#""msg":"mount not responding","pickerGen":{}}}"#
        ),
        generation
    );
    f.update(|picker, cx| {
        picker.user_set_view("list", cx);
        picker.listing_line(&reply, cx);
    });
    assert!(f.read(|picker| picker.browse.rows_stale()));
    assert_eq!(
        r21_list_calls(&f),
        before_error,
        "refused window never retries the list"
    );
    let frame = r21_frame(&mut f);
    assert!(!frame.is_empty(), "the List frame is non-empty");
    let missing = r21_missing_held(&mut f, &frame);
    assert!(
        missing.is_empty(),
        "the List frame holds every drawn row: {missing:?}"
    );
    f.cx.run_until_parked();
    let settled = r21_frame(&mut f);
    assert!(!settled.is_empty(), "the settled List frame is non-empty");
    let missing = r21_missing_held(&mut f, &settled);
    assert!(
        missing.is_empty(),
        "settled List frame holds every drawn row: {missing:?}"
    );
    assert_eq!(
        r21_list_calls(&f),
        before_error,
        "first List draw never restarts the scan"
    );
    notch(&mut f, -3., false);
    assert_eq!(
        r21_list_calls(&f),
        before_error + 1,
        "fresh scroll retries the list once"
    );
}
