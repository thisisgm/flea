//! A paste into the chooser only shows a path, and gives way to whatever the person does next.
use super::{
    paste_tests::{listed, location, opened, paste, peek, peeked, say, FILE, MISSING, OPEN},
    tests::fixture::Fixture,
    Picker,
};
use gpui::Platform as _;
use gpui::{
    ClipboardEntry, ClipboardItem, Context, ExternalPaths, KeyDownEvent, Keystroke, MimePayload,
    MimeRepresentation, Modifiers, MouseButton, SelectionIntent, TestAppContext, Window,
};

const MANY: &str = r#"{"folder":"/d","multiple":true}"#;
const SAVE: &str = r#"{"mode":"save","folder":"/d","name":"draft.txt"}"#;
const FOLDER: &str = r#"{"folder":"/d","directory":true}"#;

fn located(f: &mut Fixture, parent: &str, name: &str, index: i64) {
    say(
        f,
        format!(
            r#"{{"t":"located","directory":"{parent}","path":"{parent}/{name}","index":{index}}}"#
        ),
    );
}

// Presses Ctrl+V and acts again before the clipboard's answer is read.
fn paste_then(
    f: &mut Fixture,
    text: &str,
    act: impl FnOnce(&mut Picker, &mut Window, &mut Context<Picker>),
) -> Vec<String> {
    let before = f.listing.sent().len();
    f.cx.platform().write_clipboard(
        gpui::ClipboardKind::Standard,
        ClipboardItem::new_string(text.into()),
    );
    let event = KeyDownEvent {
        keystroke: Keystroke::parse("ctrl-v").unwrap(),
        is_held: false,
        prefer_character_input: false,
    };
    let picker = f.picker.clone();
    f.cx.update(|window, cx| {
        picker.update(cx, |picker, cx| {
            assert!(picker.paste_path_key(&event, window, cx));
            assert!(picker.browse.route.reading.is_some());
            act(picker, window, cx);
        })
    });
    f.cx.run_until_parked();
    let mut sent = f.listing.sent().split_off(before);
    sent.retain(|line| line.contains(r#""c":"peek""#));
    sent
}

fn mark(f: &mut Fixture, path: &str) {
    let id = f
        .checks
        .sent()
        .iter()
        .rev()
        .find_map(|line| flea::json::field_usize(line, "id"))
        .unwrap();
    f.checks.say(super::process::Line::Reply(format!(
        r#"{{"t":"picker","id":{id},"op":"mark","ok":true,"marks":[{{"path":"{path}","bytes":3}}],"removed":0}}"#
    )));
    f.cx.run_until_parked();
}

#[gpui::test]
fn a_pasted_file_waits_for_enter_and_keeps_the_marks(cx: &mut TestAppContext) {
    for parent in ["/d", "/e"] {
        let mut f = opened(cx, MANY);
        f.update(|picker, cx| picker.toggle_mark(0, cx));
        mark(&mut f, "/d/a.txt");
        paste(&mut f, &format!("{parent}/b c.txt"));
        peeked(&mut f, &format!("{parent}/b c.txt"), FILE);
        if parent != "/d" {
            listed(&mut f, parent);
        }
        let asked = f.checks.sent().len();
        located(&mut f, parent, "b c.txt", 1);
        assert_eq!(f.checks.sent().len(), asked, "{parent}: nothing is asked");
        f.read(|picker| {
            assert_eq!(picker.listing.cursor, 1);
            assert!(!picker.accept_marks, "{parent}");
            let marks: Vec<_> = picker.marks.iter().map(|mark| &*mark.path).collect();
            assert_eq!(marks, ["/d/a.txt"], "{parent}");
        });
        // Even an answered check of the standing marks ends no request.
        f.update(|picker, _| {
            picker.mark_request = 0;
            picker.validate_marks(false)
        });
        mark(&mut f, "/d/a.txt");
        assert!(f.written().is_none(), "{parent}: no answer is sent");
        f.cx.simulate_keystrokes("ctrl-enter");
        mark(&mut f, "/d/a.txt");
        assert!(f.written().is_some(), "{parent}: the confirm answers");
    }
}

#[gpui::test]
fn save_and_folder_requests_only_show_a_pasted_file(cx: &mut TestAppContext) {
    for (request, index) in [(SAVE, 1), (FOLDER, -1)] {
        let mut f = opened(cx, request);
        let name = f.read(|picker| picker.listing.save_name.clone());
        paste(&mut f, "/e/b c.txt");
        peeked(&mut f, "/e/b c.txt", FILE);
        assert_eq!(location(&mut f), "/e", "{request}");
        listed(&mut f, "/e");
        located(&mut f, "/e", "b c.txt", index);
        f.read(|picker| {
            assert!(!picker.accept_marks, "{request}");
            assert!(picker.message.is_none(), "{request}");
            assert_eq!(picker.listing.save_name, name, "{request}");
        });
        let checks = f.checks.sent();
        assert!(
            checks.iter().all(|line| !line.contains(r#""op":"mark""#)),
            "{checks:?}"
        );
        assert!(f.written().is_none());
    }
}

#[gpui::test]
fn a_filtered_file_is_said_and_never_answers(cx: &mut TestAppContext) {
    let mut f = opened(cx, OPEN);
    paste(&mut f, "/d/.secret");
    peeked(&mut f, "/d/.secret", FILE);
    located(&mut f, "/d", ".secret", -1);
    f.read(|picker| {
        let message = picker.message.as_ref().expect("the filter is named");
        assert!(message.text.contains(".secret") && !message.error);
    });
    assert!(f.checks.sent().is_empty());
}

#[gpui::test]
fn a_late_clipboard_answer_gives_way_to_the_field_in_use(cx: &mut TestAppContext) {
    type Act = fn(&mut Picker, &mut Window, &mut Context<Picker>);
    let cases: [(&str, &str, Act); 7] = [
        ("Filename", SAVE, |p, window, cx| {
            p.focus_save_name(window, cx)
        }),
        ("filter", OPEN, |p, _, cx| p.find_begin(cx)),
        ("search", OPEN, |p, window, cx| {
            p.search_action("search", window, cx);
        }),
        ("path bar", OPEN, |p, window, cx| {
            let path = p.browse.path_view(cx);
            path.update(cx, |path, cx| path.open(window, cx));
        }),
        ("New Folder", SAVE, |p, window, cx| {
            p.open_new_folder(window, cx)
        }),
        ("another folder", OPEN, |p, _, cx| p.open_folder("/x", cx)),
        ("away and back", OPEN, |p, _, cx| {
            p.open_folder("/x", cx);
            p.open_folder("/d", cx);
        }),
    ];
    for (name, request, act) in cases {
        let mut f = opened(cx, request);
        assert!(paste_then(&mut f, "/e", act).is_empty(), "{name}");
        f.read(|picker| assert!(picker.browse.route.asked.is_empty(), "{name}"));
    }
    let mut f = opened(cx, OPEN);
    assert_eq!(paste_then(&mut f, "/e", |_, _, _| {}), [peek("/e")]);
}

#[gpui::test]
fn a_newer_paste_that_names_nothing_still_replaces_the_first(cx: &mut TestAppContext) {
    let mut f = opened(cx, OPEN);
    for text in ["/d/a\n/d/b", "https://example.org/a", "/bad\t"] {
        assert_eq!(paste(&mut f, "/e"), [peek("/e")]);
        assert!(paste(&mut f, text).is_empty(), "{text:?}");
        peeked(&mut f, "/e", "");
        assert_eq!(location(&mut f), "/d", "{text:?}");
    }
    // The same holds once the first paste waits for its row.
    paste(&mut f, "/d/b c.txt");
    peeked(&mut f, "/d/b c.txt", FILE);
    paste(&mut f, "");
    located(&mut f, "/d", "b c.txt", 1);
    assert_eq!(f.read(|picker| picker.listing.cursor), 0);
}

#[gpui::test]
fn a_typed_path_outlives_a_paste_that_names_nothing(cx: &mut TestAppContext) {
    let mut f = opened(cx, OPEN);
    f.update(|picker, cx| {
        let out = crate::path::view::Out::Open {
            path: "/typed".into(),
            side: 0,
        };
        picker.path_out(out, cx);
    });
    f.cx.run_until_parked();
    assert!(paste(&mut f, "/d/a\n/d/b").is_empty());
    peeked(&mut f, "/typed", "");
    assert_eq!(location(&mut f), "/typed");
}

#[gpui::test]
fn enter_waits_for_the_paste_and_other_input_ends_it(cx: &mut TestAppContext) {
    let mut f = opened(cx, OPEN);
    paste(&mut f, "/d/b c.txt");
    f.cx.simulate_keystrokes("enter ctrl-enter");
    assert!(f.checks.sent().is_empty() && f.written().is_none());
    peeked(&mut f, "/d/b c.txt", FILE);
    f.cx.simulate_keystrokes("enter");
    assert!(f.checks.sent().is_empty(), "the row is not found yet");
    located(&mut f, "/d", "b c.txt", 1);
    f.cx.simulate_keystrokes("enter");
    let checks = f.checks.sent();
    assert!(
        checks.len() == 1 && checks[0].contains("/d/b c.txt"),
        "{checks:?}"
    );

    let mut f = opened(cx, OPEN);
    paste(&mut f, "/e");
    f.cx.simulate_keystrokes("down");
    peeked(&mut f, "/e", "");
    assert_eq!(location(&mut f), "/d", "a key press");
    paste(&mut f, "/e");
    let at = f.cx.debug_bounds("pk2-listing").unwrap().center();
    f.cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    peeked(&mut f, "/e", "");
    assert_eq!(location(&mut f), "/d", "a pointer press");
}

#[gpui::test]
fn recent_takes_absolute_paths_only(cx: &mut TestAppContext) {
    let mut f = opened(cx, OPEN);
    f.update(|picker, cx| picker.open_folder("flea:recent", cx));
    f.cx.run_until_parked();
    for text in ["just words", "sub/a.txt"] {
        assert!(paste(&mut f, text).is_empty(), "{text}");
    }
    assert_eq!(paste(&mut f, "/e"), [peek("/e")]);
    peeked(&mut f, "/e", MISSING);
    assert_eq!(location(&mut f), "flea:recent");
}

#[gpui::test]
fn one_copied_file_pastes_as_its_exact_path(cx: &mut TestAppContext) {
    let mut f = opened(cx, OPEN);
    let mut offer = |entries| {
        let before = f.listing.sent().len();
        f.cx.platform()
            .write_clipboard(gpui::ClipboardKind::Standard, ClipboardItem { entries });
        f.cx.simulate_keystrokes("ctrl-v");
        f.cx.run_until_parked();
        f.listing.sent().split_off(before)
    };
    let files = |paths: &[&str]| {
        let paths = paths.iter().map(std::path::PathBuf::from).collect();
        ClipboardEntry::ExternalPaths(ExternalPaths(paths))
    };
    assert_eq!(offer(vec![files(&["/e/' x '"])]), [peek("/e/' x '")]);
    assert!(offer(vec![files(&["/e/a", "/e/b"])]).is_empty());
    let text = [MimeRepresentation::new("text/plain", &b"/e"[..])];
    let mixed = MimePayload::new(text, SelectionIntent::Copy)
        .with_offered_types(["text/plain".to_owned(), "image/png".to_owned()]);
    assert!(offer(vec![ClipboardEntry::Mime(mixed), "/e".to_owned().into()]).is_empty());
}
