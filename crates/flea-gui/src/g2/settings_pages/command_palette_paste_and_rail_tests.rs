//! Regression tests for Command Palette Paste menu-verdict parity.
use super::command_palette_tests::shell_with_files;
use crate::{backend::Backend, state::Shell};
use flea::protocol::{OpenFolder, RowFacts};
use gpui::{Entity, TestAppContext, VisualTestContext};

const DIR_MODE: u32 = 0o040755;
const FILE_MODE: u32 = 0o100644;

fn palette_action_state(
    shell: &Entity<Shell>,
    query: &str,
    action: &str,
    cx: &mut VisualTestContext,
) -> (bool, String) {
    shell.update_in(cx, |shell, _, cx| {
        let view = shell
            .settings
            .sheet
            .as_ref()
            .expect("Command Palette must be open")
            .clone();
        view.update(cx, |view, _| {
            view.sheet.query_changed(query.into());
            let row = view
                .sheet
                .ranked
                .iter()
                .find(|r| r.action == action || r.menu_action == action)
                .unwrap_or_else(|| panic!("missing palette row {action} for query {query:?}"));
            let out = (row.disabled, row.reason.resolve(&view.sheet.catalog));
            view.sheet.query_changed(String::new());
            out
        })
    })
}

fn deliver_clip(shell: &Entity<Shell>, line: &str, cx: &mut VisualTestContext) {
    shell.update_in(cx, |shell, window, cx| {
        shell.receive(0, Backend::test_reply_line(line), window, cx);
    });
    cx.run_until_parked();
}

fn set_dir_writable(shell: &Entity<Shell>, writable: bool, cx: &mut VisualTestContext) {
    shell.update(cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        let path = host.pane.path().to_owned();
        host.backend
            .as_ref()
            .expect("pane backend")
            .test_writable(&path, writable);
    });
}

#[gpui::test]
fn command_palette_paste_supports_image_clipboard_and_disables_unpasteable_states(
    cx: &mut TestAppContext,
) {
    let (shell, mut cx, _) = shell_with_files(&["alpha.txt"], cx);
    let (nothing, read_only) = shell.read_with(&cx, |shell, _| {
        (
            shell.locale.catalog.tr("paste.nothing"),
            shell.locale.catalog.tr("palette.reason.read_only"),
        )
    });

    cx.simulate_keystrokes("ctrl-shift-p");
    cx.run_until_parked();
    assert_eq!(
        palette_action_state(&shell, "paste", "paste", &mut cx),
        (true, nothing.clone()),
        "empty clipboard disables Paste"
    );
    assert_eq!(
        palette_action_state(&shell, "move here", "movePaste", &mut cx),
        (true, nothing.clone()),
        "empty clipboard disables Move here"
    );

    // Image on clipboard enables Paste and Move here while the palette stays open, keeping Paste As disabled.
    deliver_clip(
        &shell,
        r#"{"t":"clip","op":"changed","clip":"image","paths":[],"token":""}"#,
        &mut cx,
    );
    assert_eq!(
        palette_action_state(&shell, "paste", "paste", &mut cx),
        (false, String::new()),
        "image on clipboard must enable Paste in Command Palette"
    );
    assert_eq!(
        palette_action_state(&shell, "move here", "movePaste", &mut cx),
        (false, String::new()),
        "image on clipboard must enable Move here in Command Palette"
    );
    assert_eq!(
        palette_action_state(&shell, "paste as", "pasteAs", &mut cx),
        (true, nothing.clone()),
        "image on clipboard keeps Paste As disabled"
    );

    // In a read-only folder, an image clipboard cannot be written and reports read-only, not empty clipboard.
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    set_dir_writable(&shell, false, &mut cx);
    cx.simulate_keystrokes("ctrl-shift-p");
    cx.run_until_parked();
    assert_eq!(
        palette_action_state(&shell, "paste", "paste", &mut cx),
        (true, read_only.clone()),
        "read-only folder disables image Paste with read-only reason"
    );
    assert_eq!(
        palette_action_state(&shell, "move here", "movePaste", &mut cx),
        (true, read_only),
        "read-only folder disables image Move here with read-only reason"
    );

    // Clearing the clipboard in a writable folder disables Paste again with paste.nothing.
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    set_dir_writable(&shell, true, &mut cx);
    deliver_clip(
        &shell,
        r#"{"t":"clip","op":"changed","clip":"none","paths":[],"token":""}"#,
        &mut cx,
    );
    cx.simulate_keystrokes("ctrl-shift-p");
    cx.run_until_parked();
    assert_eq!(
        palette_action_state(&shell, "paste", "paste", &mut cx),
        (true, nothing),
        "cleared clipboard disables Paste again"
    );
}

#[gpui::test]
fn command_palette_paste_supports_text_path_even_in_read_only_folder(cx: &mut TestAppContext) {
    let (shell, mut cx, _) = shell_with_files(&["alpha.txt"], cx);
    let (nothing, read_only) = shell.read_with(&cx, |shell, _| {
        (
            shell.locale.catalog.tr("paste.nothing"),
            shell.locale.catalog.tr("palette.reason.read_only"),
        )
    });
    set_dir_writable(&shell, false, &mut cx);
    deliver_clip(
        &shell,
        r#"{"t":"clip","op":"changed","clip":"text","paths":[],"token":""}"#,
        &mut cx,
    );

    cx.simulate_keystrokes("ctrl-shift-p");
    cx.run_until_parked();
    assert_eq!(
        palette_action_state(&shell, "paste", "paste", &mut cx),
        (false, String::new()),
        "text path on clipboard must enable Paste even in a read-only folder"
    );
    assert_eq!(
        palette_action_state(&shell, "paste as", "pasteAs", &mut cx),
        (true, nothing.clone()),
        "text on clipboard keeps Paste As disabled"
    );
    assert_eq!(
        palette_action_state(&shell, "move here", "movePaste", &mut cx),
        (true, nothing),
        "text on clipboard keeps Move here disabled"
    );
    assert_eq!(
        palette_action_state(&shell, "new file", "newFile", &mut cx),
        (true, read_only),
        "non-paste writes still follow listed folder writability"
    );
}

#[gpui::test]
fn command_palette_paste_follows_writable_folder_opened_in_place_inside_read_only_parent(
    cx: &mut TestAppContext,
) {
    let (shell, mut cx, _) = shell_with_files(&[], cx);
    let read_only = shell.read_with(&cx, |shell, _| {
        shell.locale.catalog.tr("palette.reason.read_only")
    });

    // Build an outline listing with folder A opened in place and cursor on its child A/child.txt.
    shell.update(&mut cx, |shell, _| {
        let host = shell.panes[0].as_mut().unwrap();
        host.outline_used = true;
        host.pane.held = std::rc::Rc::new(crate::list::pane::Held {
            listing: host.pane.held.listing,
            total: 3,
            start: 0,
            rows: vec![
                RowFacts {
                    name: "A".into(),
                    dir: true,
                    open: true,
                    depth: 0,
                    mode: DIR_MODE,
                    ..Default::default()
                },
                RowFacts {
                    name: "A/child.txt".into(),
                    dir: false,
                    open: false,
                    depth: 1,
                    mode: FILE_MODE,
                    ..Default::default()
                },
                RowFacts {
                    name: "top.txt".into(),
                    dir: false,
                    open: false,
                    depth: 0,
                    mode: FILE_MODE,
                    ..Default::default()
                },
            ],
        });
        host.pane.cursor = 1;
        host.pane.open_folders = vec![OpenFolder {
            name: "A".into(),
            writable: true,
            identity: Some((7, 1)),
        }];
    });
    set_dir_writable(&shell, false, &mut cx);
    deliver_clip(
        &shell,
        r#"{"t":"clip","op":"changed","clip":"copy","paths":["/other/a.txt"],"token":"T1"}"#,
        &mut cx,
    );

    cx.simulate_keystrokes("ctrl-shift-p");
    cx.run_until_parked();
    assert_eq!(
        palette_action_state(&shell, "paste", "paste", &mut cx),
        (false, String::new()),
        "writable folder opened in place must enable Paste even inside a read-only parent"
    );
    assert_eq!(
        palette_action_state(&shell, "paste as", "pasteAs", &mut cx),
        (false, String::new()),
        "writable folder opened in place must enable Paste As for copied files"
    );
    assert_eq!(
        palette_action_state(&shell, "move here", "movePaste", &mut cx),
        (false, String::new()),
        "writable folder opened in place must enable Move here"
    );
    assert_eq!(
        palette_action_state(&shell, "rename", "rename", &mut cx),
        (true, read_only.clone()),
        "parent-folder writes still follow the read-only listed parent"
    );

    // Image clipboard inside the same writable opened-in-place folder also keeps Paste enabled.
    deliver_clip(
        &shell,
        r#"{"t":"clip","op":"changed","clip":"image","paths":[],"token":""}"#,
        &mut cx,
    );
    assert_eq!(
        palette_action_state(&shell, "paste", "paste", &mut cx),
        (false, String::new()),
        "image paste into writable opened-in-place folder stays enabled"
    );

    // Inverse: read-only folder opened in place inside a writable parent disables Paste.
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    set_dir_writable(&shell, true, &mut cx);
    shell.update(&mut cx, |shell, _| {
        shell.panes[0].as_mut().unwrap().pane.open_folders[0].writable = false;
    });
    deliver_clip(
        &shell,
        r#"{"t":"clip","op":"changed","clip":"copy","paths":["/other/b.txt"],"token":"T2"}"#,
        &mut cx,
    );
    cx.simulate_keystrokes("ctrl-shift-p");
    cx.run_until_parked();
    assert_eq!(
        palette_action_state(&shell, "paste", "paste", &mut cx),
        (true, read_only.clone()),
        "read-only opened-in-place folder disables Paste inside a writable parent"
    );
    assert_eq!(
        palette_action_state(&shell, "rename", "rename", &mut cx),
        (false, String::new()),
        "rename still follows the writable listed parent"
    );
}
