//! What an outline paste refuses: a folder that cannot be written, a cursor with no row yet, and a listing that moved on.
use super::super::super::test_shell::{land, land_window, open, row, sent, set_cursor, status};
use super::super::{press, reply};
use super::{copied, facts, landed, menu_paste, offered, outline, png, rows, stop, CHILD, FILE};
use crate::{navigation::anchor::Anchor, state::Shell};
use flea::json::{field_str, field_usize};
use flea::protocol::{FolderFacts, Reply, RowFacts};
use flea::ui_logic_context_menus::build::listing_entries;
use gpui::{Entity, TestAppContext, VisualTestContext};

// Whether the row menu greys Paste, Paste as and Rename, over a parent and an open folder of these permissions.
fn greyed(cx: &mut TestAppContext, parent: bool, child: bool, scrolled: bool) -> [bool; 3] {
    let (shell, mut cx) = open(cx, "default");
    outline(&shell, &mut cx, 0);
    let (start, rows, total) = if scrolled {
        let rows = (300..620)
            .map(|n| RowFacts {
                depth: 1,
                ..row(&format!("A/f{n}.txt"), false)
            })
            .collect();
        (300, rows, 5000)
    } else {
        (0, rows(), rows().len())
    };
    let rows = Reply::Rows {
        start,
        rows,
        listing: 3,
    };
    relist(&shell, &mut cx, ("/files", total), facts(child), rows);
    let at = if scrolled { 310 } else { CHILD };
    let entries = cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let host = shell.panes[0].as_ref().unwrap();
            assert_eq!(host.pane.held.row(0).is_none(), scrolled, "A is off screen");
            // Only the listed folder ever named itself, so A has no answer but its own.
            let backend = host.backend.as_ref().unwrap();
            backend.test_writable("/files", parent);
            shell.open_menu(0, Some(at), (40., 40.), window, cx);
            assert!(shell.menu.captured.is_some(), "the menu opened");
            listing_entries(&shell.menu.context)
        })
    });
    stop(&shell, &mut cx);
    ["paste", "pasteAs", "rename"].map(|action| {
        let entry = entries.iter().find(|entry| entry.action == action);
        entry.expect("the row menu has it").disabled
    })
}

#[gpui::test]
fn outline_paste_menu_asks_the_open_folder_and_never_guesses(cx: &mut TestAppContext) {
    for scrolled in [false, true] {
        for (parent, child) in [(true, false), (false, false), (false, true), (true, true)] {
            assert_eq!(
                greyed(cx, parent, child, scrolled),
                [!child, !child, !parent],
                "parent {parent}, open folder {child}, scrolled {scrolled}"
            );
        }
    }
}

#[gpui::test]
fn outline_paste_into_a_folder_nothing_answered_for_refuses(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(cx, "default");
    outline(&shell, &mut cx, 0);
    let answer = Reply::Rows {
        start: 0,
        rows: rows(),
        listing: 3,
    };
    relist(
        &shell,
        &mut cx,
        ("/files", rows().len()),
        FolderFacts::default(),
        answer,
    );
    set_cursor(&shell, &mut cx, CHILD);
    refuses(&shell, &mut cx, |cx| cx.simulate_keystrokes("ctrl-v"));
    let writable = shell.read_with(&cx, |shell, _| {
        shell
            .listing_menu_context(0, &[CHILD], CHILD, false)
            .paste_writable
    });
    assert_eq!(writable, Some(false));
    stop(&shell, &mut cx);
}

// Asks for a fresh listing as F5 does, then answers it.
fn relist(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    listed: (&str, usize),
    folder: FolderFacts,
    rows: Reply,
) {
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.navigate(0, listed.0.into(), None, Default::default(), window, cx)
        })
    });
    land_window(shell, cx, 0, listed, folder, rows);
    sent();
}

#[track_caller]
fn refuses(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    act: impl FnOnce(&mut VisualTestContext),
) {
    sent();
    act(cx);
    cx.run_until_parked();
    let lines = sent();
    assert!(!lines.iter().any(|line| line.contains("dest")), "{lines:?}");
    let busy = shell.read_with(cx, |shell, _| shell.locale.catalog.tr("pane.busy"));
    assert_eq!(status(shell, cx), busy);
}

#[gpui::test]
fn outline_paste_as_on_a_row_not_read_yet_never_opens_the_panes_menu(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(cx, "default");
    outline(&shell, &mut cx, 5000);
    set_cursor(&shell, &mut cx, 4000);
    refuses(&shell, &mut cx, |cx| {
        press(cx, "default", "pasteAs", "text", "P")
    });
    assert!(shell.read_with(&cx, |shell, _| shell.menu.captured.is_none()));
    stop(&shell, &mut cx);
}

#[gpui::test]
fn outline_paste_waits_for_a_cursor_still_settling(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(cx, "default");
    outline(&shell, &mut cx, 0);
    set_cursor(&shell, &mut cx, CHILD);
    let settle = |cx: &mut VisualTestContext, locate| {
        shell.update(cx, |shell, _| {
            let host = shell.panes[0].as_mut().unwrap();
            let mut anchor = Anchor::capture(&host.pane, &[], false, false);
            anchor.locate = locate;
            host.nav.anchor = locate.map(|_| anchor);
            assert_eq!(host.row_targets_pending(), locate.is_some());
        })
    };
    settle(&mut cx, Some(9));
    refuses(&shell, &mut cx, |cx| {
        press(cx, "default", "pasteAs", "text", "P")
    });
    assert!(shell.read_with(&cx, |shell, _| shell.menu.captured.is_none()));
    settle(&mut cx, None);
    press(&mut cx, "default", "pasteAs", "text", "P");
    let row = shell.read_with(&cx, |shell, _| {
        let capture = shell.menu.captured.as_ref().expect("the menu opened");
        (!capture.background).then_some(capture.cursor)
    });
    assert_eq!(row, Some(CHILD));
    stop(&shell, &mut cx);
}

#[gpui::test]
fn paste_as_on_an_unread_row_keeps_the_folder_menu_without_an_outline(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(cx, "default");
    land(&shell, &mut cx, "/files", vec![row("a.txt", false)], 1);
    copied(&shell, &mut cx);
    set_cursor(&shell, &mut cx, 4000);
    press(&mut cx, "default", "pasteAs", "text", "P");
    assert!(shell.read_with(&cx, |shell, _| {
        let capture = shell.menu.captured.as_ref();
        capture.is_some_and(|capture| capture.background && capture.path == "/files")
    }));
    stop(&shell, &mut cx);
}

const FILES: &str = r#""clip":"copy","paths":["/other/a"]"#;
const IMAGE: &str = r#""clip":"image","paths":[]"#;

// Pastes into A while the clipboard is read, changes the pane, then answers; the lines the answer sent, and whether it was refused aloud.
fn delayed(
    cx: &mut TestAppContext,
    clip: &str,
    change: impl FnOnce(&Entity<Shell>, &mut VisualTestContext),
) -> (Vec<String>, bool) {
    let (shell, mut cx) = open(cx, "default");
    outline(&shell, &mut cx, 0);
    let down = r#"{"t":"clip","op":"changed","error":"watch down"}"#;
    reply(&shell, &mut cx, down);
    set_cursor(&shell, &mut cx, CHILD);
    if clip == IMAGE {
        png(&mut cx)
    } else {
        offered(&mut cx)
    }
    cx.simulate_keystrokes("ctrl-v");
    cx.run_until_parked();
    assert!(sent().iter().any(|line| line.contains("clipGet")));
    change(&shell, &mut cx);
    sent();
    let got = format!(r#"{{"t":"clip","op":"get","ok":true,{clip},"token":"G"}}"#);
    reply(&shell, &mut cx, &got);
    let lines = sent();
    let changed = shell.read_with(&cx, |shell, _| {
        flea::ui_logic_file_clipboard::dest_changed(&shell.locale.catalog)
    });
    let refused = status(&shell, &mut cx) == changed;
    stop(&shell, &mut cx);
    (lines, refused)
}

#[gpui::test]
fn outline_paste_delayed_past_a_relist_writes_nowhere(cx: &mut TestAppContext) {
    type Change = fn(&Entity<Shell>, &mut VisualTestContext);
    let replaced: Change = |shell, cx| {
        let mut other = facts(true);
        other.open[0].identity = Some((7, 99));
        let rows = Reply::Rows {
            start: 0,
            rows: rows(),
            listing: 3,
        };
        relist(shell, cx, ("/files", 7), other, rows);
    };
    let collapsed: Change = |shell, cx| {
        let rows = Reply::Rows {
            start: 0,
            rows: vec![row("A", true), row("top.txt", false)],
            listing: 3,
        };
        relist(shell, cx, ("/files", 2), FolderFacts::default(), rows);
    };
    let left: Change = |shell, cx| {
        let rows = Reply::Rows {
            start: 0,
            rows: vec![row("A", true)],
            listing: 3,
        };
        relist(shell, cx, ("/elsewhere", 1), FolderFacts::default(), rows);
    };
    for (what, change) in [
        ("replaced", replaced),
        ("collapsed", collapsed),
        ("left", left),
    ] {
        for clip in [FILES, IMAGE] {
            let (lines, refused) = delayed(cx, clip, change);
            let wrote = lines.iter().any(|line| line.contains("dest"));
            // The pane shows another listing by now, so a paste made on the last one says nothing there.
            assert!(!wrote && !refused, "{what} {clip}: {lines:?}");
        }
    }
}

#[gpui::test]
fn outline_paste_delayed_past_a_cursor_move_names_the_directory_it_was_shown(
    cx: &mut TestAppContext,
) {
    let (lines, _) = delayed(cx, IMAGE, |shell, cx| set_cursor(shell, cx, FILE));
    assert!(
        lines.iter().any(|line| names_a(line, "pasteimage")),
        "{lines:?}"
    );
}

// Whether the line writes into the A that was listed, device 7 and inode 1.
pub(super) fn names_a(line: &str, command: &str) -> bool {
    field_str(line, "c").as_deref() == Some(command)
        && field_str(line, "dest").as_deref() == Some("/files/A")
        && (field_usize(line, "destDev"), field_usize(line, "destIno")) == (Some(7), Some(1))
}

#[gpui::test]
fn outline_paste_carries_the_open_directory_past_the_collision_question(cx: &mut TestAppContext) {
    for (action, leaf, command) in [("paste", "", "transfer"), ("pasteAs", "pasteLink", "link")] {
        let (shell, mut cx) = open(cx, "default");
        outline(&shell, &mut cx, 0);
        cx.update(|window, cx| {
            shell.update(cx, |shell, cx| {
                shell.open_menu(0, Some(CHILD), (40., 40.), window, cx);
                let capture = shell.menu.captured.clone().expect("the menu opened");
                assert!(shell.clipboard_menu(&capture, action, leaf, &[], window, cx));
            })
        });
        cx.run_until_parked();
        assert_eq!(landed().as_deref(), Some("/files/A"));
        let none = r#"{"t":"collisions","id":1,"total":0,"names":[],"mergeable":false}"#;
        reply(&shell, &mut cx, none);
        let lines = sent();
        assert!(lines.iter().any(|line| names_a(line, command)), "{lines:?}");
        stop(&shell, &mut cx);
    }
    assert_eq!(
        menu_paste(cx, None, "paste", "").0.as_deref(),
        Some("/files")
    );
}

// A pane whose outline shows A as writable with no device and inode, as a mount without them answers.
pub(super) fn nameless(cx: &mut TestAppContext) -> (Entity<Shell>, VisualTestContext) {
    let (shell, mut cx) = open(cx, "default");
    outline(&shell, &mut cx, 0);
    let mut nameless = facts(true);
    nameless.open[0].identity = None;
    let answer = Reply::Rows {
        start: 0,
        rows: rows(),
        listing: 3,
    };
    relist(&shell, &mut cx, ("/files", rows().len()), nameless, answer);
    set_cursor(&shell, &mut cx, CHILD);
    (shell, cx)
}

#[track_caller]
fn writes_nowhere(shell: &Entity<Shell>, cx: &mut VisualTestContext, what: &str) {
    cx.run_until_parked();
    let lines = sent();
    assert!(
        !lines.iter().any(|line| line.contains("dest")),
        "{what}: {lines:?}"
    );
    let changed = shell.read_with(cx, |shell, _| {
        flea::ui_logic_file_clipboard::dest_changed(&shell.locale.catalog)
    });
    assert_eq!(status(shell, cx), changed, "{what}");
    stop(shell, cx);
}

#[gpui::test]
fn outline_paste_into_an_open_folder_with_no_identity_refuses_at_once(cx: &mut TestAppContext) {
    let (shell, mut vcx) = nameless(cx);
    vcx.simulate_keystrokes("ctrl-v");
    writes_nowhere(&shell, &mut vcx, "the key");
    for leaf in ["", "pasteLink", "pasteAbsoluteLink", "pasteHardLink"] {
        let action = if leaf.is_empty() { "paste" } else { "pasteAs" };
        let (shell, mut vcx) = nameless(cx);
        vcx.update(|window, cx| {
            shell.update(cx, |shell, cx| {
                shell.open_menu(0, Some(CHILD), (40., 40.), window, cx);
                let capture = shell.menu.captured.clone().expect("the menu opened");
                sent();
                assert!(shell.clipboard_menu(&capture, action, leaf, &[], window, cx));
            })
        });
        writes_nowhere(&shell, &mut vcx, leaf);
    }
}

#[gpui::test]
fn outline_paste_into_an_open_folder_with_no_identity_refuses_after_the_read(
    cx: &mut TestAppContext,
) {
    for clip in [FILES, IMAGE] {
        let (shell, mut cx) = nameless(cx);
        let down = r#"{"t":"clip","op":"changed","error":"watch down"}"#;
        reply(&shell, &mut cx, down);
        cx.simulate_keystrokes("ctrl-v");
        cx.run_until_parked();
        let asked = sent();
        assert!(
            !asked.iter().any(|line| line.contains("dest")),
            "{clip}: {asked:?}"
        );
        let got = format!(r#"{{"t":"clip","op":"get","ok":true,{clip},"token":"G"}}"#);
        reply(&shell, &mut cx, &got);
        writes_nowhere(&shell, &mut cx, clip);
    }
}
