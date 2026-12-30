//! A creation receipt owns its displayed folder and selection only for the request that sent it.
use super::*;
use crate::window::navigate::Step;

const NEW_FOLDER: &str = "/files/A/B/New Folder";
const CHANGED: &str = "the destination folder changed, so nothing was written there";

fn reread(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shell.update_in(cx, |shell, window, cx| {
        assert_eq!(shell.step(0, Step::Reread, window, cx), Ok(true));
    });
    assert_eq!(
        field_str(&command("list"), "path").as_deref(),
        Some("/files")
    );
}

fn folder_reply(shell: &Entity<Shell>, cx: &mut VisualTestContext, request: usize) {
    reply(
        shell,
        cx,
        &format!(
            r#"{{"t":"menuaction","op":"creation","kind":"made","id":{request},"ok":true,"path":"{NEW_FOLDER}"}}"#
        ),
    );
}

fn mkdir(cx: &mut VisualTestContext) -> usize {
    press(cx, "ctrl-shift-n");
    field_usize(&command("mkdir"), "request").unwrap()
}

fn with_created_folder() -> Vec<RowFacts> {
    let mut listing = rows();
    let mut created = row("A/B/New Folder", true);
    created.depth = 2;
    listing.insert(DEEP, created);
    listing
}

fn no_refresh() {
    let pending = sent();
    assert!(
        !pending
            .iter()
            .any(|line| field_str(line, "c").as_deref() == Some("list")),
        "a stale receipt must not request a selected refresh: {pending:?}"
    );
}

fn no_editor(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    assert!(shell.read_with(cx, |shell, _| shell.rename.edit.is_none()));
}

fn expected_folder(line: &str) {
    assert_eq!(
        (field_usize(line, "destDev"), field_usize(line, "destIno")),
        (Some(7), Some(2)),
        "the wire must retain the original folder identity: {line}"
    );
}

fn replaced_facts() -> FolderFacts {
    let mut changed = facts(true);
    changed.open[1].identity = Some((7, 20));
    changed
}

#[gpui::test]
fn issue_1084_r2_new_file_card_keeps_the_original_directory_after_replacement(
    cx: &mut TestAppContext,
) {
    let (shell, mut cx) = open_root(cx, "default");
    outline(&shell, &mut cx, 0);
    bind_file(&shell, &mut cx);
    set_cursor(&shell, &mut cx, DEEP);
    press(&mut cx, "a");
    assert_eq!(file_folder(&shell, &mut cx).as_deref(), Some("/files/A/B"));
    reread(&shell, &mut cx);
    outline_rows(&shell, &mut cx, rows(), replaced_facts(), 3);
    sent();
    cx.simulate_input("notes.txt");
    press(&mut cx, "enter");
    let line = command("newfile");
    expected_folder(&line);
    let id = field_usize(&line, "id").unwrap();
    reply(
        &shell,
        &mut cx,
        &format!(r#"{{"t":"menuaction","op":"newFile","id":{id},"ok":false,"error":"{CHANGED}"}}"#),
    );
    assert!(shell.read_with(&cx, |shell, cx| {
        let view = shell.operation_view(0).unwrap().read(cx);
        matches!(&view.model.dialog, Some(Dialog::NewFile { busy: false, error, .. }) if !error.is_empty())
    }));
    no_refresh();
    no_editor(&shell, &mut cx);
    stop(&shell, &mut cx);
}

#[gpui::test]
fn issue_1084_r2_delayed_mkdir_carries_the_original_directory_after_replacement(
    cx: &mut TestAppContext,
) {
    let (shell, mut cx) = open(cx, "default");
    outline(&shell, &mut cx, 0);
    set_cursor(&shell, &mut cx, DEEP);
    press(&mut cx, "ctrl-shift-n");
    let delayed = command("mkdir");
    reread(&shell, &mut cx);
    expected_folder(&delayed);
    let id = field_usize(&delayed, "request").unwrap();
    reply(
        &shell,
        &mut cx,
        &format!(r#"{{"t":"error","where":"mkdir","path":"/files/A/B","msg":"{CHANGED}"}}"#),
    );
    assert!(shell.read_with(&cx, |shell, _| shell.panes[0].as_ref().unwrap().pane.busy()));
    outline_rows(&shell, &mut cx, rows(), replaced_facts(), 3);
    reply(
        &shell,
        &mut cx,
        &format!(
            r#"{{"t":"menuaction","op":"creation","kind":"made","id":{id},"ok":false,"error":"{CHANGED}"}}"#
        ),
    );
    no_refresh();
    no_editor(&shell, &mut cx);
    stop(&shell, &mut cx);
}

#[gpui::test]
fn issue_1084_r2_mkdir_reply_during_reread_renames_one_nested_row(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(cx, "default");
    outline(&shell, &mut cx, 0);
    set_cursor(&shell, &mut cx, DEEP);
    let request = mkdir(&mut cx);
    reread(&shell, &mut cx);
    folder_reply(&shell, &mut cx, request);
    no_editor(&shell, &mut cx);

    outline_rows(&shell, &mut cx, rows(), facts(true), 3);
    let list = command("list");
    assert_eq!(field_str(&list, "path").as_deref(), Some("/files"));
    no_editor(&shell, &mut cx);

    outline_rows(&shell, &mut cx, with_created_folder(), facts(true), 4);
    shell.read_with(&cx, |shell, _| {
        assert_eq!(
            shell.panes[0].as_ref().unwrap().selected.as_slice(),
            &[DEEP]
        );
        let editor = shell
            .rename
            .edit
            .as_ref()
            .expect("queued refresh must open inline rename");
        assert_eq!(editor.source, NEW_FOLDER);
    });

    press(&mut cx, "escape");
    reread(&shell, &mut cx);
    outline_rows(&shell, &mut cx, with_created_folder(), facts(true), 5);
    no_editor(&shell, &mut cx);
    stop(&shell, &mut cx);
}

#[gpui::test]
fn issue_1084_r2_departure_cancels_a_queued_inline_rename(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(cx, "default");
    outline(&shell, &mut cx, 0);
    set_cursor(&shell, &mut cx, DEEP);
    let request = mkdir(&mut cx);
    reread(&shell, &mut cx);
    folder_reply(&shell, &mut cx, request);
    shell.update_in(&mut cx, |shell, window, cx| {
        let step = Step::OpenPlace("/next".into());
        assert_eq!(shell.step(0, step, window, cx), Ok(true));
    });
    land(&shell, &mut cx, "/next", vec![row("keep", false)], 3);
    no_editor(&shell, &mut cx);
    shell.update_in(&mut cx, |shell, window, cx| {
        let step = Step::OpenPlace("/files".into());
        assert_eq!(shell.step(0, step, window, cx), Ok(true));
    });
    outline_rows(&shell, &mut cx, with_created_folder(), facts(true), 4);
    no_editor(&shell, &mut cx);
    stop(&shell, &mut cx);
}

#[gpui::test]
fn issue_1084_r2_delayed_mkdir_preserves_select_all(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(cx, "default");
    outline(&shell, &mut cx, 0);
    set_cursor(&shell, &mut cx, DEEP);
    let request = mkdir(&mut cx);
    press(&mut cx, "ctrl-a");
    let marks = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |shell, _| {
            let pane = shell.panes[0].as_ref().unwrap();
            assert_eq!(pane.pane.cursor, DEEP);
            assert_eq!(pane.pane.held.listing, 2);
            pane.selected.to_vec()
        })
    };
    assert_eq!(marks(&mut cx), (0..7).collect::<Vec<_>>());
    folder_reply(&shell, &mut cx, request);
    no_refresh();
    assert_eq!(marks(&mut cx), (0..7).collect::<Vec<_>>());
    no_editor(&shell, &mut cx);
    stop(&shell, &mut cx);
}

#[gpui::test]
fn issue_1084_r2_watch_can_renumber_marks_before_a_delayed_mkdir(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(cx, "default");
    outline(&shell, &mut cx, 0);
    set_cursor(&shell, &mut cx, DEEP);
    press(&mut cx, "ctrl-a");
    let request = mkdir(&mut cx);
    cx.update(|window, _| window.activate_window());
    reply(&shell, &mut cx, r#"{"t":"changed","path":"/files"}"#);
    cx.advance_clock(std::time::Duration::from_millis(
        crate::navigation::watch::WATCH_MS + 1,
    ));
    cx.run_until_parked();
    assert_eq!(
        field_str(&command("list"), "path").as_deref(),
        Some("/files")
    );
    let mut earlier = row("A/B/earlier.txt", false);
    earlier.depth = 2;
    let mut renumbered = rows();
    renumbered.insert(DEEP, earlier);
    outline_rows(&shell, &mut cx, renumbered.clone(), facts(true), 3);
    shell.read_with(&cx, |shell, _| {
        let pane = shell.panes[0].as_ref().unwrap();
        assert_eq!(pane.pane.cursor, DEEP + 1);
        assert!(pane.selected.contains(&(DEEP + 1)));
        assert!(!pane.selected.contains(&DEEP));
    });
    sent();
    folder_reply(&shell, &mut cx, request);
    assert_eq!(
        field_str(&command("list"), "path").as_deref(),
        Some("/files")
    );
    let mut created = row("A/B/New Folder", true);
    created.depth = 2;
    renumbered.insert(DEEP, created);
    outline_rows(&shell, &mut cx, renumbered, facts(true), 4);
    shell.read_with(&cx, |shell, _| {
        assert_eq!(
            shell.panes[0].as_ref().unwrap().selected.as_slice(),
            &[DEEP]
        );
        assert_eq!(shell.rename.edit.as_ref().unwrap().source, NEW_FOLDER);
    });
    stop(&shell, &mut cx);
}

#[gpui::test]
fn issue_1084_r2_a_new_refresh_supersedes_the_queued_inline_rename(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(cx, "default");
    outline(&shell, &mut cx, 0);
    set_cursor(&shell, &mut cx, DEEP);
    let request = mkdir(&mut cx);
    reread(&shell, &mut cx);
    folder_reply(&shell, &mut cx, request);
    shell.update_in(&mut cx, |shell, window, cx| {
        assert_eq!(shell.step(0, Step::Refresh(None), window, cx), Ok(false));
    });
    outline_rows(&shell, &mut cx, with_created_folder(), facts(true), 3);
    assert_eq!(
        field_str(&command("list"), "path").as_deref(),
        Some("/files")
    );
    outline_rows(&shell, &mut cx, with_created_folder(), facts(true), 4);
    no_editor(&shell, &mut cx);
    stop(&shell, &mut cx);
}

#[path = "outline_creation_landing_tests.rs"]
mod landing_tests;
