//! EY-55 and EY-56: G jumps plainly to the last row in every view, and P with an empty clipboard says why.
use super::menus_tests::{answer, home, settle};
use super::test_shell::{asked, asked_on, land, land_on, open_root_with};
use crate::{
    backend::Backend,
    state::Shell,
    window::{navigate::Step, u07_tests::read},
};
use gpui::{Entity, TestAppContext, VisualTestContext};

// The sweep's key rows: a native root launch selecting notes.txt (row 2 of 4), every pane listed.
pub(super) fn launched(cx: &mut TestAppContext, view: &str) -> (Entity<Shell>, VisualTestContext) {
    let (shell, mut cx) = open_root_with(
        cx,
        &format!(r#""keys":"default","view":"{view}","escapeUp":true"#),
        Some("/files/notes.txt"),
    );
    land(&shell, &mut cx, "/files", home(), 1);
    if view == "dual" {
        let right = asked_on(&shell, &mut cx, 1);
        land_on(&shell, &mut cx, 1, &right, home(), 4, 1);
    }
    settle(&mut cx);
    assert_eq!(
        state(&shell, &mut cx),
        (2, vec![2]),
        "the asked row is selected"
    );
    (shell, cx)
}

// The focused pane's cursor and marks.
pub(super) fn state(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> (usize, Vec<usize>) {
    shell.read_with(cx, |shell, _| {
        let host = shell.panes[shell.focus_side].as_ref().unwrap();
        (host.pane.cursor, host.selected.clone())
    })
}

// menus_tests' regular-file mode bits for the snapshot answer.
const FILE: u32 = 0o100644;

// The backend's clipboard watch reporting a copied path, as the dg1 join tests deliver it.
fn copied(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    let line = r#"{"t":"clip","op":"changed","clip":"copy","paths":["/other/a.txt"],"token":"T1"}"#;
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.receive(0, Backend::test_reply_line(line), window, cx)
        })
    });
    settle(cx);
}

// Marks.js follow: G is cursorLast, a plain move, so the landed lone row follows the cursor to the last row.
fn g_jumps_to_the_last_row(cx: &mut TestAppContext, view: &str) {
    let (shell, mut cx) = launched(cx, view);
    cx.simulate_keystrokes("shift-g");
    settle(&mut cx);
    assert_eq!(state(&shell, &mut cx), (3, vec![3]), "G in {view}");
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn g_jumps_to_the_last_row_in_list(cx: &mut TestAppContext) {
    g_jumps_to_the_last_row(cx, "list");
}

#[gpui::test]
fn g_jumps_to_the_last_row_in_columns(cx: &mut TestAppContext) {
    g_jumps_to_the_last_row(cx, "columns");
}

#[gpui::test]
fn g_jumps_to_the_last_row_in_grid(cx: &mut TestAppContext) {
    g_jumps_to_the_last_row(cx, "grid");
}

#[gpui::test]
fn g_jumps_to_the_last_row_in_dual(cx: &mut TestAppContext) {
    g_jumps_to_the_last_row(cx, "dual");
}

// The footer's shown message is in the error role.
fn said_as_error(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> bool {
    shell.update(cx, |shell, cx| {
        shell.status_messages(cx, |messages, _| messages.shown().is_error)
    })
}

// Marks.js follow in Grid: an arrow carries the landed lone row, and Escape still climbs through it.
#[gpui::test]
fn a_grid_arrow_carries_the_landing_and_escape_climbs(cx: &mut TestAppContext) {
    let (shell, mut cx) = launched(cx, "grid");
    cx.simulate_keystrokes("left");
    settle(&mut cx);
    assert_eq!(
        state(&shell, &mut cx),
        (1, vec![1]),
        "the lone mark follows"
    );
    cx.simulate_keystrokes("escape");
    settle(&mut cx);
    assert_eq!(
        asked(&shell, &mut cx),
        "/",
        "Escape climbs past the carried landing"
    );
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

// Pane.qml openPasteAs: an empty clipboard is root.message(..., false), said before any menu opens.
#[gpui::test]
fn p_with_an_empty_clipboard_says_why(cx: &mut TestAppContext) {
    let (shell, mut cx) = launched(cx, "list");
    cx.simulate_keystrokes("shift-p");
    settle(&mut cx);
    assert_eq!(read(&shell, &mut cx, "contextMenuVisible", &[]), "false");
    assert!(shell.read_with(&cx, |shell, _| shell.menu.captured.is_none()));
    assert!(!said_as_error(&shell, &mut cx), "the info role");
    assert_eq!(
        read(&shell, &mut cx, "lastMessage", &[]),
        "There is nothing to paste; y copies and x cuts."
    );
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

// Pane.qml openPasteAs: with paths on the clipboard, P opens the cursor's menu on its Paste as flyout.
#[gpui::test]
fn p_with_paths_on_the_clipboard_opens_paste_as(cx: &mut TestAppContext) {
    let (shell, mut cx) = launched(cx, "list");
    copied(&shell, &mut cx);
    cx.simulate_keystrokes("shift-p");
    assert_eq!(read(&shell, &mut cx, "contextMenuSubmenuEntries", &[]), "");
    answer(&shell, &mut cx, &[FILE]);
    assert_eq!(read(&shell, &mut cx, "contextMenuVisible", &[]), "true");
    assert!(
        read(&shell, &mut cx, "contextMenuSubmenuEntries", &[]).contains("Link"),
        "the Paste as flyout is open: {}",
        read(&shell, &mut cx, "contextMenuSubmenuEntries", &[])
    );
    assert_eq!(read(&shell, &mut cx, "lastMessage", &[]), "");
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

// Focus.js pasteAs: Recent is a history, so P refuses there before any menu, whatever the clipboard holds.
#[gpui::test]
fn p_in_recent_refuses_before_any_menu(cx: &mut TestAppContext) {
    let (shell, mut cx) = launched(cx, "list");
    copied(&shell, &mut cx);
    let recent = flea::ui_logic_picker_portal::RECENT;
    let done = cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.step(0, Step::Open(recent.into()), window, cx)
        })
    });
    assert_eq!(done, Ok(true));
    land(&shell, &mut cx, recent, home(), 2);
    cx.simulate_keystrokes("shift-p");
    settle(&mut cx);
    assert_eq!(read(&shell, &mut cx, "contextMenuVisible", &[]), "false");
    assert!(!said_as_error(&shell, &mut cx), "the info role");
    assert_eq!(
        read(&shell, &mut cx, "lastMessage", &[]),
        "Recent cannot take a paste. Open a folder first"
    );
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}
