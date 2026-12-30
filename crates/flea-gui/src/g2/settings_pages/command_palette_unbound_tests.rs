//! Regression tests for UNBOUND_ACTIONS visibility and execution in populated and empty folders.
use super::command_palette_tests::shell_with_files;
use crate::{backend::Event as BackendEvent, state::Shell};
use flea::{
    jsondoc::Json,
    keys::UNBOUND_ACTIONS,
    ui_logic_settings_pages::{
        sheet::Candidate,
        update::{State as UpdateState, Status as UpdateStatus},
    },
};
use gpui::{Entity, TestAppContext, VisualTestContext};

fn palette_rows(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<Candidate> {
    shell.read_with(cx, |shell, cx| {
        shell
            .settings
            .sheet
            .as_ref()
            .expect("palette open")
            .read(cx)
            .sheet
            .ranked
            .clone()
    })
}

fn palette_has_unbound(rows: &[Candidate], id: &str) -> bool {
    let menu_leaf = match id {
        "copyRelative" | "copyName" | "copyStem" | "copyUri" | "copyQuoted" => {
            format!("copyAs:{id}")
        }
        "pasteLink" | "pasteAbsoluteLink" | "pasteHardLink" => format!("pasteAs:{id}"),
        "compressPassword" => "compress:compressPassword".to_owned(),
        "tag1" | "tag2" | "tag3" | "tag4" | "tag5" | "tag6" | "tag7" => format!("tags:{id}"),
        "clearTags" => "tags:__clear__".to_owned(),
        _ => String::new(),
    };
    rows.iter().any(|row| {
        row.action == id
            || row.menu_action == id
            || row.parent_action == id
            || (!menu_leaf.is_empty() && row.menu_action == menu_leaf)
    })
}

fn activate_section0(shell: &Entity<Shell>, cx: &mut VisualTestContext, action: &str) {
    shell.update(cx, |shell, cx| {
        let view = shell.settings.sheet.as_ref().expect("palette open");
        view.update(cx, |view, cx| {
            let pos = view
                .sheet
                .ranked
                .iter()
                .position(|r| r.section == 0 && r.action == action && !r.disabled)
                .unwrap_or_else(|| panic!("missing enabled section-0 command {action}"));
            view.sheet.cursor = pos;
            view.sheet.moved = true;
            cx.notify();
        });
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
}

#[gpui::test]
fn command_palette_populated_folder_exposes_non_menu_and_background_unbound_actions(
    cx: &mut TestAppContext,
) {
    let (shell, mut cx, mut sent) = shell_with_files(&["notes.txt", "other.txt"], cx);
    cx.simulate_keystrokes("ctrl-shift-p");
    cx.run_until_parked();
    let rows = palette_rows(&shell, &mut cx);

    // Non-menu and background-only unbound commands must appear enabled in a populated folder.
    for required in [
        "newFile",
        "clearSelection",
        "openTrash",
        "sort",
        "sortName",
        "sortSize",
        "sortModified",
        "sortCreated",
        "sortKind",
        "sortDefault",
    ] {
        assert!(
            rows.iter()
                .any(|r| r.section == 0 && r.action == required && !r.disabled),
            "populated folder palette must expose enabled section-0 command {required}"
        );
    }

    // Every UNBOUND_ACTIONS id is either present in the palette or absent for a stated menu/runtime condition.
    const ABSENT_ON_PLAIN_LOCAL_FILE: &[&str] = &[
        // File-menu rows/leaves whose context condition does not hold on one plain text file.
        "showOriginal",      // cursor is not a symlink
        "addFavourite",      // cursor is a file, not a folder
        "makeExecutable",    // no shebang
        "compare",           // requires 2 selected items
        "compress",          // no archive formats loaded in fixture
        "compressPassword",  // leaf of compress
        "extract",           // not an archive
        "convert",           // not an image/document and converter absent
        "combineImages",     // requires 2+ images and converter
        "flashDrive",        // not a disk image
        "pasteLink",         // no files on clipboard
        "pasteAbsoluteLink", // no files on clipboard
        "pasteHardLink",     // no files on clipboard
        "clearTags",         // no tags applied on row
        "runScript",         // no user scripts configured
        "taildrop",          // provider not installed
        "airdrop",           // provider not installed
        "flux",              // provider not installed
        "localsend",         // provider not installed
        "sendRclone",        // no rclone remotes
        "dropbox",           // provider not installed
        "sharelink",         // provider not installed
        // Trash-only menu commands.
        "restoreAll",
        "emptyTrash",
        // Condition-gated non-file commands (covered in the live-condition test below).
        "toggleFilterPin", // no standing filter open
        "extThumbs",       // local storage, not network/phone/usb
        "updateFlea",      // no update available
    ];
    for entry in UNBOUND_ACTIONS {
        let present = palette_has_unbound(&rows, entry.action);
        let expected_absent = ABSENT_ON_PLAIN_LOCAL_FILE.contains(&entry.action);
        assert_eq!(
            present, !expected_absent,
            "UNBOUND_ACTIONS id {} mismatch: present={present}, expected_absent={expected_absent}",
            entry.action
        );
    }

    // File-menu-governed conditional commands must remain absent from section 0 on a plain file.
    for menu_governed in [
        "flashDrive",
        "extract",
        "compare",
        "showOriginal",
        "restoreAll",
        "emptyTrash",
        "copyRelative",
        "pasteLink",
        "tag1",
    ] {
        assert!(
            !rows
                .iter()
                .any(|r| r.section == 0 && r.action == menu_governed),
            "file/Trash menu-governed id {menu_governed} must not bypass menu eligibility in section 0"
        );
    }

    // Execute clearSelection cleanly on a non-empty selection.
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    shell.update_in(&mut cx, |shell, window, cx| {
        shell.input_action("selectAll", window, cx);
    });
    assert_eq!(
        shell.read_with(&cx, |s, _| s.panes[0]
            .as_ref()
            .expect("pane")
            .selected
            .len()),
        2
    );
    cx.simulate_keystrokes("ctrl-shift-p");
    cx.run_until_parked();
    activate_section0(&shell, &mut cx, "clearSelection");
    assert!(
        shell.read_with(&cx, |s, _| s.panes[0]
            .as_ref()
            .expect("pane")
            .selected
            .is_empty()),
        "clearSelection from palette must clear marked rows"
    );

    // Execute sortSize and verify backend sort request.
    let _ = sent();
    cx.simulate_keystrokes("ctrl-shift-p");
    cx.run_until_parked();
    activate_section0(&shell, &mut cx, "sortSize");
    let lines = sent();
    assert!(
        lines.iter().any(|l| l.contains(r#""by":"size""#)),
        "sortSize from palette must request size sort: {lines:?}"
    );

    // Execute openTrash (with OS monitor thread disabled for deterministic TestScheduler) and verify Trash opens.
    shell.update_in(&mut cx, |shell, window, cx| {
        shell.mount_trash(window, cx);
        shell
            .trash
            .as_ref()
            .expect("mounted trash")
            .pane
            .update(cx, |pane, _| pane.monitor_start = None);
    });
    cx.simulate_keystrokes("ctrl-shift-p");
    cx.run_until_parked();
    activate_section0(&shell, &mut cx, "openTrash");
    assert!(
        shell.read_with(&cx, |s, cx| s.trash_opened(cx)),
        "openTrash from palette must open Trash"
    );
}

#[gpui::test]
fn command_palette_conditional_unbound_actions_follow_live_conditions(cx: &mut TestAppContext) {
    let (shell, mut cx, _sent) = shell_with_files(&["notes.txt", "other.txt"], cx);

    // 1. toggleFilterPin appears once a filter stands and toggles pin on Enter.
    shell.update_in(&mut cx, |shell, window, cx| {
        assert!(shell.filter_action("filter", window, cx));
    });
    cx.simulate_keystrokes("n o t e");
    cx.run_until_parked();
    shell.update_in(&mut cx, |shell, window, cx| shell.open_palette(window, cx));
    cx.run_until_parked();
    assert!(
        palette_rows(&shell, &mut cx)
            .iter()
            .any(|r| r.section == 0 && r.action == "toggleFilterPin" && !r.disabled),
        "toggleFilterPin must appear enabled while a filter stands"
    );
    activate_section0(&shell, &mut cx, "toggleFilterPin");
    assert!(
        shell.read_with(&cx, |s, _| s.panes[0]
            .as_ref()
            .expect("pane")
            .filter
            .owner
            .pinned()),
        "toggleFilterPin from palette must pin the standing filter"
    );

    // 2. extThumbs appears on network/phone/usb storage and toggles the storage thumbnail switch.
    shell.update_in(&mut cx, |shell, window, cx| {
        let path = shell.panes[0].as_ref().expect("pane").path.clone();
        shell.receive(
            0,
            BackendEvent::ListDetails(crate::list::sizes::Reply::Filesystem {
                path,
                class: "network".into(),
            }),
            window,
            cx,
        );
        shell.open_palette(window, cx);
    });
    cx.run_until_parked();
    assert!(
        palette_rows(&shell, &mut cx)
            .iter()
            .any(|r| r.section == 0 && r.action == "extThumbs" && !r.disabled),
        "extThumbs must appear enabled on network storage in a populated folder"
    );
    activate_section0(&shell, &mut cx, "extThumbs");
    let thumb_network = shell.read_with(&cx, |s, _| {
        s.launch
            .settings
            .data
            .get("preview")
            .and_then(|p| p.get("thumbNetwork"))
            .and_then(Json::as_bool)
    });
    assert_eq!(
        thumb_network,
        Some(true),
        "extThumbs from palette must toggle preview.thumbNetwork"
    );

    // 3. updateFlea appears enabled in a populated folder once an update is available.
    shell.update_in(&mut cx, |shell, window, cx| {
        shell.set_update_status(UpdateStatus {
            state: UpdateState::Available,
            latest: "0.6.3".into(),
            ..Default::default()
        });
        shell.open_palette(window, cx);
    });
    cx.run_until_parked();
    assert!(
        palette_rows(&shell, &mut cx)
            .iter()
            .any(|r| r.section == 0 && r.action == "updateFlea" && !r.disabled),
        "updateFlea must appear enabled in a populated folder when an update is available"
    );
}

#[gpui::test]
fn command_palette_empty_folder_keeps_single_sort_entries_without_duplicates(
    cx: &mut TestAppContext,
) {
    let (shell, mut cx, _) = shell_with_files(&[], cx);
    cx.simulate_keystrokes("ctrl-shift-p");
    cx.run_until_parked();
    let rows = palette_rows(&shell, &mut cx);

    assert!(
        !rows.iter().any(|r| r.parent_action == "sort"),
        "empty folder palette must not duplicate sort:* background menu leaves alongside sort* commands"
    );
    for id in [
        "sort",
        "sortName",
        "sortSize",
        "sortModified",
        "sortCreated",
        "sortKind",
        "sortDefault",
    ] {
        let count = rows
            .iter()
            .filter(|r| r.action == id || r.menu_action == id)
            .count();
        assert_eq!(count, 1, "empty folder palette must list {id} exactly once");
    }
}
