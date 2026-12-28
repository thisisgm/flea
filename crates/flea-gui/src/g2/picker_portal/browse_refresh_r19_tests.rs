//! Round 19 controls: keyboard wake, staged switch reveal, refused refresh and Frame 1 knob.
use super::*;
use crate::g2::quick_look_overlay::scroller::overlay::Owner;
use gpui::{point, px, size, Modifiers, ScrollDelta, TestAppContext, TouchPhase};

fn r19_row(name: &str) -> String {
    format!(r#"{{"n":"{name}","d":false,"s":3,"m":0,"p":33188,"i":"text-x-generic"}}"#)
}

fn r19_rows(f: &mut Fixture, start: usize, names: &[String], stamp: usize) {
    let rows: Vec<_> = names.iter().map(|name| r19_row(name.as_str())).collect();
    f.listing.say(Line::Reply(format!(
        r#"{{"t":"rows","start":{start},"rows":[{}],"listing":{stamp}}}"#,
        rows.join(",")
    )));
    f.cx.run_until_parked();
}

fn r19_drawn(picker: &Picker, cx: &gpui::App) -> Vec<usize> {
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

fn r19_frame(f: &mut Fixture) -> Vec<usize> {
    let picker = f.picker.clone();
    f.cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
        r19_drawn(picker.read(cx), cx)
    })
}

fn r19_keyboard_fixture<'a>(cx: &'a mut TestAppContext, grid: bool) -> Fixture<'a> {
    let names: Vec<_> = (0..200).map(|i| format!("file-{i:03}.txt")).collect();
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    f.cx.run_until_parked();
    snapshot(&mut f, &names, 1);
    focus_list(&mut f);
    f.cx.simulate_resize(size(px(1280.), px(800.)));
    if grid {
        f.update(|picker, cx| {
            picker.user_set_view("grid", cx);
            picker.browse.listing.update(cx, |view, _| {
                view.set_thumbnail(crate::grid::geometry::ThumbSize::named("largest"));
            });
        });
    }
    draw(&mut f);
    f
}

fn r19_keyboard_wake_key(cx: &mut TestAppContext, grid: bool, key: &str) {
    let mut f = r19_keyboard_fixture(cx, grid);
    if key == "home" {
        keys(&mut f, "end");
        draw(&mut f);
        f.cx.executor()
            .advance_clock(std::time::Duration::from_millis(
                flea::ui_logic_preview_core::scroll::HOLD_MS + 1,
            ));
        f.cx.run_until_parked();
        draw(&mut f);
        assert!(
            !f.update(|picker, cx| picker.browse.listing.read(cx).bar_shown()),
            "the bar clears after the hold before Home"
        );
    }
    let before = f.update(|picker, cx| picker.browse.listing.read(cx).scroll_revision());
    let scroll_before = f.update(|picker, cx| picker.browse.listing.read(cx).scroll_y());
    if key == "down" {
        for _ in 0..60 {
            f.cx.simulate_keystrokes("down");
            f.cx.run_until_parked();
        }
    } else {
        keys(&mut f, key);
    }
    let moved = f.update(|picker, cx| picker.browse.listing.read(cx).scroll_y()) != scroll_before;
    assert!(moved, "{key} must scroll the {grid} view");
    r19_frame(&mut f);
    let (revision, shown) = f.update(|picker, cx| {
        let view = picker.browse.listing.read(cx);
        (view.scroll_revision(), view.bar_shown())
    });
    assert_eq!(
        revision, before,
        "{key} cursor reveal must not raise scroll revision"
    );
    assert!(shown, "{key} keyboard scroll must wake the scrollbar");
}

#[gpui::test]
fn r19_keyboard_scroll_wakes_scrollbar_without_raising_scroll_revision(cx: &mut TestAppContext) {
    for grid in [false, true] {
        for key in ["down", "pagedown", "end", "home"] {
            r19_keyboard_wake_key(cx, grid, key);
        }
    }
    let mut f = r19_keyboard_fixture(cx, false);
    let down = ScrollDelta::Pixels(point(px(0.), px(-100000.)));
    wheel(&mut f, down, false, TouchPhase::Moved);
    assert!(f.update(|picker, cx| picker.browse.listing.read(cx).scroll_y()) > 0.);
    wheel(&mut f, down, false, TouchPhase::Moved);
    r19_frame(&mut f);
    assert!(
        f.update(|picker, cx| picker.browse.listing.read(cx).bar_shown()),
        "a second clamped wheel event keeps the scrollbar awake"
    );
}

fn r19_pending_switch_refresh(cx: &mut TestAppContext, start_grid: bool) {
    let old: Vec<_> = (0..120).map(|i| format!("file-{i:03}.txt")).collect();
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    f.cx.run_until_parked();
    snapshot(&mut f, &old, 1);
    focus_list(&mut f);
    f.cx.simulate_resize(size(px(1280.), px(800.)));
    if start_grid {
        f.update(|picker, cx| {
            picker.user_set_view("grid", cx);
            picker.browse.listing.update(cx, |view, _| {
                view.set_thumbnail(crate::grid::geometry::ThumbSize::named("largest"));
            });
        });
        draw(&mut f);
    }
    f.update(|picker, cx| picker.move_cursor(0, cx));
    draw(&mut f);
    f.update(|picker, cx| {
        picker
            .browse
            .listing
            .update(cx, |view, _| view.set_scroll(500.));
    });
    draw(&mut f);
    let mode = if start_grid { "list" } else { "grid" };
    let picker = f.picker.clone();
    let first = f.cx.update(|window, cx| {
        picker.update(cx, |picker, cx| {
            picker.user_set_view(mode, cx);
            if !start_grid {
                picker.browse.listing.update(cx, |view, _| {
                    view.set_thumbnail(crate::grid::geometry::ThumbSize::named("largest"));
                });
            }
            picker.refresh_folder(cx);
        });
        window.refresh();
        window.draw(cx).clear(cx);
        r19_drawn(picker.read(cx), cx)
    });
    assert!(
        first.contains(&0),
        "switched frame reveals the focus: {first:?}"
    );
    f.cx.run_until_parked();
    let mut names: Vec<_> = (0..1000).map(|i| format!("a-{i:04}.txt")).collect();
    names.extend(old);
    let target = 1000;
    let after = f.listing.sent().len();
    listed_window(&mut f, &names, 2);
    located(&mut f, &names[target], target as i64);
    let limit = f.update(|picker, cx| picker.browse.listing.read(cx).window_size());
    let mut replies = 0;
    let mut mark = after;
    while f.read(|picker| picker.listing.state) != "ready" {
        let (start, count) = requested_window(&f, mark);
        assert!(
            (1..=limit).contains(&count),
            "bounded window reply: {count}"
        );
        let next = f.listing.sent().len();
        let end = (start + count).min(names.len());
        r19_rows(&mut f, start, &names[start..end], 2);
        mark = next;
        replies += 1;
        assert!(replies < 12, "bounded replies must make progress");
    }
    let frame = r19_frame(&mut f);
    assert!(
        frame.contains(&target),
        "first committed frame draws relocated focus {target}: {frame:?}"
    );
    let missing = f.update(|picker, cx| {
        let held = picker.browse.listing.read(cx).listing().held();
        frame
            .iter()
            .copied()
            .filter(|&index| held.row(index).is_none())
            .collect::<Vec<_>>()
    });
    assert!(
        missing.is_empty(),
        "first committed frame drew placeholders: {missing:?}"
    );
}

#[gpui::test]
fn r19_watch_refresh_with_pending_switch_reveal_holds_relocated_rows(cx: &mut TestAppContext) {
    r19_pending_switch_refresh(cx, true);
    r19_pending_switch_refresh(cx, false);
}

fn r19_list_calls(f: &Fixture) -> usize {
    f.listing
        .sent()
        .iter()
        .filter(|line| flea::json::field_str(line, "c").as_deref() == Some("list"))
        .count()
}

#[gpui::test]
fn r19_refused_refresh_during_switch_does_not_restart_scan(cx: &mut TestAppContext) {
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
    assert!(start > 0, "the scroll window sits below row zero");
    let end = (start + count).min(names.len());
    r19_rows(&mut f, start, &names[start..end], 1);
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
    let before_refresh = r19_list_calls(&f);
    changed(&mut f);
    assert_eq!(
        r19_list_calls(&f),
        before_refresh + 1,
        "watch refresh lists"
    );
    f.update(|picker, cx| picker.user_set_view("list", cx));
    draw(&mut f);
    let before_reply = f.listing.sent().len();
    f.listing.say(Line::Reply(format!(
        r#"{{"t":"listed","n":{},"path":"/d","listing":2}}"#,
        names.len()
    )));
    f.cx.run_until_parked();
    r19_rows(&mut f, 0, &names[..1], 2);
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
    let generation = flea::json::field_usize(&line, "pickerGen").unwrap();
    let reply = format!(
        concat!(
            r#"{{"t":"error","where":"window","path":"/d","#,
            r#""msg":"mount not responding","pickerGen":{}}}"#
        ),
        generation
    );
    f.listing.say(Line::Reply(reply));
    f.cx.run_until_parked();
    assert!(f.read(|picker| picker.browse.rows_stale()));
    let after_abort = r19_list_calls(&f);
    draw(&mut f);
    assert_eq!(
        r19_list_calls(&f),
        after_abort,
        "refused switch reveal never restarts the scan"
    );
    let before_input = r19_list_calls(&f);
    notch(&mut f, -3., false);
    assert_eq!(
        r19_list_calls(&f),
        before_input + 1,
        "fresh scroll retries once"
    );
}

fn r19_knob_frame(cx: &mut TestAppContext, start_grid: bool) {
    let names: Vec<_> = (0..300).map(|i| format!("file-{i:03}.txt")).collect();
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    f.cx.run_until_parked();
    snapshot(&mut f, &names, 1);
    focus_list(&mut f);
    f.cx.simulate_resize(size(px(1280.), px(800.)));
    if start_grid {
        f.update(|picker, cx| picker.user_set_view("grid", cx));
    }
    f.update(|picker, cx| {
        picker.browse.listing.update(cx, |view, _| {
            view.set_thumbnail(crate::grid::geometry::ThumbSize::named("largest"));
        });
    });
    draw(&mut f);
    f.update(|picker, cx| picker.move_cursor(150, cx));
    draw(&mut f);
    f.update(|picker, cx| {
        picker
            .browse
            .listing
            .update(cx, |view, _| view.set_scroll(0.));
    });
    draw(&mut f);
    let lane = f.update(|picker, cx| {
        picker
            .browse
            .listing
            .update(cx, |view, _| view.overlay().vertical_lane().unwrap().bounds)
    });
    f.cx.simulate_mouse_move(lane.center(), None, Modifiers::none());
    draw(&mut f);
    let mode = if start_grid { "list" } else { "grid" };
    let picker = f.picker.clone();
    let (frame, bar, body_scroll, content) = f.cx.update(|window, cx| {
        picker.update(cx, |picker, cx| picker.user_set_view(mode, cx));
        window.refresh();
        window.draw(cx).clear(cx);
        let listing = picker.read(cx).browse.listing.clone();
        let (bar, body_scroll, content) = listing.update(cx, |view, _| {
            let bar = view.overlay().painted_lane().expect("hovered scrollbar");
            if view.view_mode() == "grid" {
                let scroll = view.grid_state().borrow().scroll;
                let content = view
                    .grid_view()
                    .layout(crate::grid::Shown::All(view.listing().total()))
                    .extent();
                (bar, scroll, content)
            } else {
                let state = view.list_state();
                let state = state.borrow();
                let content = view.listing().total() as f32 * state.file_metrics().row;
                (bar, state.drawn.scroll_y, content)
            }
        });
        (r19_drawn(picker.read(cx), cx), bar, body_scroll, content)
    });
    assert!(frame.contains(&150), "Frame 1 draws the focused row");
    assert!(bar.hovered, "scrollbar lane stays hovered on Frame 1");
    let viewport = f64::from(f32::from(bar.lane.size.height));
    let expected = f64::from(f32::from(bar.lane.top()))
        + flea::ui_logic_preview_core::scroll::handle_offset(
            f64::from(body_scroll),
            f64::from(content),
            viewport,
            viewport,
        );
    assert!(
        (f64::from(f32::from(bar.knob.top())) - expected).abs() < 1.,
        "Frame-1 hovered knob matches drawn scroll without settle: {body_scroll}"
    );
}

#[gpui::test]
fn r19_first_frame_hovered_knob_matches_drawn_scroll_without_settle(cx: &mut TestAppContext) {
    r19_knob_frame(cx, false);
    r19_knob_frame(cx, true);
}
