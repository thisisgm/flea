//! #509: Ctrl+V on the chooser takes the typed-path route for one clipboard path, and nothing else.
use super::{
    process::Line,
    side_button_tests::{echo, landed},
    tests::fixture::{fixture, Fixture},
};
use gpui::Platform as _;
use gpui::{ClipboardItem, TestAppContext};

pub(super) const OPEN: &str = r#"{"folder":"/d"}"#;
pub(super) const FILE: &str = r#","failed":true,"mode":33188"#;
pub(super) const MISSING: &str = r#","failed":true"#;

pub(super) fn opened(cx: &mut TestAppContext, request: &str) -> Fixture {
    let mut f = fixture(cx, request, None);
    f.cx.run_until_parked();
    listed(&mut f, "/d");
    let focus = f.read(|picker| picker.focus.clone());
    f.cx.update(|window, cx| window.focus(&focus, cx));
    f.cx.run_until_parked();
    f
}

pub(super) fn say(f: &mut Fixture, line: String) {
    f.listing.say(Line::Reply(line));
    f.cx.run_until_parked();
}

pub(super) fn listed(f: &mut Fixture, path: &str) {
    let tag = echo(f, path);
    say(
        f,
        format!(r#"{{"t":"listed","n":2,"v":1,"w":true,"path":"{path}"{tag}}}"#),
    );
    let row = |name| format!(r#"{{"n":"{name}","d":false,"s":3,"m":0,"p":33188,"i":"text"}}"#);
    say(
        f,
        format!(
            r#"{{"t":"rows","start":0,"rows":[{},{}],"listing":1{tag}}}"#,
            row("a.txt"),
            row("b c.txt")
        ),
    );
}

pub(super) fn paste(f: &mut Fixture, text: &str) -> Vec<String> {
    let before = f.listing.sent().len();
    f.cx.platform().write_clipboard(
        gpui::ClipboardKind::Standard,
        ClipboardItem::new_string(text.into()),
    );
    f.cx.simulate_keystrokes("ctrl-v");
    f.cx.run_until_parked();
    f.listing.sent().split_off(before)
}

pub(super) fn peek(path: &str) -> String {
    format!(r#"{{"c":"peek","path":"{path}","first":0,"hidden":false,"hiddenLast":false}}"#)
}

pub(super) fn peeked(f: &mut Fixture, path: &str, facts: &str) {
    say(
        f,
        format!(
            r#"{{"t":"peeked","path":"{path}","hidden":false,"hiddenLast":false,"first":0,"n":0{facts},"rows":[]}}"#
        ),
    );
}

pub(super) fn location(f: &mut Fixture) -> String {
    f.read(|picker| picker.listing.location.clone())
}

fn on_listing(f: &mut Fixture) -> bool {
    let focus = f.read(|picker| picker.focus.clone());
    f.cx.update(|window, _| focus.is_focused(window))
}

#[gpui::test]
fn a_pasted_folder_opens_and_back_returns(cx: &mut TestAppContext) {
    let mut f = opened(cx, OPEN);
    for text in [
        "/home/test/sub",
        "~/sub\n",
        "\"/home/test/sub\"",
        "'~/sub'",
        "file:///home/test/sub",
    ] {
        assert_eq!(paste(&mut f, text), [peek("/home/test/sub")], "{text:?}");
        peeked(&mut f, "/home/test/sub", "");
        assert_eq!(location(&mut f), "/home/test/sub", "{text:?}");
        landed(&mut f, "/home/test/sub");
        assert!(f.checks.sent().is_empty(), "a folder answers nothing");
        assert!(on_listing(&mut f), "{text:?}");
        f.update(|picker, cx| picker.go_back(cx));
        assert_eq!(location(&mut f), "/d");
        landed(&mut f, "/d");
    }
}

#[gpui::test]
fn a_pasted_file_is_selected_and_answers_nothing(cx: &mut TestAppContext) {
    let mut f = opened(cx, OPEN);
    assert_eq!(paste(&mut f, "'/d/b c.txt'\n"), [peek("/d/b c.txt")]);
    peeked(&mut f, "/d/b c.txt", FILE);
    assert_eq!(
        f.listing.sent().last().map(String::as_str),
        Some(r#"{"c":"locate","path":"/d/b c.txt"}"#)
    );
    say(
        &mut f,
        r#"{"t":"located","directory":"/d","path":"/d/b c.txt","index":1}"#.into(),
    );
    assert_eq!(f.read(|picker| picker.listing.cursor), 1);
    assert!(f.checks.sent().is_empty(), "the file waits for Enter");
    f.cx.simulate_keystrokes("enter");
    assert_eq!(
        f.checks.sent(),
        [
            r#"{"op":"mark","path":"/d/b c.txt","directory":false,"multiple":false,"c":"picker","id":1}"#
        ]
    );
}

#[gpui::test]
fn a_pasted_file_elsewhere_opens_its_folder_first(cx: &mut TestAppContext) {
    let mut f = opened(cx, OPEN);
    paste(&mut f, "/e/b c.txt");
    peeked(&mut f, "/e/b c.txt", FILE);
    assert_eq!(location(&mut f), "/e");
    listed(&mut f, "/e");
    say(
        &mut f,
        r#"{"t":"located","directory":"/e","path":"/e/b c.txt","index":1}"#.into(),
    );
    assert_eq!(f.read(|picker| picker.listing.cursor), 1);
    assert!(f.checks.sent().is_empty() && f.written().is_none());
}

#[gpui::test]
fn text_that_names_nothing_leaves_the_chooser_alone(cx: &mut TestAppContext) {
    let mut f = opened(cx, OPEN);
    let before = f.listing.sent().len();
    f.cx.simulate_keystrokes("ctrl-v");
    f.cx.run_until_parked();
    assert_eq!(f.listing.sent().len(), before, "an empty clipboard");
    for text in [
        "",
        "\n",
        "/d/a.txt\n/d/b c.txt",
        "/d/a\0",
        "smb://box/s",
        "/d",
    ] {
        assert!(paste(&mut f, text).is_empty(), "{text:?}");
    }
    assert_eq!(paste(&mut f, "just words"), [peek("/d/just words")]);
    peeked(&mut f, "/d/just words", MISSING);
    f.read(|picker| {
        assert!(picker.message.is_none(), "a missing path says nothing");
        assert!(picker.browse.route.asked.is_empty());
    });
    assert_eq!(location(&mut f), "/d");
    assert!(on_listing(&mut f), "the files keep the keyboard");
    assert!(f.checks.sent().is_empty() && f.written().is_none());
    assert_eq!(paste(&mut f, "/e").len(), 1, "the next paste still works");
}

#[gpui::test]
fn a_newer_paste_replaces_a_check_that_never_answered(cx: &mut TestAppContext) {
    let mut f = opened(cx, OPEN);
    paste(&mut f, "/dead/mount");
    assert_eq!(paste(&mut f, "/e"), [peek("/e")]);
    peeked(&mut f, "/dead/mount", "");
    assert_eq!(location(&mut f), "/d");
    peeked(&mut f, "/e", "");
    assert_eq!(location(&mut f), "/e");
    assert!(on_listing(&mut f));
}

#[gpui::test]
fn filename_keeps_its_own_paste(cx: &mut TestAppContext) {
    let mut f = fixture(
        cx,
        r#"{"mode":"save","folder":"/d","name":"draft.txt"}"#,
        None,
    );
    f.cx.run_until_parked();
    listed(&mut f, "/d");
    assert!(paste(&mut f, "/e").is_empty(), "Filename takes the text");
    let field = f.read(|picker| picker.browse.filename.clone().unwrap());
    let name = f.cx.update(|_, cx| field.read(cx).text().to_owned());
    assert_ne!(name, "draft.txt");
}

#[gpui::test]
fn the_filter_line_takes_its_text_and_a_standing_filter_leaves_only_for_a_file(
    cx: &mut TestAppContext,
) {
    let mut f = opened(cx, OPEN);
    f.cx.simulate_keystrokes("/");
    f.cx.run_until_parked();
    assert!(f.read(|picker| picker.find.owner.typing()));
    let sent = paste(&mut f, "/e");
    assert!(
        sent.iter().all(|line| !line.contains(r#""c":"peek""#)),
        "{sent:?}"
    );
    f.update(|picker, cx| {
        picker.find_update(
            |filter, pane| {
                filter.commit(pane);
                None
            },
            cx,
        )
    });
    let stands =
        |f: &mut Fixture| f.read(|picker| picker.find.owner.up() && !picker.find.owner.typing());
    assert!(stands(&mut f));
    paste(&mut f, "/d/gone");
    peeked(&mut f, "/d/gone", MISSING);
    assert!(stands(&mut f), "text that names nothing changes nothing");
    paste(&mut f, "/d/b c.txt");
    peeked(&mut f, "/d/b c.txt", FILE);
    assert!(!stands(&mut f), "the file's row can be shown");
}
