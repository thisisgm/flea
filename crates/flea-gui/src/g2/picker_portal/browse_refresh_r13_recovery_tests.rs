//! The drawn listing and the backend can temporarily have different row numbers.
use super::*;

pub(super) fn sent(f: &Fixture, after: usize, command: &str) -> Vec<String> {
    f.listing.sent()[after..]
        .iter()
        .filter(|line| json::field_str(line, "c").as_deref() == Some(command))
        .cloned()
        .collect()
}

fn open_shifted<'a>(
    cx: &'a mut TestAppContext,
    failure: Option<bool>,
) -> (Fixture<'a>, Vec<String>) {
    open_shifted_for(cx, failure, r#"{"folder":"/d","multiple":true}"#)
}

pub(super) fn open_shifted_for<'a>(
    cx: &'a mut TestAppContext,
    failure: Option<bool>,
    request: &str,
) -> (Fixture<'a>, Vec<String>) {
    let mut names: Vec<_> = (0..1000).map(|i| format!("file-{i:03}.txt")).collect();
    let mut f = fixture(cx, request, None);
    f.cx.run_until_parked();
    shifted_listed_window(&mut f, &names, 1);
    focus_list(&mut f);
    draw(&mut f);
    names.insert(0, "a.txt".to_owned());
    shift_at_bottom(&mut f, &names, 2, failure);
    (f, names)
}

fn shifted_listed_window(f: &mut Fixture, names: &[String], stamp: usize) {
    if !f.read(|p| flea::ui_logic_picker_portal::folder_mode(&p.req)) {
        return listed_window(f, names, stamp);
    }
    let first = f.update(|p, cx| p.browse.listing.read(cx).window_size());
    let rows: Vec<_> = names[..first].iter().map(|name| row(name, true)).collect();
    f.listing.say(Line::Reply(format!(
        r#"{{"t":"listed","n":{},"path":"/d","listing":{stamp}}}"#,
        names.len()
    )));
    f.listing.say(Line::Reply(format!(
        r#"{{"t":"rows","start":0,"rows":[{}],"listing":{stamp}}}"#,
        rows.join(",")
    )));
    f.cx.run_until_parked();
}

pub(super) fn shift_at_bottom(
    f: &mut Fixture,
    names: &[String],
    stamp: usize,
    failure: Option<bool>,
) {
    changed(f);
    drag_scrollbar(f, true);
    let before = f.listing.sent().len();
    shifted_listed_window(f, names, stamp);
    located(f, &names[1], 1);
    let window = window_lines(f, before).pop().expect("bottom window");
    let generation = json::field_usize(&window, "pickerGen").expect("refresh generation");
    let start = json::field_usize(&window, "start").unwrap();
    assert!(start > 0);
    if let Some(refused) = failure {
        let before = f.listing.sent().len();
        let reply = if refused {
            format!(
                r#"{{"t":"error","where":"window","path":"/d","msg":"mount not responding","pickerGen":{generation}}}"#
            )
        } else {
            format!(
                r#"{{"t":"rows","start":{start},"listing":{stamp},"rows":[],"pickerGen":{generation}}}"#
            )
        };
        f.listing.say(Line::Reply(reply));
        f.cx.run_until_parked();
        assert_eq!(f.read(|p| p.find.stamp), Some(1));
        assert_eq!(
            f.read(|p| p.listing.row(0).map(str::to_owned)).as_deref(),
            Some("file-000.txt")
        );
        assert_eq!(
            f.listing.sent().len(),
            before,
            "abort must not retry on its own"
        );
    } else {
        drain_windows(f, before, names, stamp);
        assert_eq!(f.read(|p| p.find.stamp), Some(stamp));
    }
    assert_eq!(f.read(|p| p.listing.state), "ready");
}

fn answer_paths(f: &mut Fixture, from: usize, names: &[String], stamp: usize) -> Vec<String> {
    let requests = sent(f, from, "paths");
    for line in &requests {
        let reply = if json::field_usize(line, "listing").is_some_and(|asked| asked != stamp) {
            r#"{"t":"error","where":"stale","path":"paths"}"#.to_owned()
        } else {
            let paths: Vec<_> = json::field_usize_array(line, "rows")
                .into_iter()
                .map(|index| format!("/d/{}", names[index]))
                .collect();
            format!(r#"{{"t":"paths","paths":{paths:?}}}"#)
        };
        f.listing.say(Line::Reply(reply));
    }
    f.cx.run_until_parked();
    requests
}

fn safe_selection(cx: &mut TestAppContext, chord: &str) {
    let (mut f, names) = open_shifted(cx, Some(true));
    set_scroll(&mut f, 0.);
    draw(&mut f);
    let before = f.listing.sent().len();
    keys(&mut f, chord);
    let requests = answer_paths(&mut f, before, &names, 2);
    let checks = f.checks.sent();
    assert!(
        checks.is_empty(),
        "{chord} must not resolve old indices against the new directory: {:?}",
        checks.first().map(|line| &line[..line.len().min(160)])
    );
    assert!(
        requests.is_empty(),
        "{chord} must defer paths until re-list"
    );
    assert_eq!(sent(&f, before, "list").len(), 1);
}

#[gpui::test]
fn r13_refused_window_blocks_shift_range(cx: &mut TestAppContext) {
    safe_selection(cx, "shift-down");

    let (mut f, names) = open_shifted(cx, None);
    set_scroll(&mut f, 0.);
    draw(&mut f);
    let before = f.listing.sent().len();
    keys(&mut f, "shift-down");
    let requests = answer_paths(&mut f, before, &names, 2);
    assert_eq!(requests.len(), 1);
    assert_eq!(json::field_usize(&requests[0], "listing"), Some(2));
    assert_eq!(
        f.checks.sent(),
        [
            r#"{"op":"select","paths":["/d/file-000.txt","/d/file-001.txt"],"directory":false,"c":"picker","id":1}"#
        ]
    );
}

#[gpui::test]
fn r13_refused_window_blocks_select_all(cx: &mut TestAppContext) {
    safe_selection(cx, "ctrl-a");
}

fn scroll_recovery(cx: &mut TestAppContext, grid: bool) {
    let (mut f, names) = open_shifted(cx, Some(!grid));
    set_scroll(&mut f, 0.);
    if grid {
        set_grid(&mut f);
    }
    draw(&mut f);
    let before = f.listing.sent().len();
    if grid {
        drag_scrollbar(&mut f, true);
    } else {
        wheel(
            &mut f,
            ScrollDelta::Pixels(point(px(0.), px(-100_000.))),
            false,
            TouchPhase::Moved,
        );
    }
    assert_eq!(sent(&f, before, "list").len(), 1, "scroll must re-list");
    assert!(window_lines(&f, before).is_empty());
    let after = f.listing.sent().len();
    listed_window(&mut f, &names, 3);
    located(&mut f, &names[1], 1);
    drain_windows(&mut f, after, &names, 3);
    assert_eq!(f.read(|p| p.find.stamp), Some(3));
    assert!(assert_drawn_rows(&mut f, &names).last() >= Some(&999));
    assert_eq!(sent(&f, before, "list").len(), 1, "one list per retry");
    assert!(f.checks.sent().is_empty());
}

#[gpui::test]
fn r13_wheel_recovers_after_refused_window(cx: &mut TestAppContext) {
    scroll_recovery(cx, false);
}

#[gpui::test]
fn r13_drag_recovers_after_empty_window(cx: &mut TestAppContext) {
    scroll_recovery(cx, true);
}

#[gpui::test]
fn r13_filter_recovers_after_refused_window(cx: &mut TestAppContext) {
    let (mut f, names) = open_shifted(cx, Some(true));
    set_scroll(&mut f, 0.);
    draw(&mut f);
    let before = f.listing.sent().len();
    begin(&mut f, "hit");
    assert_eq!(sent(&f, before, "list").len(), 1, "editing must re-list");
    assert!(sent(&f, before, "filter").is_empty());
    listed_window(&mut f, &names, 3);
    located(&mut f, &names[1], 1);
    let after = f.listing.sent().len();
    filter_rows(&mut f, "hit", names.len(), &[2], 3);
    drain_windows(&mut f, after, &names, 3);
    assert_eq!(f.read(|p| p.find.stamp), Some(3));
    assert_eq!(assert_drawn_rows(&mut f, &names), [2]);
    assert_eq!(sent(&f, before, "list").len(), 1);
}
