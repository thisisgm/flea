//! A paste that had to wait sends only the offer and place of its own gesture, whatever is copied before it is answered.
use super::paste_origin_tests::EMPTY;
use super::paste_path_tests::{folder, notice, open, place, settle, wrote_files, NOTHING};
use super::{edit, frame, key, reply, Handle};
use crate::window::{navigate::Step, user_keys_tests::cleanup};
use flea::ui_logic_file_clipboard::image_hash;
use gpui::{
    ClipboardEntry, ClipboardItem, ExternalPaths, Image, ImageFormat, MimePayload,
    MimeRepresentation, SelectionIntent, TestAppContext,
};

pub(super) const PNG: &str =
    r#"{"t":"clip","op":"OP","ok":true,"clip":"image","paths":[],"token":""}"#;
const CUT: &str =
    r#"{"t":"clip","op":"OP","ok":true,"clip":"cut","paths":["/other/b"],"token":"B"}"#;
const COPY: &str =
    r#"{"t":"clip","op":"OP","ok":true,"clip":"copy","paths":["/other/a"],"token":""}"#;
pub(super) const FAILED: &str = r#"{"t":"clip","op":"get","ok":false,"error":"no data-control"}"#;
pub(super) const OLD_CUT: &str =
    r#"{"t":"clip","op":"changed","clip":"cut","paths":["/old/a"],"token":"A","skipped":0}"#;
/// The watch fails and says nothing of the selection.
pub(super) const ENDED: &str =
    r#"{"t":"clip","op":"changed","clip":"none","paths":[],"token":"","error":"the watch ended"}"#;

/// Copied or cut files as another file manager offers them.
pub(super) fn files(paths: &[&str], cut: bool) -> ClipboardItem {
    let (word, intent) = if cut {
        ("cut", SelectionIntent::Cut)
    } else {
        ("copy", SelectionIntent::Copy)
    };
    let uris: String = paths
        .iter()
        .map(|path| format!("\nfile://{path}"))
        .collect();
    let gnome = format!("{word}{uris}").into_bytes();
    let payload = [MimeRepresentation::new(
        "x-special/gnome-copied-files",
        gnome,
    )];
    let paths = paths.iter().map(std::path::PathBuf::from).collect();
    ClipboardItem {
        entries: vec![
            ClipboardEntry::Mime(MimePayload::new(payload, intent)),
            ClipboardEntry::ExternalPaths(ExternalPaths(paths)),
        ],
    }
}

pub(super) fn png(byte: u8) -> ClipboardItem {
    ClipboardItem::new_image(&Image::from_bytes(ImageFormat::PNG, vec![byte]))
}

pub(super) fn text(value: &str) -> ClipboardItem {
    ClipboardItem::new_string(value.into())
}

pub(super) fn write(cx: &mut TestAppContext, item: &ClipboardItem) {
    cx.update(|cx| cx.write_clipboard(gpui::ClipboardKind::Standard, item.clone()));
}

pub(super) fn stop(cx: &mut TestAppContext, handle: Handle) {
    edit(cx, handle, |shell, _, _| shell.stop_for_app_quit());
}

// Presses the paste over the first offer while the watch is still silent, then lets the backend answer.
fn waited(
    cx: &mut TestAppContext,
    action: &str,
    offer: &ClipboardItem,
    then: impl FnOnce(&mut TestAppContext, Handle),
    answers: &[String],
) -> (String, Vec<String>) {
    let (handle, mut lines) = open(cx);
    write(cx, offer);
    edit(cx, handle, |shell, window, cx| {
        assert!(shell.clipboard_action(action, window, cx))
    });
    assert!(lines().iter().any(|line| line.contains("clipGet")));
    then(cx, handle);
    for line in answers {
        reply(cx, handle, line);
    }
    settle(cx, handle);
    let answer = (place(cx, handle), lines());
    stop(cx, handle);
    answer
}

// The backend's own read finds the newer offer, or the watch names it first and the older read comes back empty.
fn orders(newer: &str) -> [Vec<String>; 2] {
    [
        vec![newer.replace("OP", "get")],
        vec![newer.replace("OP", "changed"), EMPTY.to_owned()],
    ]
}

#[gpui::test]
fn an_offer_copied_after_the_gesture_is_never_written(cx: &mut TestAppContext) {
    let (root, dir) = folder("photos");
    let offers = [text(&dir), text("words"), files(&["/other/a"], false)];
    for (first, action) in offers.iter().zip(["paste", "paste", "movePaste"]) {
        for (newer, item) in [(PNG, png(2)), (CUT, files(&["/other/b"], true))] {
            for answers in orders(newer) {
                let copied = |cx: &mut TestAppContext, _| write(cx, &item);
                let (at, sent) = waited(cx, action, first, copied, &answers);
                assert!(!wrote_files(&sent), "{action} {answers:?}: {sent:?}");
                // A path the gesture named still opens; only the newer copy stays where it is.
                let opened = if first == &text(&dir) {
                    &*dir
                } else {
                    "/files"
                };
                assert_eq!(at, opened, "{action} {answers:?}");
            }
        }
    }
    cleanup(&root);
}

#[gpui::test]
fn the_offer_of_the_gesture_still_pastes_after_the_wait(cx: &mut TestAppContext) {
    let image = png(1);
    let copied = files(&["/other/a"], false);
    let cut = files(&["/other/b"], true);
    for (offer, reported, verb) in [
        (&image, PNG, "pasteimage"),
        (&copied, COPY, "collisions"),
        (&cut, CUT, "collisions"),
    ] {
        for answers in orders(reported) {
            let (_, sent) = waited(cx, "paste", offer, |_, _| {}, &answers);
            let asked = sent.iter().filter(|line| line.contains(verb)).count();
            assert_eq!(asked, 1, "{verb} {answers:?}: {sent:?}");
            let named = format!(r#""sha256":"{}""#, image_hash(&[1]));
            assert_eq!(
                verb == "pasteimage",
                sent.iter().any(|line| line.contains(&named))
            );
        }
    }
}

#[gpui::test]
fn the_same_kind_of_offer_is_still_a_newer_one(cx: &mut TestAppContext) {
    // Another image, and the same file cut after it was copied.
    let copied = files(&["/other/b"], false);
    for (first, second, reported) in [
        (png(1), png(2), PNG),
        (copied, files(&["/other/b"], true), CUT),
    ] {
        for answers in orders(reported) {
            let newer = |cx: &mut TestAppContext, _| write(cx, &second);
            let (_, sent) = waited(cx, "paste", &first, newer, &answers);
            assert!(!wrote_files(&sent), "{answers:?}: {sent:?}");
        }
    }
}

#[gpui::test]
fn another_tab_at_the_same_path_never_takes_the_paste(cx: &mut TestAppContext) {
    for (offer, reported) in [
        (png(1), PNG),
        (files(&["/other/b"], true), CUT),
        (text("/"), PNG),
    ] {
        let tab = |cx: &mut TestAppContext, handle| {
            edit(cx, handle, |shell, window, cx| {
                shell.open_tab(0, "/files".into(), window, cx)
            })
        };
        for answers in orders(reported) {
            let (at, sent) = waited(cx, "paste", &offer, tab, &answers);
            assert!(!wrote_files(&sent), "{answers:?}: {sent:?}");
            assert_eq!(at, "/files");
        }
    }
}

#[gpui::test]
fn a_copy_this_window_alone_holds_still_pastes(cx: &mut TestAppContext) {
    let (handle, mut lines) = open(cx);
    key(cx, handle, "ctrl-c");
    reply(cx, handle, r#"{"t":"paths","paths":["/files/a.txt"]}"#);
    let refused = r#"{"t":"clip","op":"set","ok":false,"error":"no data-control"}"#;
    reply(cx, handle, refused);
    write(cx, &text("words"));
    lines();
    key(cx, handle, "ctrl-v");
    assert!(lines().iter().any(|line| line.contains("clipGet")));
    reply(cx, handle, FAILED);
    settle(cx, handle);
    let sent = lines();
    assert!(
        sent.iter()
            .any(|line| line.contains("collisions") && line.contains("/files/a.txt")),
        "{sent:?}"
    );
    stop(cx, handle);
}

#[gpui::test]
fn a_cut_read_before_the_watch_failed_is_not_pasted_for_a_newer_copy(cx: &mut TestAppContext) {
    let (root, dir) = folder("photos");
    for (newer, opened) in [
        (text(&dir), dir.as_str()),
        (text("words"), "/files"),
        (files(&["/other/b"], false), "/files"),
        (png(1), "/files"),
    ] {
        let (handle, mut lines) = open(cx);
        write(cx, &files(&["/old/a"], true));
        reply(cx, handle, OLD_CUT);
        reply(cx, handle, ENDED);
        write(cx, &newer);
        lines();
        key(cx, handle, "ctrl-v");
        assert!(lines().iter().any(|line| line.contains("clipGet")));
        reply(cx, handle, FAILED);
        settle(cx, handle);
        let sent = lines();
        assert!(!wrote_files(&sent), "{opened}: {sent:?}");
        assert_eq!(place(cx, handle), opened);
        stop(cx, handle);
    }
    cleanup(&root);
}

#[gpui::test]
fn a_displaced_paste_says_nothing_where_the_user_is_now(cx: &mut TestAppContext) {
    for tab in [false, true] {
        for answer in [
            EMPTY.to_owned(),
            CUT.replace("OP", "get"),
            FAILED.to_owned(),
        ] {
            let (handle, mut lines) = open(cx);
            write(cx, &text("words"));
            key(cx, handle, "ctrl-v");
            edit(cx, handle, |shell, window, cx| {
                if tab {
                    shell.open_tab(0, "/other".into(), window, cx);
                } else {
                    let _ = shell.step(0, Step::Open("/other".into()), window, cx);
                }
            });
            lines();
            let before = notice(cx, handle);
            reply(cx, handle, &answer);
            settle(cx, handle);
            assert_eq!(notice(cx, handle), before, "tab: {tab} {answer}");
            assert_ne!(before, NOTHING);
            assert!(!wrote_files(&lines()), "tab: {tab} {answer}");
            // What was read is still kept for the next paste.
            let held = edit(cx, handle, |shell, _, _| shell.clipboard.board.available());
            assert_eq!(held, answer.contains("/other/b"), "tab: {tab} {answer}");
            stop(cx, handle);
        }
    }
}

// Chooses Paste on the first row; the answer it returns lets the row's check succeed.
fn choose_paste(cx: &mut TestAppContext, handle: Handle) -> String {
    let id = edit(cx, handle, |shell, window, cx| {
        shell.open_menu(0, Some(0), (200., 200.), window, cx);
        shell.menu.captured.as_ref().expect("the menu opened").id
    });
    let answer = |op: &str, rest: &str| {
        format!(r#"{{"t":"menuaction","id":{id},"op":"{op}","ok":true{rest}}}"#)
    };
    reply(cx, handle, &answer("snapshot", r#","kinds":[32768]"#));
    reply(cx, handle, &answer("applications", r#","applications":[]"#));
    edit(cx, handle, |shell, window, cx| {
        shell.menu.pending = Some(("paste".into(), String::new()));
        shell.activate_menu(window, cx);
        assert!(shell.menu.activating, "the rows are being checked");
    });
    answer("validate", r#","action":"paste","paths":["/files/a.txt"]"#)
}

#[gpui::test]
fn a_watch_that_fails_while_a_row_is_checked_pastes_no_older_cut(cx: &mut TestAppContext) {
    let old = files(&["/old/a"], true);
    for (offered, pastes) in [
        (&old, true),
        (&text("words"), false),
        (&files(&["/other/b"], false), false),
        (&png(1), false),
    ] {
        for fails in [true, false] {
            let (handle, mut lines) = open(cx);
            write(cx, &old);
            reply(cx, handle, OLD_CUT);
            // Copied before the choice, while the watch still shows the older cut.
            write(cx, offered);
            let checked = choose_paste(cx, handle);
            if fails {
                reply(cx, handle, ENDED);
            }
            lines();
            reply(cx, handle, &checked);
            cx.run_until_parked();
            let mut sent = lines();
            assert_eq!(sent.iter().any(|line| line.contains("clipGet")), fails);
            if fails {
                assert!(!wrote_files(&sent), "nothing before the read: {sent:?}");
                reply(cx, handle, FAILED);
            }
            settle(cx, handle);
            sent.extend(lines());
            let what = format!("{offered:?} fails: {fails} {sent:?}");
            assert_eq!(wrote_files(&sent), pastes, "{what}");
            let old = |line: &String| line.contains("collisions") && line.contains("/old/a");
            assert_eq!(sent.iter().any(old), pastes, "{what}");
            stop(cx, handle);
        }
    }
}

#[gpui::test]
fn a_row_menu_pastes_what_was_offered_when_it_was_chosen(cx: &mut TestAppContext) {
    let (root, dir) = folder("photos");
    let plain = r#"{"t":"clip","op":"changed","clip":"text","paths":[],"token":""}"#;
    let offered = |line: &str| line.replace("OP", "changed");
    // The offer at the choice, the one copied before its rows are checked, and what may be sent.
    for (first, reported, newer, sends) in [
        (text(&dir), plain.to_owned(), None, ""),
        (text(&dir), plain.to_owned(), Some((png(2), PNG)), ""),
        (
            text(&dir),
            plain.to_owned(),
            Some((files(&["/other/b"], true), CUT)),
            "",
        ),
        (png(1), offered(PNG), None, "pasteimage"),
        (png(1), offered(PNG), Some((png(2), PNG)), ""),
        (
            files(&["/other/a"], false),
            offered(COPY),
            None,
            "collisions",
        ),
        (
            files(&["/other/a"], false),
            offered(COPY),
            Some((files(&["/other/b"], true), CUT)),
            "",
        ),
    ] {
        let (handle, mut lines) = open(cx);
        write(cx, &first);
        reply(cx, handle, &reported);
        let checked = choose_paste(cx, handle);
        if let Some((item, line)) = &newer {
            write(cx, item);
            reply(cx, handle, &offered(line));
        }
        lines();
        reply(cx, handle, &checked);
        settle(cx, handle);
        frame(cx, handle);
        let sent = lines();
        let what = format!(
            "{reported} then {:?}: {sent:?}",
            newer.map(|(_, line)| line)
        );
        assert_eq!(wrote_files(&sent), !sends.is_empty(), "{what}");
        assert!(sends.is_empty() || sent.iter().any(|line| line.contains(sends)));
        let opens = first == text(&dir);
        assert_eq!(
            place(cx, handle),
            if opens { &*dir } else { "/files" },
            "{what}"
        );
        stop(cx, handle);
    }
    cleanup(&root);
}
