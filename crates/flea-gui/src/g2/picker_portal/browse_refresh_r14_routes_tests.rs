//! Path actions use the drawn name, while locating a file first needs current numbering.
use super::recovery::{open_shifted_for, sent, shift_at_bottom};
use super::*;
use crate::g2::picker_portal::paste_tests::{paste, peek, peeked, FILE};
use gpui::{MouseButton, MouseDownEvent};

const OPEN: &str = r#"{"folder":"/d"}"#;
const SAVE: &str = r#"{"mode":"save","folder":"/d","name":"draft.txt"}"#;

fn file_route(f: &mut Fixture, name: &str, pasted: bool) {
    let path = format!("/d/{name}");
    let before = f.listing.sent().len();
    if pasted {
        assert_eq!(paste(f, &path), [peek(&path)]);
    } else {
        let view = f.update(|p, cx| p.browse.path_view(cx));
        f.cx.update(|window, cx| view.update(cx, |v, cx| v.open(window, cx)));
        f.cx.run_until_parked();
        answer_jumps(f, before);
        let editing = f.listing.sent().len();
        f.cx.simulate_input(&path);
        f.cx.run_until_parked();
        answer_jumps(f, editing);
        keys(f, "enter");
        assert_eq!(f.listing.sent().last(), Some(&peek(&path)));
    }
    peeked(f, &path, FILE);
}

fn checked_path(f: &Fixture, before: usize, path: &str, directory: bool) {
    let lines = f.checks.sent();
    let checks = &lines[before..];
    assert_eq!(
        checks.len(),
        1,
        "one path check must run immediately: {checks:?}"
    );
    assert_eq!(json::field_str(&checks[0], "op").as_deref(), Some("mark"));
    assert_eq!(json::field_str(&checks[0], "path").as_deref(), Some(path));
    assert_eq!(json::field_bool(&checks[0], "directory"), directory);
}

fn stale_route(cx: &mut TestAppContext, name: &str, pasted: bool) {
    let (mut f, names) = open_shifted_for(cx, Some(true), OPEN);
    set_scroll(&mut f, 0.);
    draw(&mut f);
    let requested = names.iter().position(|item| item == name).unwrap();
    let before = f.listing.sent().len();
    file_route(&mut f, name, pasted);
    let listed = sent(&f, before, "list").len();
    let early_locates = sent(&f, before, "locate").len();
    if listed == 1 {
        listed_window(&mut f, &names, 3);
    }
    assert_eq!(sent(&f, before, "locate").len(), 1);
    let window = f.listing.sent().len();
    located(&mut f, name, requested as i64);
    drain_windows(&mut f, window, &names, if listed == 0 { 2 } else { 3 });
    assert_eq!(
        f.read(|p| p.listing.cursor_file.clone()).as_deref(),
        Some(name),
        "route must highlight the requested name in the current listing"
    );
    assert_eq!(listed, 1, "route must re-list its parent exactly once");
    assert_eq!(early_locates, 0, "locate must wait for the re-list");
    assert!(!f.read(|p| p.browse.route.pending()));
    assert_drawn_rows(&mut f, &names);
    if pasted {
        assert!(f.checks.sent().is_empty() && f.written().is_none());
    } else {
        checked_path(&f, 0, &format!("/d/{name}"), false);
        f.checks.say(Line::Reply(
            r#"{"t":"picker","id":1,"op":"mark","ok":false,"error":"Selection refused"}"#.into(),
        ));
        f.cx.run_until_parked();
    }

    let before = f.listing.sent().len();
    drag_scrollbar(&mut f, true);
    drain_windows(&mut f, before, &names, 3);
    assert_eq!(assert_drawn_rows(&mut f, &names).last(), Some(&1000));
    begin(&mut f, "hit");
    let window = f.listing.sent().len();
    filter_rows(&mut f, "hit", names.len(), &[requested], 3);
    drain_windows(&mut f, window, &names, 3);
    assert_eq!(assert_drawn_rows(&mut f, &names), [requested]);
    let window = f.listing.sent().len();
    keys(&mut f, "escape");
    draw(&mut f);
    drain_windows(&mut f, window, &names, 3);
    assert_drawn_rows(&mut f, &names);
    assert!(f.read(|p| !p.browse.route.pending() && p.find.owner.query().is_empty()));
    assert!(sent(&f, before, "list").is_empty());
}

#[gpui::test]
fn r14_paste_held_path_after_refusal(cx: &mut TestAppContext) {
    stale_route(cx, "file-000.txt", true);
}

#[gpui::test]
fn r14_paste_unheld_path_after_refusal(cx: &mut TestAppContext) {
    stale_route(cx, "file-900.txt", true);
}

#[gpui::test]
fn r14_type_held_path_after_refusal(cx: &mut TestAppContext) {
    stale_route(cx, "file-005.txt", false);
}

#[gpui::test]
fn r14_type_unheld_path_after_refusal(cx: &mut TestAppContext) {
    stale_route(cx, "file-900.txt", false);
}

fn drawn_after_refusal<'a>(cx: &'a mut TestAppContext, request: &str) -> Fixture<'a> {
    let (mut f, names) = open_shifted_for(cx, Some(true), request);
    set_scroll(&mut f, 0.);
    draw(&mut f);
    shift_at_bottom(&mut f, &names, 3, Some(true));
    set_scroll(&mut f, 0.);
    draw(&mut f);
    f
}

fn click_row(f: &mut Fixture, index: usize, double: bool) {
    let at = f.update(|p, cx| {
        let view = p.browse.listing.read(cx);
        let list = view.drawn();
        let bounds = list.drawn.bounds;
        let height = list.file_metrics().row;
        bounds.origin + point(px(120.), px((index as f32 + 0.5) * height))
    });
    f.cx.simulate_click(at, Modifiers::none());
    if double {
        f.cx.simulate_event(MouseDownEvent {
            position: at,
            button: MouseButton::Left,
            modifiers: Modifiers::none(),
            click_count: 2,
            first_mouse: false,
        });
        f.cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    }
    f.cx.run_until_parked();
}

#[gpui::test]
fn r14_enter_checks_drawn_file_after_refusal(cx: &mut TestAppContext) {
    let mut f = drawn_after_refusal(cx, OPEN);
    let before = f.listing.sent().len();
    keys(&mut f, "enter");
    checked_path(&f, 0, "/d/file-000.txt", false);
    assert!(sent(&f, before, "list").is_empty());
}

#[gpui::test]
fn r14_open_checks_drawn_file_after_refusal(cx: &mut TestAppContext) {
    let mut f = drawn_after_refusal(cx, OPEN);
    let before = f.listing.sent().len();
    click_open(&mut f);
    checked_path(&f, 0, "/d/file-000.txt", false);
    assert!(sent(&f, before, "list").is_empty());
}

#[gpui::test]
fn r14_double_click_checks_drawn_file_after_refusal(cx: &mut TestAppContext) {
    let mut f = drawn_after_refusal(cx, OPEN);
    let before = f.listing.sent().len();
    click_row(&mut f, 5, true);
    checked_path(&f, 0, "/d/file-005.txt", false);
    assert!(sent(&f, before, "list").is_empty());
}

#[gpui::test]
fn r14_choose_folder_checks_path_after_refusal(cx: &mut TestAppContext) {
    let mut f = drawn_after_refusal(cx, r#"{"folder":"/d","directory":true}"#);
    let before = f.listing.sent().len();
    click_open(&mut f);
    checked_path(&f, 0, "/d", true);
    assert!(sent(&f, before, "list").is_empty());
}

#[gpui::test]
fn r14_save_submits_review_after_refusal(cx: &mut TestAppContext) {
    let mut f = drawn_after_refusal(cx, SAVE);
    let id = f.read(|p| p.save_request);
    f.checks.say(Line::Reply(format!(
        r#"{{"t":"picker","id":{id},"op":"save","ok":true,"review":7,"path":"/d/draft.txt","collision":false}}"#
    )));
    f.cx.run_until_parked();
    assert!(f.read(|p| p.accept_state().save_ready()));
    let before = f.listing.sent().len();
    let checks = f.checks.sent().len();
    click_open(&mut f);
    assert_eq!(
        &f.checks.sent()[checks..],
        [format!(
            r#"{{"op":"review","review":7,"c":"picker","id":{}}}"#,
            id + 1
        )],
        "Save must submit the reviewed filename immediately"
    );
    assert!(sent(&f, before, "list").is_empty());
}

#[gpui::test]
fn r14_clicking_save_row_sets_filename_after_refusal(cx: &mut TestAppContext) {
    let mut f = drawn_after_refusal(cx, SAVE);
    let before = f.listing.sent().len();
    click_row(&mut f, 5, false);
    assert_eq!(
        filename_state(&mut f).0,
        "file-005.txt",
        "Save row names Filename"
    );
    assert!(sent(&f, before, "list").is_empty());
}

#[gpui::test]
fn r14_open_validates_existing_marks_after_refusal(cx: &mut TestAppContext) {
    let mut f = drawn_after_refusal(cx, r#"{"folder":"/d","multiple":true}"#);
    f.update(|p, _| {
        p.marks =
            flea::ui_logic_picker_portal::Mark::reviewed(&[], &[("/d/file-005.txt".into(), 3)]);
    });
    draw(&mut f);
    let before = f.listing.sent().len();
    click_open(&mut f);
    assert_eq!(
        f.checks.sent(),
        [r#"{"op":"validate","c":"picker","id":1}"#],
        "Open must validate marked paths immediately"
    );
    assert!(sent(&f, before, "list").is_empty());
}

#[gpui::test]
fn r14_single_mark_checks_drawn_file_after_refusal(cx: &mut TestAppContext) {
    let mut f = drawn_after_refusal(cx, r#"{"folder":"/d","multiple":true}"#);
    let before = f.listing.sent().len();
    f.update(|p, cx| p.toggle_mark(5, cx));
    checked_path(&f, 0, "/d/file-005.txt", false);
    assert!(!f.read(|p| p.accept_marks));
    assert!(sent(&f, before, "list").is_empty());
}

#[gpui::test]
fn r14_cleared_filter_takes_late_typed_path_window(cx: &mut TestAppContext) {
    let names: Vec<_> = (0..1000).map(|i| format!("file-{i:03}.txt")).collect();
    let mut f = open_folder(cx, &names, false);
    begin(&mut f, "hit");
    let before = f.listing.sent().len();
    filter_rows(&mut f, "hit", names.len(), &[0, 999], 1);
    drain_windows(&mut f, before, &names, 1);
    let before = f.listing.sent().len();
    keys(&mut f, "escape");
    draw(&mut f);
    drain_windows(&mut f, before, &names, 1);
    let before = f.listing.sent().len();
    file_route(&mut f, &names[500], false);
    located(&mut f, &names[500], 500);
    assert!(f.read(|p| p.browse.route.pending()));
    let (start, count) = requested_window(&f, before);
    assert!((start..start + count).contains(&500));
    drag_scrollbar_to_top(&mut f);
    assert_eq!(drawn_indices(&mut f).first(), Some(&0));
    reply_rows(&mut f, start, &names[start..start + count], 1);
    checked_path(&f, 0, "/d/file-500.txt", false);
    assert!(!f.read(|p| p.browse.route.pending()));
}
