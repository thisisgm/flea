//! Creation landings keep their parent identity and supersede older watch marks.
use super::*;

fn held_folder_with_marks(cx: &mut TestAppContext, all: bool) {
    let (shell, cx) = open(cx, "default");
    outline(&shell, cx, 0);
    set_cursor(&shell, cx, DEEP);
    if all {
        press(cx, "ctrl-a");
    } else {
        shell.update(cx, |shell, _| {
            let host = shell.panes[0].as_mut().unwrap();
            host.input.selection.only(&mut host.selected, DEEP);
        });
    }
    shell.read_with(cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert_eq!(host.selected.len(), if all { 7 } else { 1 });
    });
    let request = mkdir(cx);
    reply(&shell, cx, r#"{"t":"changed","path":"/files"}"#);
    reread(&shell, cx);
    folder_reply(&shell, cx, request);
    reply(&shell, cx, r#"{"t":"changed","path":"/files"}"#);
    outline_rows(&shell, cx, with_created_folder(), facts(true), 3);

    assert!(
        !sent()
            .iter()
            .any(|line| field_str(line, "c").as_deref() == Some("paths")),
        "a held creation must never ask for bulk rename paths"
    );
    shell.read_with(cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert_eq!(
            host.selected.as_slice(),
            &[DEEP],
            "only the new folder is marked"
        );
        assert_eq!(host.pane.cursor, DEEP);
        assert_eq!(shell.rename.edit.as_ref().unwrap().source, NEW_FOLDER);
        assert!(
            host.nav.watch.stale,
            "the second watch notice is still owed"
        );
    });
    stop(&shell, cx);
}

#[gpui::test]
fn issue_1084_r3_held_folder_supersedes_multiple_marks(cx: &mut TestAppContext) {
    held_folder_with_marks(cx, true);
}

#[gpui::test]
fn issue_1084_r3_held_folder_supersedes_a_single_mark(cx: &mut TestAppContext) {
    held_folder_with_marks(cx, false);
}

#[gpui::test]
fn issue_1084_r3_held_file_supersedes_the_old_anchor(cx: &mut TestAppContext) {
    let (shell, cx) = open_root(cx, "default");
    outline(&shell, cx, 0);
    bind_file(&shell, cx);
    set_cursor(&shell, cx, DEEP);
    press(cx, "ctrl-a");
    press(cx, "a");
    cx.simulate_input("notes.txt");
    press(cx, "enter");
    let id = field_usize(&command("newfile"), "id").unwrap();
    reply(&shell, cx, r#"{"t":"changed","path":"/files"}"#);
    reread(&shell, cx);
    reply(
        &shell,
        cx,
        &format!(
            r#"{{"t":"menuaction","op":"newFile","id":{id},"ok":true,"path":"/files/A/B/notes.txt"}}"#
        ),
    );
    reply(&shell, cx, r#"{"t":"changed","path":"/files"}"#);
    let mut created = row("A/B/notes.txt", false);
    created.depth = 2;
    let mut listing = rows();
    listing.insert(DEEP + 1, created);
    outline_rows(&shell, cx, listing, facts(true), 3);
    shell.read_with(cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert_eq!(
            host.selected.as_slice(),
            &[DEEP + 1],
            "only the new file is marked"
        );
        assert_eq!(host.pane.cursor, DEEP + 1);
    });
    no_editor(&shell, cx);
    stop(&shell, cx);
}

fn replaced_parent_on_selected_refresh(cx: &mut TestAppContext, queued: bool) {
    let (shell, cx) = open(cx, "default");
    outline(&shell, cx, 0);
    set_cursor(&shell, cx, DEEP);
    let request = mkdir(cx);
    if queued {
        reread(&shell, cx);
    }
    folder_reply(&shell, cx, request);
    if queued {
        outline_rows(&shell, cx, rows(), facts(true), 3);
    }
    assert_eq!(
        field_str(&command("list"), "path").as_deref(),
        Some("/files")
    );
    let listing = if queued { 4 } else { 3 };
    outline_rows(&shell, cx, with_created_folder(), replaced_facts(), listing);
    shell.read_with(cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert_eq!(host.pane.held.listing, listing);
        assert!(
            host.selected.is_empty() && shell.rename.edit.is_none(),
            "a replacement parent must not select or rename its namesake child"
        );
        assert_eq!(
            host.pane.held.row(host.pane.cursor).unwrap().name,
            "A/B/deep.txt"
        );
    });
    stop(&shell, cx);
}

#[gpui::test]
fn issue_1084_r3_immediate_refresh_rejects_a_replaced_parent(cx: &mut TestAppContext) {
    replaced_parent_on_selected_refresh(cx, false);
}

#[gpui::test]
fn issue_1084_r3_queued_refresh_rejects_a_replaced_parent(cx: &mut TestAppContext) {
    replaced_parent_on_selected_refresh(cx, true);
}
