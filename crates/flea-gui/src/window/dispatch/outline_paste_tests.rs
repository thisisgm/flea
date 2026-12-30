//! A paste lands in the folder opened in place under the cursor, and nowhere new in any other view or state.
use super::super::outline_mode_tests::{set_in_place, OFF};
use super::super::test_shell::{
    land, land_window, open, open_in, open_root_with, row, sent, set_cursor, status,
};
use super::reply;
use crate::{state::Shell, window::pane::PaneHost};
use flea::json::field_str;
use flea::protocol::{FolderFacts, OpenFolder, Reply, RowFacts};
use gpui::{Entity, TestAppContext, VisualTestContext};

#[path = "outline_creation_tests.rs"]
mod outline_creation_tests;
#[path = "outline_paste_guard_tests.rs"]
mod outline_paste_guard_tests;
#[path = "outline_paste_path_tests.rs"]
mod outline_paste_path_tests;

const NESTED: usize = 1;
const DEEP: usize = 2;
const CLOSED_CHILD: usize = 3;
const CHILD: usize = 4;
const CLOSED: usize = 5;
const FILE: usize = 6;

// A and A/B are open in place; A/C and D stay closed.
fn rows() -> Vec<RowFacts> {
    [
        ("A", true, true, 0),
        ("A/B", true, true, 1),
        ("A/B/deep.txt", false, false, 2),
        ("A/C", true, false, 1),
        ("A/child.txt", false, false, 1),
        ("D", true, false, 0),
        ("top.txt", false, false, 0),
    ]
    .into_iter()
    .map(|(name, dir, open, depth)| {
        let mut facts = row(name, dir);
        (facts.open, facts.depth) = (open, depth);
        facts
    })
    .collect()
}

// What the backend answers for A and A/B while they are open.
fn facts(writable: bool) -> FolderFacts {
    let open = [("A", (7, 1)), ("A/B", (7, 2))].map(|(name, identity)| OpenFolder {
        name: name.into(),
        writable,
        identity: Some(identity),
    });
    FolderFacts {
        identity: Some((7, 0)),
        open: open.into(),
        class: None,
    }
}

// Opens A by its key, then answers with the outline above; `unread` rows follow a full first window of 320.
fn outline(shell: &Entity<Shell>, cx: &mut VisualTestContext, unread: usize) {
    outline_at(shell, cx, "/files", unread);
}

fn outline_at(shell: &Entity<Shell>, cx: &mut VisualTestContext, base: &str, unread: usize) {
    land(shell, cx, base, vec![row("A", true)], 1);
    cx.simulate_keystrokes("ctrl-right");
    cx.run_until_parked();
    let mut rows = rows();
    if unread > 0 {
        rows.extend((rows.len()..320).map(|n| row(&format!("f{n}.txt"), false)));
    }
    let total = rows.len() + unread;
    let rows = Reply::Rows {
        start: 0,
        rows,
        listing: 2,
    };
    // The backend names the opens a listing drew ahead of it, so A is settled once this one lands.
    let drew = r#"{"t":"outlinedrew","listing":2,"drawn":[1],"left":[]}"#;
    reply(shell, cx, drew);
    land_window(shell, cx, 0, (base, total), facts(true), rows);
    copied(shell, cx);
}

fn copied(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    reply(
        shell,
        cx,
        r#"{"t":"clip","op":"changed","clip":"copy","paths":["/other/a"],"token":"F"}"#,
    );
    sent();
}

// The copied file as the system clipboard offers it, which a paste checks once it had to read the files.
fn offered(cx: &mut VisualTestContext) {
    let files = gpui::ExternalPaths([std::path::PathBuf::from("/other/a")].into_iter().collect());
    let entries = vec![gpui::ClipboardEntry::ExternalPaths(files)];
    cx.update(|_, cx| {
        cx.write_clipboard(
            gpui::ClipboardKind::Standard,
            gpui::ClipboardItem { entries },
        )
    });
}

const PNG: &[u8] = b"\x89PNG A";

fn png(cx: &mut VisualTestContext) {
    let image = gpui::Image::from_bytes(gpui::ImageFormat::PNG, PNG.to_vec());
    cx.update(|_, cx| {
        cx.write_clipboard(
            gpui::ClipboardKind::Standard,
            gpui::ClipboardItem::new_image(&image),
        )
    });
}

fn paste(cx: &mut VisualTestContext) -> Option<String> {
    cx.simulate_keystrokes("ctrl-v");
    cx.run_until_parked();
    landed()
}

// The folder the collision check was asked about, or None when no paste went out; an unread clipboard fails here.
fn landed() -> Option<String> {
    let lines = sent();
    assert!(
        !lines.iter().any(|line| line.contains("clipGet")),
        "the copied file is already known: {lines:?}"
    );
    lines
        .iter()
        .find(|line| field_str(line, "c").as_deref() == Some("collisions"))
        .and_then(|line| field_str(line, "dest"))
}

fn stop(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}

#[track_caller]
fn lands(cx: &mut TestAppContext, cursor: usize, marked: &[usize], folder: &str) {
    let (shell, mut cx) = open(cx, "default");
    outline(&shell, &mut cx, 0);
    set_cursor(&shell, &mut cx, cursor);
    shell.update(&mut cx, |shell, _| {
        *shell.panes[0].as_mut().unwrap().selected = marked.to_vec()
    });
    assert_eq!(
        paste(&mut cx).as_deref(),
        Some(folder),
        "the cursor on {cursor}"
    );
    stop(&shell, &mut cx);
}

#[gpui::test]
fn outline_paste_on_an_open_folder_lands_in_it(cx: &mut TestAppContext) {
    lands(cx, 0, &[], "/files/A");
    lands(cx, NESTED, &[], "/files/A/B");
}

#[gpui::test]
fn outline_paste_on_a_nested_row_lands_in_its_own_folder(cx: &mut TestAppContext) {
    lands(cx, CHILD, &[], "/files/A");
    // A closed folder never takes the paste itself.
    lands(cx, CLOSED_CHILD, &[], "/files/A");
    lands(cx, DEEP, &[], "/files/A/B");
}

#[gpui::test]
fn outline_paste_at_the_top_level_keeps_the_open_directory(cx: &mut TestAppContext) {
    lands(cx, CLOSED, &[], "/files");
    lands(cx, FILE, &[], "/files");
}

#[gpui::test]
fn outline_paste_follows_the_cursor_and_not_the_marks(cx: &mut TestAppContext) {
    lands(cx, CHILD, &[CLOSED, FILE], "/files/A");
    lands(cx, FILE, &[NESTED, DEEP], "/files");
}

#[gpui::test]
fn outline_paste_never_reaches_another_view(cx: &mut TestAppContext) {
    for view in ["grid", "columns", "dual"] {
        let (shell, mut cx) = open_in(cx, "default", view);
        land(&shell, &mut cx, "/files", rows(), 1);
        copied(&shell, &mut cx);
        set_cursor(&shell, &mut cx, CHILD);
        // Even a pane whose List once held an outline keeps its own folder here.
        shell.update(&mut cx, |shell, _| {
            shell.panes[0].as_mut().unwrap().outline_used = true
        });
        assert_eq!(paste(&mut cx).as_deref(), Some("/files"), "{view}");
        stop(&shell, &mut cx);
    }
}

#[gpui::test]
fn outline_paste_ignores_recent_search_and_a_filtered_cursor(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(cx, "default");
    outline(&shell, &mut cx, 0);
    let folder = |cx: &mut VisualTestContext, change: fn(&mut PaneHost)| {
        shell.update(cx, |shell, _| {
            change(shell.panes[0].as_mut().unwrap());
            shell.paste_folder(0, Some(CHILD)).unwrap().path
        })
    };
    assert_eq!(folder(&mut cx, |_| {}), "/files/A");
    assert_eq!(folder(&mut cx, |host| host.recent.on = true), "/files");
    assert_eq!(
        folder(&mut cx, |host| {
            host.recent.on = false;
            host.pane.state.search = true;
        }),
        "/files"
    );
    assert_eq!(
        folder(&mut cx, |host| {
            host.pane.state.search = false;
            host.filter.shown = Some(std::rc::Rc::from([FILE]));
        }),
        "/files",
        "the filter hides the cursor row"
    );
    stop(&shell, &mut cx);
}

#[gpui::test]
fn outline_paste_on_a_row_not_read_yet_says_so_and_sends_nothing(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(cx, "default");
    outline(&shell, &mut cx, 5000);
    set_cursor(&shell, &mut cx, 4000);
    assert_eq!(paste(&mut cx), None);
    let busy = shell.read_with(&cx, |shell, _| shell.locale.catalog.tr("pane.busy"));
    assert_eq!(status(&shell, &mut cx), busy);
    stop(&shell, &mut cx);
}

#[gpui::test]
fn outline_paste_keeps_its_folder_while_the_clipboard_is_read(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(cx, "default");
    outline(&shell, &mut cx, 0);
    reply(
        &shell,
        &mut cx,
        r#"{"t":"clip","op":"changed","error":"watch down"}"#,
    );
    set_cursor(&shell, &mut cx, CHILD);
    offered(&mut cx);
    sent();
    cx.simulate_keystrokes("ctrl-v");
    cx.run_until_parked();
    assert!(sent().iter().any(|line| line.contains("clipGet")));
    set_cursor(&shell, &mut cx, FILE);
    reply(
        &shell,
        &mut cx,
        r#"{"t":"clip","op":"get","ok":true,"clip":"copy","paths":["/other/a"],"token":"G"}"#,
    );
    assert_eq!(landed().as_deref(), Some("/files/A"));
    stop(&shell, &mut cx);
}

// The menu over a row, or over empty space, picks through the same rule as the key.
fn menu_paste(
    cx: &mut TestAppContext,
    at: Option<usize>,
    action: &str,
    leaf: &str,
) -> (Option<String>, Option<bool>) {
    let (shell, mut cx) = open(cx, "default");
    outline(&shell, &mut cx, 0);
    let writable = cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.open_menu(0, at, (40., 40.), window, cx);
            let capture = shell.menu.captured.clone().expect("the menu opened");
            let writable = shell.menu.context.paste_writable;
            sent();
            assert!(shell.clipboard_menu(&capture, action, leaf, &[], window, cx));
            writable
        })
    });
    cx.run_until_parked();
    let dest = sent()
        .iter()
        .filter(|line| field_str(line, "c").as_deref() != Some("menuaction"))
        .find_map(|line| field_str(line, "dest"));
    stop(&shell, &mut cx);
    (dest, writable)
}

#[gpui::test]
fn outline_paste_from_the_menu_matches_the_key(cx: &mut TestAppContext) {
    for (at, folder, writable) in [
        (Some(0), "/files/A", Some(true)),
        (Some(CHILD), "/files/A", Some(true)),
        (Some(DEEP), "/files/A/B", Some(true)),
        (Some(CLOSED), "/files", None),
        (None, "/files", None),
    ] {
        for (action, leaf) in [("paste", ""), ("pasteAs", "pasteLink")] {
            assert_eq!(
                menu_paste(cx, at, action, leaf),
                (Some(folder.to_owned()), writable),
                "{action} at {at:?}"
            );
        }
    }
}

// Answers the paste's collision question, then checks it goes to the listed folder by name alone, as a paste without an outline does.
fn plain(shell: &Entity<Shell>, cx: &mut VisualTestContext, cursor: usize) {
    set_cursor(shell, cx, cursor);
    assert_eq!(paste(cx).as_deref(), Some("/files"), "row {cursor}");
    let none = r#"{"t":"collisions","id":1,"total":0,"names":[],"mergeable":false}"#;
    reply(shell, cx, none);
    let lines = sent();
    let transfer = lines
        .iter()
        .find(|line| field_str(line, "c").as_deref() == Some("transfer"))
        .expect("the paste goes out");
    assert_eq!(field_str(transfer, "dest").as_deref(), Some("/files"));
    assert!(!transfer.contains("destDev"), "{transfer}");
}

#[gpui::test]
fn outline_off_paste_on_a_folder_lands_in_the_listed_one(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root_with(cx, OFF, None);
    let closed = vec![row("A", true), row("top.txt", false)];
    land(&shell, &mut cx, "/files", closed, 1);
    copied(&shell, &mut cx);
    set_cursor(&shell, &mut cx, 0);
    cx.simulate_keystrokes("ctrl-right");
    cx.run_until_parked();
    let lines = sent();
    assert!(lines.is_empty(), "the folder stays closed: {lines:?}");
    plain(&shell, &mut cx, 0);
    stop(&shell, &mut cx);
}

#[gpui::test]
fn outline_off_paste_follows_a_folder_only_while_it_is_drawn_open(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(cx, "default");
    outline(&shell, &mut cx, 0);
    set_in_place(&shell, &mut cx, false);
    sent();
    set_cursor(&shell, &mut cx, CHILD);
    let folder = shell.read_with(&cx, |shell, _| shell.cursor_paste_folder(0).unwrap().path);
    assert_eq!(folder, "/files/A", "A is still drawn open");
    set_cursor(&shell, &mut cx, 0);
    cx.simulate_keystrokes("ctrl-left");
    cx.run_until_parked();
    let closed = Reply::Rows {
        start: 0,
        rows: vec![row("A", true), row("top.txt", false)],
        listing: 3,
    };
    land_window(
        &shell,
        &mut cx,
        0,
        ("/files", 2),
        FolderFacts::default(),
        closed,
    );
    sent();
    plain(&shell, &mut cx, 0);
    stop(&shell, &mut cx);
}
