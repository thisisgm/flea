//! Round 20 controls: refusal before the first switched draw and staged replies waiting for layout.
use super::*;
use gpui::{px, size, TestAppContext};

fn r20_row(name: &str) -> String {
    format!(r#"{{"n":"{name}","d":false,"s":3,"m":0,"p":33188,"i":"text-x-generic"}}"#)
}

fn r20_rows(f: &mut Fixture, start: usize, names: &[String], stamp: usize) {
    let rows: Vec<_> = names.iter().map(|name| r20_row(name.as_str())).collect();
    f.listing.say(Line::Reply(format!(
        r#"{{"t":"rows","start":{start},"rows":[{}],"listing":{stamp}}}"#,
        rows.join(",")
    )));
    f.cx.run_until_parked();
}

fn r20_drawn(picker: &Picker, cx: &gpui::App) -> Vec<usize> {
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

fn r20_frame(f: &mut Fixture) -> Vec<usize> {
    let picker = f.picker.clone();
    f.cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
        r20_drawn(picker.read(cx), cx)
    })
}

fn r20_list_calls(f: &Fixture) -> usize {
    f.listing
        .sent()
        .iter()
        .filter(|line| flea::json::field_str(line, "c").as_deref() == Some("list"))
        .count()
}

fn r20_asked_filter(f: &Fixture) -> usize {
    let sent = f.listing.sent();
    let ask = sent
        .iter()
        .rev()
        .find(|line| flea::json::field_str(line, "c").as_deref() == Some("filter"))
        .expect("filter request");
    flea::json::field_usize(ask, "id").unwrap()
}

fn r20_missing_held(f: &mut Fixture, frame: &[usize]) -> Vec<usize> {
    f.update(|picker, cx| {
        let held = picker.browse.listing.read(cx).listing().held();
        frame
            .iter()
            .copied()
            .filter(|&index| held.row(index).is_none())
            .collect()
    })
}

#[gpui::test]
fn r20_refusal_before_first_switched_draw_reveals_list_without_retrying(cx: &mut TestAppContext) {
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
    r20_rows(&mut f, start, &names[start..end], 1);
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
    let before_refresh = r20_list_calls(&f);
    changed(&mut f);
    assert_eq!(
        r20_list_calls(&f),
        before_refresh + 1,
        "watch refresh lists"
    );
    let before_reply = f.listing.sent().len();
    f.listing.say(Line::Reply(format!(
        r#"{{"t":"listed","n":{},"path":"/d","listing":2}}"#,
        names.len()
    )));
    f.cx.run_until_parked();
    r20_rows(&mut f, 0, &names[..1], 2);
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
    let before_error = r20_list_calls(&f);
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
        r20_list_calls(&f),
        before_error,
        "refused window never retries the list"
    );
    let frame = r20_frame(&mut f);
    assert!(!frame.is_empty(), "the List frame is non-empty");
    assert!(
        r20_missing_held(&mut f, &frame).is_empty(),
        "the List frame holds every drawn row: {frame:?}"
    );
    f.cx.run_until_parked();
    assert_eq!(
        r20_list_calls(&f),
        before_error,
        "first List draw never restarts the scan"
    );
    notch(&mut f, -3., false);
    assert_eq!(
        r20_list_calls(&f),
        before_error + 1,
        "fresh scroll retries the list once"
    );
}

#[gpui::test]
fn r20_watch_reply_before_first_grid_draw_waits_for_measured_bounds(cx: &mut TestAppContext) {
    let old: Vec<_> = (0..120).map(|i| format!("file-{i:03}.txt")).collect();
    let mut names: Vec<_> = (0..91).map(|i| format!("a-{i:03}.txt")).collect();
    names.extend(old.iter().cloned());
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    f.cx.run_until_parked();
    f.listing.say(Line::Reply(format!(
        r#"{{"t":"listed","n":{},"path":"/d","listing":1}}"#,
        old.len()
    )));
    f.cx.run_until_parked();
    r20_rows(&mut f, 0, &old, 1);
    focus_list(&mut f);
    f.cx.simulate_resize(size(px(1280.), px(800.)));
    f.update(|picker, cx| {
        picker.browse.listing.update(cx, |view, _| {
            view.set_thumbnail(crate::grid::geometry::ThumbSize::MEDIUM);
        });
    });
    draw(&mut f);
    changed(&mut f);
    f.listing.say(Line::Reply(format!(
        r#"{{"t":"listed","n":{},"path":"/d","listing":2}}"#,
        names.len()
    )));
    f.cx.run_until_parked();
    r20_rows(&mut f, 0, &names[..94], 2);
    assert_eq!(f.read(|picker| picker.listing.state), "loading");
    let located_reply = format!(
        r#"{{"t":"located","directory":"/d","path":"/d/{}","index":91}}"#,
        names[91]
    );
    let before_draw = f.listing.sent().len();
    let listing = f.listing.clone();
    f.update(|picker, cx| {
        picker.user_set_view("grid", cx);
        picker.listing_line(&located_reply, cx);
        assert_eq!(picker.listing.state, "loading");
        assert_eq!(
            listing.sent().len(),
            before_draw,
            "no window request before the first Grid draw"
        );
    });
    let _ = r20_frame(&mut f);
    f.cx.run_until_parked();
    assert_eq!(f.read(|picker| picker.listing.state), "loading");
    let missing = f.read(
        |picker| match picker.browse.refresh.as_ref().map(|r| &r.rows) {
            Some(crate::g2::picker_portal::refresh::RefreshRows::AwaitingWindow(missing)) => {
                missing.clone()
            }
            _ => panic!("refresh waits for the measured window"),
        },
    );
    assert_eq!(missing.first(), Some(&94));
    assert!(missing.len() >= 2);
    assert!(missing.windows(2).all(|pair| pair[1] == pair[0] + 1));
    assert!(missing.iter().all(|&index| (94..126).contains(&index)));
    let mut mark = before_draw;
    let mut replies = 0;
    while f.read(|picker| picker.listing.state) != "ready" {
        let (start, count) = requested_window(&f, mark);
        assert!((1..=130).contains(&count), "bounded window: {count}");
        assert!(start < names.len());
        let next = f.listing.sent().len();
        let end = (start + count).min(names.len());
        r20_rows(&mut f, start, &names[start..end], 2);
        mark = next;
        replies += 1;
        assert!(replies < 12, "bounded replies must make progress");
    }
    let frame = r20_frame(&mut f);
    assert!(
        frame.contains(&91),
        "first committed frame draws 91: {frame:?}"
    );
    let missing_rows = r20_missing_held(&mut f, &frame);
    assert!(
        missing_rows.is_empty(),
        "first committed frame holds every drawn row: {missing_rows:?}"
    );
}

#[gpui::test]
fn r20_sparse_filter_reply_before_first_grid_draw_waits_for_measured_bounds(
    cx: &mut TestAppContext,
) {
    let names: Vec<_> = (0..1000)
        .map(|i| {
            let suffix = if i < 12 || i == 999 { "-hit" } else { "" };
            format!("file-{i:03}{suffix}.txt")
        })
        .collect();
    let matches: Vec<_> = (0..12).chain([999]).collect();
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    f.cx.run_until_parked();
    listed_window(&mut f, &names, 1);
    focus_list(&mut f);
    f.cx.simulate_resize(size(px(1280.), px(800.)));
    f.update(|picker, cx| {
        picker.browse.listing.update(cx, |view, _| {
            view.set_thumbnail(crate::grid::geometry::ThumbSize::MEDIUM);
        });
    });
    draw(&mut f);
    changed(&mut f);
    begin(&mut f, "hit");
    draw(&mut f);
    f.listing.say(Line::Reply(format!(
        r#"{{"t":"listed","n":{},"path":"/d","listing":2}}"#,
        names.len()
    )));
    f.cx.run_until_parked();
    r20_rows(&mut f, 0, &names[..12], 2);
    located(&mut f, &names[0], 0);
    assert_eq!(f.read(|picker| picker.listing.state), "loading");
    let id = r20_asked_filter(&f);
    let filtered = format!(
        r#"{{"t":"filtered","id":{id},"query":"hit","n":{},"rows":{matches:?},"listing":2}}"#,
        names.len()
    );
    let before_draw = f.listing.sent().len();
    let listing = f.listing.clone();
    f.update(|picker, cx| {
        picker.user_set_view("grid", cx);
        picker.listing_line(&filtered, cx);
        assert_ne!(
            picker.listing.state, "ready",
            "staged filter reply waits for the first Grid draw"
        );
        assert_eq!(
            listing.sent().len(),
            before_draw,
            "no window request before the first Grid draw"
        );
    });
    let _ = r20_frame(&mut f);
    f.cx.run_until_parked();
    assert_ne!(f.read(|picker| picker.listing.state), "ready");
    let mut mark = before_draw;
    let mut first = true;
    let mut replies = 0;
    while f.read(|picker| picker.listing.state) != "ready" {
        let (start, count) = requested_window(&f, mark);
        if first {
            assert_eq!((start, count), (999, 1), "measured Grid asks for row 999");
            first = false;
        }
        assert!((1..=130).contains(&count), "bounded window: {count}");
        assert!(start < names.len());
        let next = f.listing.sent().len();
        let end = (start + count).min(names.len());
        r20_rows(&mut f, start, &names[start..end], 2);
        mark = next;
        replies += 1;
        assert!(replies < 12, "bounded replies must make progress");
    }
    assert!(!first, "the measured Grid requested row 999");
    let frame = r20_frame(&mut f);
    assert!(
        frame.contains(&0),
        "first committed frame draws row 0: {frame:?}"
    );
    assert!(
        frame.contains(&999),
        "first committed frame draws row 999: {frame:?}"
    );
    let missing_rows = r20_missing_held(&mut f, &frame);
    assert!(
        missing_rows.is_empty(),
        "first committed frame holds every drawn row: {missing_rows:?}"
    );
}
