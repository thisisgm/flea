//! #382: a paste that finds no files opens the one path the clipboard's text names, and copied files still paste.
use super::paste_image_tests::{mixed, name_image, SHA};
use super::{edit, key, reply, Handle};
use crate::{
    backend::Event,
    window::{
        navigate::Step,
        user_keys_tests::{cleanup, scratch},
    },
};
use flea::{
    protocol::{Reply, RowFacts},
    ui_logic_status_feedback::status::Hint,
};
use gpui::{ClipboardItem, TestAppContext};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

pub(super) const NONE: &str = r#"{"t":"clip","op":"changed","clip":"none","paths":[],"token":""}"#;

// The path is checked on a real thread, whose answer wakes the executor from outside.
pub(super) fn open(cx: &mut TestAppContext) -> (Handle, impl FnMut() -> Vec<String> + use<>) {
    cx.scheduler().allow_parking();
    super::open(cx)
}

pub(super) fn write(cx: &mut TestAppContext, text: &str) {
    cx.update(|cx| {
        cx.write_clipboard(
            gpui::ClipboardKind::Standard,
            ClipboardItem::new_string(text.into()),
        )
    });
}

pub(super) fn settle(cx: &mut TestAppContext, handle: Handle) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        cx.run_until_parked();
        if edit(cx, handle, |shell, _, _| shell.user_keys.goto.idle()) {
            return;
        }
        assert!(Instant::now() < deadline, "the pasted path was not checked");
        std::thread::sleep(Duration::from_millis(1));
    }
}

pub(super) const NOTHING: &str = "There is nothing to paste; y copies and x cuts.";

pub(super) fn notice(cx: &mut TestAppContext, handle: Handle) -> String {
    edit(cx, handle, |shell, _, cx| {
        shell.status_messages(cx, |messages, _| messages.notice().to_owned())
    })
}

fn paste(cx: &mut TestAppContext, handle: Handle, text: &str) {
    write(cx, text);
    key(cx, handle, "ctrl-v");
    settle(cx, handle);
}

pub(super) fn place(cx: &mut TestAppContext, handle: Handle) -> String {
    edit(cx, handle, |shell, _, _| {
        shell.panes[0].as_ref().unwrap().pane.place().to_owned()
    })
}

fn land(cx: &mut TestAppContext, handle: Handle, path: &str, names: &[&str]) {
    edit(cx, handle, |shell, window, cx| {
        let listing = shell.panes[0].as_ref().unwrap().pane.held.listing + 1;
        let rows = names.iter().map(|name| RowFacts {
            name: (*name).into(),
            ..Default::default()
        });
        for landed in [
            Reply::Listed {
                path: path.into(),
                total: names.len(),
            },
            Reply::Rows {
                start: 0,
                listing,
                rows: rows.collect(),
            },
        ] {
            shell.receive(0, Event::Reply(landed), window, cx);
        }
    });
    cx.run_until_parked();
}

fn back(cx: &mut TestAppContext, handle: Handle) -> String {
    edit(cx, handle, |shell, window, cx| {
        shell.step(0, Step::Back, window, cx).unwrap()
    });
    place(cx, handle)
}

pub(super) fn folder(name: &str) -> (PathBuf, String) {
    let root = scratch();
    let made = root.join(name);
    std::fs::create_dir(&made).unwrap();
    let path = made.to_str().unwrap().to_owned();
    (root, path)
}

pub(super) fn wrote_files(sent: &[String]) -> bool {
    ["pasteimage", "transfer", "collisions"]
        .iter()
        .any(|verb| sent.iter().any(|line| line.contains(verb)))
}

#[gpui::test]
fn a_pasted_file_path_opens_its_folder_with_the_file_selected(cx: &mut TestAppContext) {
    let (root, dir) = folder("my files");
    let file = format!("{dir}/foo bar.txt");
    std::fs::write(&file, "x").unwrap();
    // A link is shown where it lies, whatever it leads to.
    for (to, link) in [(&*file, "link.txt"), ("/", "root"), ("gone", "broken")] {
        std::os::unix::fs::symlink(to, format!("{dir}/{link}")).unwrap();
    }
    for (text, row) in [
        (file.clone(), 1),
        (format!("{file}\n"), 1),
        (format!("\"{file}\""), 1),
        (format!("'{file}'\n"), 1),
        (format!("file://{}", file.replace(' ', "%20")), 1),
        (format!("{dir}/link.txt"), 2),
        (format!("{dir}/root"), 3),
        (format!("{dir}/broken"), 4),
    ] {
        let (handle, mut lines) = open(cx);
        reply(cx, handle, NONE);
        lines();
        paste(cx, handle, &text);
        assert_eq!(place(cx, handle), dir, "{text:?}");
        let sent = lines();
        assert!(!wrote_files(&sent), "{text:?} {sent:?}");
        let names = ["a.txt", "foo bar.txt", "link.txt", "root", "broken"];
        land(cx, handle, &dir, &names);
        edit(cx, handle, |shell, _, _| {
            let host = shell.panes[0].as_ref().unwrap();
            assert_eq!(host.pane.cursor, row, "{text:?}");
            assert_eq!(*host.selected, [row], "{text:?}");
        });
        assert_eq!(back(cx, handle), "/files", "{text:?}");
        edit(cx, handle, |shell, _, _| shell.stop_for_app_quit());
    }
    cleanup(&root);
}

#[gpui::test]
fn a_pasted_folder_path_opens_the_folder(cx: &mut TestAppContext) {
    let (root, dir) = folder("photos");
    let home = std::env::var("HOME").expect("HOME is set");
    let up = format!("{dir}/../photos/");
    for (text, opened) in [
        (dir.as_str(), dir.as_str()),
        (up.as_str(), dir.as_str()),
        ("~\n", home.as_str()),
        ("~/", home.as_str()),
    ] {
        let (handle, mut lines) = open(cx);
        reply(cx, handle, NONE);
        lines();
        paste(cx, handle, text);
        assert_eq!(place(cx, handle), opened, "{text:?}");
        assert!(!wrote_files(&lines()), "{text:?}");
        land(cx, handle, opened, &["a.txt"]);
        assert_eq!(back(cx, handle), "/files", "{text:?}");
        edit(cx, handle, |shell, _, _| shell.stop_for_app_quit());
    }
    cleanup(&root);
}

#[gpui::test]
fn copied_and_cut_files_paste_even_when_their_text_is_a_path(cx: &mut TestAppContext) {
    let (root, dir) = folder("photos");
    for clip in ["copy", "cut"] {
        let (handle, mut lines) = open(cx);
        reply(
            cx,
            handle,
            &format!(
                r#"{{"t":"clip","op":"changed","clip":"{clip}","paths":["{dir}"],"token":"T","skipped":0}}"#
            ),
        );
        lines();
        paste(cx, handle, &dir);
        assert_eq!(place(cx, handle), "/files", "{clip}");
        let sent = lines();
        assert!(
            sent.iter()
                .any(|line| line.contains(r#""c":"collisions""#) && line.contains(&dir)),
            "{clip} {sent:?}"
        );
        edit(cx, handle, |shell, _, _| shell.stop_for_app_quit());
    }
    cleanup(&root);
}

#[gpui::test]
fn a_clipboard_not_read_yet_is_asked_for_files_first(cx: &mut TestAppContext) {
    let (root, dir) = folder("photos");
    for (clip, paths, opened) in [
        ("none", String::new(), dir.as_str()),
        ("copy", format!("\"{dir}\""), "/files"),
    ] {
        let (handle, mut lines) = open(cx);
        lines();
        if clip == "copy" {
            let copied = super::paste_offer_tests::files(&[&dir], false);
            cx.update(|cx| cx.write_clipboard(gpui::ClipboardKind::Standard, copied));
            key(cx, handle, "ctrl-v");
        } else {
            paste(cx, handle, &dir);
        }
        let sent = lines();
        assert!(sent.iter().any(|line| line.contains("clipGet")), "{sent:?}");
        assert_eq!(place(cx, handle), "/files", "the files are asked for first");
        reply(
            cx,
            handle,
            &format!(
                r#"{{"t":"clip","op":"get","ok":true,"clip":"{clip}","paths":[{paths}],"token":""}}"#
            ),
        );
        settle(cx, handle);
        assert_eq!(place(cx, handle), opened, "{clip}");
        assert_eq!(wrote_files(&lines()), clip == "copy", "{clip}");
        edit(cx, handle, |shell, _, _| shell.stop_for_app_quit());
    }
    cleanup(&root);
}

#[gpui::test]
fn text_that_names_no_path_says_there_is_nothing_to_paste(cx: &mut TestAppContext) {
    let (root, dir) = folder("photos");
    let (handle, mut lines) = open(cx);
    reply(cx, handle, NONE);
    lines();
    let long = "a".repeat(1 << 20);
    // An empty clipboard first, then text no single existing path can be read from.
    for text in [
        None,
        Some(""),
        Some("just some words"),
        Some("/nonexistent/flea-paste-path"),
        Some(&*format!("{dir}\n{dir}")),
        Some(&*format!("{dir}\0")),
        Some("smb://box/share"),
        Some("https://example.org/a"),
        Some(&*long),
    ] {
        if let Some(text) = text {
            write(cx, text);
        }
        key(cx, handle, "ctrl-v");
        settle(cx, handle);
        assert_eq!(place(cx, handle), "/files", "{text:?}");
        let sent = lines();
        assert!(
            sent.is_empty(),
            "{text:?} reads no later clipboard: {sent:?}"
        );
        assert_eq!(notice(cx, handle), NOTHING, "{text:?}");
        edit(cx, handle, |shell, _, cx| {
            shell.status_messages(cx, |messages, now| {
                messages.say("before", false, "", Hint::None, now)
            })
        });
    }
    edit(cx, handle, |shell, _, _| shell.stop_for_app_quit());
    cleanup(&root);
}

#[gpui::test]
fn an_image_and_move_here_never_open_the_text(cx: &mut TestAppContext) {
    let (root, dir) = folder("photos");
    let (handle, mut lines) = open(cx);
    reply(
        cx,
        handle,
        r#"{"t":"clip","op":"changed","clip":"image","paths":[],"token":""}"#,
    );
    lines();
    cx.update(|cx| cx.write_clipboard(gpui::ClipboardKind::Standard, mixed(&dir)));
    key(cx, handle, "ctrl-v");
    name_image(cx, handle, &lines(), SHA);
    settle(cx, handle);
    assert!(wrote_files(&lines()), "the image pastes");
    reply(cx, handle, NONE);
    write(cx, &dir);
    edit(cx, handle, |shell, window, cx| {
        assert!(shell.clipboard_action("movePaste", window, cx))
    });
    settle(cx, handle);
    assert!(!wrote_files(&lines()), "text is no image");
    assert_eq!(
        notice(cx, handle),
        NOTHING,
        "Move here keeps its own answer"
    );
    assert_eq!(place(cx, handle), "/files");
    edit(cx, handle, |shell, _, _| shell.stop_for_app_quit());
    cleanup(&root);
}

#[gpui::test]
fn a_pane_that_moved_on_drops_the_pasted_path(cx: &mut TestAppContext) {
    let (root, dir) = folder("photos");
    let (handle, mut lines) = open(cx);
    reply(cx, handle, NONE);
    write(cx, &dir);
    edit(cx, handle, |shell, window, cx| {
        assert!(shell.clipboard_action("paste", window, cx));
        shell
            .step(0, Step::Open("/other".into()), window, cx)
            .unwrap();
    });
    lines();
    settle(cx, handle);
    assert_eq!(place(cx, handle), "/other");
    assert!(!wrote_files(&lines()));
    edit(cx, handle, |shell, _, _| shell.stop_for_app_quit());
    cleanup(&root);
}

#[gpui::test]
fn a_hidden_file_path_opens_its_folder_and_says_the_file_is_hidden(cx: &mut TestAppContext) {
    let (root, dir) = folder("photos");
    let file = format!("{dir}/.secret");
    std::fs::write(&file, "x").unwrap();
    let (handle, _lines) = open(cx);
    reply(cx, handle, NONE);
    paste(cx, handle, &file);
    assert_eq!(place(cx, handle), dir);
    assert_eq!(
        notice(cx, handle),
        ".secret is hidden by the file filter or the hidden files setting."
    );
    edit(cx, handle, |shell, _, _| {
        shell.stop_for_app_quit();
    });
    cleanup(&root);
}
