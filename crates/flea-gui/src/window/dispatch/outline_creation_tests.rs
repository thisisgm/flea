//! Listing creation uses the visible cursor and lands through the normal backend replies.
use super::{facts, outline, rows, stop, CHILD, CLOSED, CLOSED_CHILD, DEEP, FILE, NESTED};
use crate::g2::file_ops::model::Dialog;
use crate::window::dispatch::fileops_menu_tests::choose;
use crate::window::dispatch::test_shell::{asked, land_window, open_root};
use flea::json::{field_str, field_usize};
use gpui::{Entity, TestAppContext, VisualTestContext};

use super::{land, open, reply, row, sent, set_cursor, FolderFacts, Reply, RowFacts, Shell};

#[path = "outline_creation_receipt_tests.rs"]
mod receipt_tests;

fn command(name: &str) -> String {
    let lines = sent();
    let mut commands = lines
        .iter()
        .filter(|line| field_str(line, "c").as_deref() == Some(name));
    let line = commands
        .next()
        .unwrap_or_else(|| panic!("missing {name}: {lines:?}"));
    assert!(commands.next().is_none(), "{lines:?}");
    line.to_owned()
}

fn file_folder(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<String> {
    shell.read_with(cx, |shell, cx| {
        let view = shell.operation_view(shell.focus_side)?;
        match view.read(cx).model.dialog.as_ref()? {
            Dialog::NewFile { folder, .. } => Some(folder.to_owned()),
            _ => None,
        }
    })
}

fn press(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    cx.run_until_parked();
}

fn bind_file(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shell.update_in(cx, |shell, window, cx| {
        crate::window::user_keys::test_fixture::seed(shell, cx);
        shell.user_keys.facts.keys = flea::keys::user::parse(
            "[[text]]\nkey = \"a\"\naction = \"newFile\"\nreplaces = \"addNetwork\"\n",
        );
        shell.user_keys_changed(window, cx);
    });
}

fn outline_rows(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    rows: Vec<RowFacts>,
    folder: FolderFacts,
    listing: usize,
) {
    let total = rows.len();
    land_window(
        shell,
        cx,
        0,
        ("/files", total),
        folder,
        Reply::Rows {
            start: 0,
            rows,
            listing,
        },
    );
}

#[gpui::test]
fn issue_1084_folder_shortcut_uses_the_visible_cursor_at_each_depth(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(cx, "default");
    outline(&shell, &mut cx, 0);
    for (cursor, marked, parent) in [
        (CHILD, &[CLOSED_CHILD, CHILD][..], "/files/A"),
        (DEEP, &[0, CLOSED, FILE][..], "/files/A/B"),
        (CLOSED_CHILD, &[][..], "/files/A"),
        (NESTED, &[][..], "/files/A/B"),
        (0, &[][..], "/files/A"),
        (CLOSED, &[][..], "/files"),
        (FILE, &[][..], "/files"),
    ] {
        set_cursor(&shell, &mut cx, cursor);
        shell.update(&mut cx, |shell, _| {
            *shell.panes[0].as_mut().unwrap().selected = marked.to_vec()
        });
        press(&mut cx, "ctrl-shift-n");
        let line = command("mkdir");
        assert_eq!(field_str(&line, "path").as_deref(), Some(parent), "{line}");
    }
    stop(&shell, &mut cx);
}

#[gpui::test]
fn issue_1084_folder_creation_reloads_the_root_and_renames_the_nested_row(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(cx, "default");
    outline(&shell, &mut cx, 0);
    set_cursor(&shell, &mut cx, DEEP);
    press(&mut cx, "ctrl-shift-n");
    let request = field_usize(&command("mkdir"), "request").unwrap();
    reply(
        &shell,
        &mut cx,
        &format!(
            r#"{{"t":"menuaction","op":"creation","kind":"made","id":{request},"ok":true,"path":"/files/A/B/New Folder"}}"#
        ),
    );
    assert_eq!(
        field_str(&command("list"), "path").as_deref(),
        Some("/files")
    );

    let mut listing = rows();
    let mut created = row("A/B/New Folder", true);
    created.depth = 2;
    listing.insert(DEEP, created);
    listing.push(row("New Folder", true));
    outline_rows(&shell, &mut cx, listing, facts(true), 3);
    shell.read_with(&cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert_eq!(host.pane.path(), "/files");
        assert_eq!(host.pane.cursor, DEEP);
        assert_eq!(host.selected.as_slice(), &[DEEP]);
        assert_eq!(host.pane.open_folders.len(), 2);
        let editor = shell.rename.edit.as_ref().expect("inline rename");
        assert_eq!(editor.source, "/files/A/B/New Folder");
        assert_eq!(editor.name, "New Folder");
    });
    stop(&shell, &mut cx);
}

#[gpui::test]
fn issue_1084_file_shortcut_creates_in_the_nested_folder_and_selects_it(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root(cx, "default");
    outline(&shell, &mut cx, 0);
    bind_file(&shell, &mut cx);
    set_cursor(&shell, &mut cx, DEEP);
    press(&mut cx, "a");
    assert_eq!(file_folder(&shell, &mut cx).as_deref(), Some("/files/A/B"));
    assert!(!sent()
        .iter()
        .any(|line| field_str(line, "c").as_deref() == Some("newfile")));
    cx.simulate_input("notes.txt");
    press(&mut cx, "enter");
    let line = command("newfile");
    assert_eq!(field_str(&line, "path").as_deref(), Some("/files/A/B"));
    assert_eq!(field_str(&line, "name").as_deref(), Some("notes.txt"));
    let id = field_usize(&line, "id").unwrap();

    // A watch re-read may renumber the tree while the card is open, without moving the focused row.
    shell.update_in(&mut cx, |shell, window, cx| {
        let step = crate::window::navigate::Step::Reread;
        assert_eq!(shell.step(0, step, window, cx), Ok(true));
    });
    outline_rows(&shell, &mut cx, rows(), facts(true), 3);
    shell.read_with(&cx, |shell, _| {
        assert_eq!(shell.panes[0].as_ref().unwrap().pane.cursor, DEEP);
    });
    sent();

    reply(
        &shell,
        &mut cx,
        &format!(
            r#"{{"t":"menuaction","op":"newFile","id":{id},"ok":true,"path":"/files/A/B/notes.txt"}}"#
        ),
    );
    assert_eq!(
        field_str(&command("list"), "path").as_deref(),
        Some("/files")
    );
    let mut listing = rows();
    let mut created = row("A/B/notes.txt", false);
    created.depth = 2;
    listing.insert(DEEP + 1, created);
    outline_rows(&shell, &mut cx, listing, facts(true), 4);
    shell.read_with(&cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert_eq!(host.pane.cursor, DEEP + 1);
        assert_eq!(host.selected.as_slice(), &[DEEP + 1]);
        assert_eq!(host.pane.open_folders.len(), 2);
        assert!(shell.rename.edit.is_none());
    });
    stop(&shell, &mut cx);
}

fn palette(shell: &Entity<Shell>, cx: &mut VisualTestContext, keys: &str, action: &str) -> bool {
    shell.update_in(cx, |shell, window, cx| shell.open_palette(window, cx));
    press(cx, keys);
    shell.read_with(cx, |shell, cx| {
        let sheet = &shell.settings.sheet.as_ref().unwrap().read(cx).sheet;
        let row = &sheet.ranked[sheet.cursor];
        assert!(row.action == action || row.menu_action == action, "{row:?}");
        row.disabled
    })
}

#[gpui::test]
fn issue_1084_palette_uses_the_cursor_for_both_creation_actions(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root(cx, "default");
    outline(&shell, &mut cx, 0);
    set_cursor(&shell, &mut cx, CHILD);
    assert!(!palette(
        &shell,
        &mut cx,
        "n e w space f o l d e r",
        "newFolder"
    ));
    press(&mut cx, "enter");
    assert_eq!(
        field_str(&command("mkdir"), "path").as_deref(),
        Some("/files/A")
    );
    set_cursor(&shell, &mut cx, NESTED);
    assert!(!palette(&shell, &mut cx, "n e w space f i l e", "newFile"));
    press(&mut cx, "enter");
    assert_eq!(file_folder(&shell, &mut cx).as_deref(), Some("/files/A/B"));
    stop(&shell, &mut cx);
}

#[gpui::test]
fn issue_1084_background_context_keeps_root_even_with_a_nested_cursor(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root(cx, "default");
    outline(&shell, &mut cx, 0);
    set_cursor(&shell, &mut cx, CHILD);
    for action in ["newFolder", "newFile"] {
        shell.update_in(&mut cx, |shell, window, cx| {
            shell.open_menu(0, None, (440., 540.), window, cx);
        });
        cx.run_until_parked();
        choose(&shell, &mut cx, action);
        cx.run_until_parked();
        if action == "newFolder" {
            assert_eq!(
                field_str(&command("mkdir"), "path").as_deref(),
                Some("/files")
            );
        } else {
            assert_eq!(file_folder(&shell, &mut cx).as_deref(), Some("/files"));
        }
    }
    stop(&shell, &mut cx);
}

#[gpui::test]
fn issue_1084_refuses_to_create_under_an_unloaded_outline_cursor(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root(cx, "default");
    outline(&shell, &mut cx, 5000);
    bind_file(&shell, &mut cx);
    set_cursor(&shell, &mut cx, 4000);
    press(&mut cx, "ctrl-shift-n");
    assert!(!sent()
        .iter()
        .any(|line| field_str(line, "c").as_deref() == Some("mkdir")));
    press(&mut cx, "a");
    assert_eq!(file_folder(&shell, &mut cx), None);
    stop(&shell, &mut cx);
}

#[gpui::test]
fn issue_1084_read_only_outline_refuses_creation_in_keys_and_palette(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root(cx, "default");
    outline(&shell, &mut cx, 0);
    press(&mut cx, "ctrl-r");
    outline_rows(&shell, &mut cx, rows(), facts(false), 3);
    set_cursor(&shell, &mut cx, DEEP);
    press(&mut cx, "ctrl-shift-n");
    assert!(!sent()
        .iter()
        .any(|line| field_str(line, "c").as_deref() == Some("mkdir")));
    assert!(palette(
        &shell,
        &mut cx,
        "n e w space f o l d e r",
        "newFolder"
    ));
    press(&mut cx, "escape");
    assert!(palette(&shell, &mut cx, "n e w space f i l e", "newFile"));
    stop(&shell, &mut cx);
}

#[gpui::test]
fn issue_1084_an_empty_expansion_is_the_target_and_a_symlink_uses_its_parent(
    cx: &mut TestAppContext,
) {
    let (shell, mut cx) = open(cx, "default");
    outline(&shell, &mut cx, 0);
    press(&mut cx, "ctrl-r");
    let mut linked = row("A/Link", true);
    linked.depth = 1;
    linked.link = Some("/elsewhere".into());
    let mut listing = rows();
    listing.remove(DEEP);
    listing.insert(CLOSED_CHILD, linked);
    outline_rows(&shell, &mut cx, listing, facts(true), 3);
    for (cursor, parent) in [(NESTED, "/files/A/B"), (CLOSED_CHILD, "/files/A")] {
        set_cursor(&shell, &mut cx, cursor);
        press(&mut cx, "ctrl-shift-n");
        assert_eq!(
            field_str(&command("mkdir"), "path").as_deref(),
            Some(parent)
        );
    }
    stop(&shell, &mut cx);
}

#[gpui::test]
fn issue_1084_a_delayed_nested_creation_does_not_leave_a_new_location(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(cx, "default");
    outline(&shell, &mut cx, 0);
    set_cursor(&shell, &mut cx, CHILD);
    press(&mut cx, "ctrl-shift-n");
    let request = field_usize(&command("mkdir"), "request").unwrap();
    shell.update_in(&mut cx, |shell, window, cx| {
        let step = crate::window::navigate::Step::OpenPlace("/next".into());
        assert_eq!(shell.step(0, step, window, cx), Ok(true));
    });
    land(&shell, &mut cx, "/next", vec![row("keep", false)], 3);
    sent();
    reply(
        &shell,
        &mut cx,
        &format!(
            r#"{{"t":"menuaction","op":"creation","kind":"made","id":{request},"ok":true,"path":"/files/A/New Folder"}}"#
        ),
    );
    assert_eq!(asked(&shell, &mut cx), "/next");
    assert!(!sent()
        .iter()
        .any(|line| field_str(line, "c").as_deref() == Some("list")));
    stop(&shell, &mut cx);
}
