//! #570: in a several-file Open a double click sends; an unticked file joins the ticked ones, a ticked one stays.
use super::process::Line;
use super::tests::fixture::{fixture, Fixture};
use gpui::{point, px, Modifiers, MouseButton, MouseDownEvent, TestAppContext};

const MULTI: &str = r#"{"folder":"/d","multiple":true}"#;

fn seed(f: &mut Fixture) {
    f.listing
        .say(Line::Reply(r#"{"t":"listed","n":3,"path":"/d"}"#.into()));
    f.listing.say(Line::Reply(r#"{"t":"rows","start":0,"listing":1,"rows":[{"n":"a.txt","d":false,"s":3,"m":0,"p":33188,"i":"text-x-generic"},{"n":"b.txt","d":false,"s":7,"m":0,"p":33188,"i":"text-x-generic"},{"n":"sub","d":true,"s":0,"m":0,"p":16877,"i":"folder"}]}"#.into()));
    f.cx.run_until_parked();
    let focus = f.read(|picker| picker.focus.clone());
    f.cx.update(|window, cx| window.focus(&focus, cx));
}

fn double_click(f: &mut Fixture, row: usize) {
    let bounds = f.cx.debug_bounds("pk2-listing").unwrap();
    let at = bounds.origin + point(px(80.), px(row as f32 * 31. + 15.5));
    for click_count in [1, 2] {
        f.cx.simulate_event(MouseDownEvent {
            button: MouseButton::Left,
            position: at,
            click_count,
            ..Default::default()
        });
        f.cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
        f.cx.run_until_parked();
    }
}

fn mark_line(path: &str, id: u64) -> String {
    format!(
        r#"{{"op":"mark","path":"{path}","directory":false,"multiple":true,"c":"picker","id":{id}}}"#
    )
}

fn answer(f: &mut Fixture, op: &str, paths: &[&str]) {
    let id = f.read(|picker| picker.mark_request);
    let marks: Vec<String> = paths
        .iter()
        .map(|path| format!(r#"{{"path":"{path}","bytes":3}}"#))
        .collect();
    f.checks.say(Line::Reply(format!(
        r#"{{"t":"picker","id":{id},"op":"{op}","ok":true,"marks":[{}],"removed":0}}"#,
        marks.join(",")
    )));
}

// A box ticked the way a checkbox click ticks it, settled before the double click.
fn tick(f: &mut Fixture, row: usize, held: &[&str]) {
    f.update(|picker, cx| picker.toggle_mark(row, cx));
    answer(f, "mark", held);
    f.cx.run_until_parked();
    assert_eq!(f.read(|picker| picker.marks.len()), held.len());
    assert!(f.written().is_none(), "a tick never sends");
}

fn sent_uris(f: &mut Fixture) -> String {
    f.settle(|f| f.written().is_some());
    f.written().unwrap()
}

#[gpui::test]
fn fix570_a_double_click_with_nothing_ticked_sends_the_file(cx: &mut TestAppContext) {
    let mut f = fixture(cx, MULTI, None);
    seed(&mut f);
    double_click(&mut f, 1);
    assert_eq!(f.checks.sent(), [mark_line("/d/b.txt", 1)]);
    assert!(
        f.read(|picker| picker.accept_marks),
        "the mark asks to send"
    );
    answer(&mut f, "mark", &["/d/b.txt"]);
    let written = sent_uris(&mut f);
    assert!(
        written.starts_with(r#"{"response":0,"uris":["file:///d/b.txt"]"#),
        "{written}"
    );
}

#[gpui::test]
fn fix570_a_double_click_joins_the_ticked_files_and_sends_all(cx: &mut TestAppContext) {
    let mut f = fixture(cx, MULTI, None);
    seed(&mut f);
    tick(&mut f, 0, &["/d/a.txt"]);
    double_click(&mut f, 1);
    assert_eq!(
        f.checks.sent(),
        [mark_line("/d/a.txt", 1), mark_line("/d/b.txt", 2)],
        "the double-clicked file is added; the ticked one is kept"
    );
    answer(&mut f, "mark", &["/d/a.txt", "/d/b.txt"]);
    let written = sent_uris(&mut f);
    assert!(
        written.starts_with(r#"{"response":0,"uris":["file:///d/a.txt","file:///d/b.txt"]"#),
        "{written}"
    );
}

#[gpui::test]
fn fix570_a_double_click_on_a_ticked_file_sends_the_ticked_files(cx: &mut TestAppContext) {
    let mut f = fixture(cx, MULTI, None);
    seed(&mut f);
    tick(&mut f, 0, &["/d/a.txt"]);
    tick(&mut f, 1, &["/d/a.txt", "/d/b.txt"]);
    double_click(&mut f, 1);
    assert_eq!(
        f.checks.sent().last().map(String::as_str),
        Some(r#"{"op":"validate","c":"picker","id":3}"#),
        "the ticked file is never unticked first"
    );
    answer(&mut f, "validate", &["/d/a.txt", "/d/b.txt"]);
    let written = sent_uris(&mut f);
    assert!(
        written.starts_with(r#"{"response":0,"uris":["file:///d/a.txt","file:///d/b.txt"]"#),
        "{written}"
    );
}

#[gpui::test]
fn fix570_a_folder_double_click_still_opens_it(cx: &mut TestAppContext) {
    for request in [MULTI, r#"{"folder":"/d","directory":true,"multiple":true}"#] {
        let mut f = fixture(cx, request, None);
        seed(&mut f);
        double_click(&mut f, 2);
        assert_eq!(
            f.read(|picker| picker.listing.location.clone()),
            "/d/sub",
            "{request}"
        );
        assert!(f.checks.sent().is_empty(), "{request}");
    }
}

#[gpui::test]
fn fix570_a_file_double_click_in_a_folder_request_sends_nothing(cx: &mut TestAppContext) {
    let mut f = fixture(
        cx,
        r#"{"folder":"/d","directory":true,"multiple":true}"#,
        None,
    );
    seed(&mut f);
    double_click(&mut f, 1);
    assert_eq!(
        f.read(|picker| picker.listing.cursor),
        1,
        "the press landed on the file"
    );
    assert!(f.checks.sent().is_empty());
    assert!(f.written().is_none());
}
