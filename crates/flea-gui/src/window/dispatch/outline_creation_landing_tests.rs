//! Creation landings keep their parent identity and supersede older watch marks.
use super::*;

fn held_folder_with_marks(cx: &mut TestAppContext, all: bool) {
    let (shell, mut cx) = open(cx, "default");
    outline(&shell, &mut cx, 0);
    set_cursor(&shell, &mut cx, DEEP);
    if all {
        press(&mut cx, "ctrl-a");
    } else {
        shell.update(&mut cx, |shell, _| {
            let host = shell.panes[0].as_mut().unwrap();
            host.input.selection.only(&mut host.selected, DEEP);
        });
    }
    shell.read_with(&cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert_eq!(host.selected.len(), if all { 7 } else { 1 });
    });
    let request = mkdir(&mut cx);
    reply(&shell, &mut cx, r#"{"t":"changed","path":"/files"}"#);
    reread(&shell, &mut cx);
    folder_reply(&shell, &mut cx, request);
    reply(&shell, &mut cx, r#"{"t":"changed","path":"/files"}"#);
    outline_rows(&shell, &mut cx, with_created_folder(), facts(true), 3);

    assert!(
        !sent()
            .iter()
            .any(|line| field_str(line, "c").as_deref() == Some("paths")),
        "a held creation must never ask for bulk rename paths"
    );
    shell.read_with(&cx, |shell, _| {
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
    stop(&shell, &mut cx);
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
    let (shell, mut cx) = open_root(cx, "default");
    outline(&shell, &mut cx, 0);
    bind_file(&shell, &mut cx);
    set_cursor(&shell, &mut cx, DEEP);
    press(&mut cx, "ctrl-a");
    press(&mut cx, "a");
    cx.simulate_input("notes.txt");
    press(&mut cx, "enter");
    let id = field_usize(&command("newfile"), "id").unwrap();
    reply(&shell, &mut cx, r#"{"t":"changed","path":"/files"}"#);
    reread(&shell, &mut cx);
    reply(
        &shell,
        &mut cx,
        &format!(
            r#"{{"t":"menuaction","op":"newFile","id":{id},"ok":true,"path":"/files/A/B/notes.txt"}}"#
        ),
    );
    reply(&shell, &mut cx, r#"{"t":"changed","path":"/files"}"#);
    let mut created = row("A/B/notes.txt", false);
    created.depth = 2;
    let mut listing = rows();
    listing.insert(DEEP + 1, created);
    outline_rows(&shell, &mut cx, listing, facts(true), 3);
    shell.read_with(&cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert_eq!(
            host.selected.as_slice(),
            &[DEEP + 1],
            "only the new file is marked"
        );
        assert_eq!(host.pane.cursor, DEEP + 1);
    });
    no_editor(&shell, &mut cx);
    stop(&shell, &mut cx);
}

fn replaced_parent_on_selected_refresh(cx: &mut TestAppContext, queued: bool) {
    let (shell, mut cx) = open(cx, "default");
    outline(&shell, &mut cx, 0);
    set_cursor(&shell, &mut cx, DEEP);
    let request = mkdir(&mut cx);
    if queued {
        reread(&shell, &mut cx);
    }
    folder_reply(&shell, &mut cx, request);
    if queued {
        outline_rows(&shell, &mut cx, rows(), facts(true), 3);
    }
    assert_eq!(
        field_str(&command("list"), "path").as_deref(),
        Some("/files")
    );
    let listing = if queued { 4 } else { 3 };
    outline_rows(
        &shell,
        &mut cx,
        with_created_folder(),
        replaced_facts(),
        listing,
    );
    shell.read_with(&cx, |shell, _| {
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
    stop(&shell, &mut cx);
}

#[gpui::test]
fn issue_1084_r3_immediate_refresh_rejects_a_replaced_parent(cx: &mut TestAppContext) {
    replaced_parent_on_selected_refresh(cx, false);
}

#[gpui::test]
fn issue_1084_r3_queued_refresh_rejects_a_replaced_parent(cx: &mut TestAppContext) {
    replaced_parent_on_selected_refresh(cx, true);
}

const FAR_ROW: usize = 700;
const FAR_TOTAL: usize = 1321;

fn far_rows(insert_created: bool) -> Vec<RowFacts> {
    let mut listing = Vec::with_capacity(FAR_TOTAL);
    let mut outer = row("A", true);
    outer.open = true;
    listing.push(outer);
    let mut inner = row("A/B", true);
    inner.open = true;
    inner.depth = 1;
    listing.push(inner);
    let mut deep = row("A/B/deep.txt", false);
    deep.depth = 2;
    listing.push(deep);
    for n in 3..FAR_TOTAL - 1 {
        let mut filler = row(&format!("A/B/f{n:04}.txt"), false);
        filler.depth = 2;
        listing.push(filler);
    }
    if insert_created {
        let mut created = row("A/B/New Folder", true);
        created.depth = 2;
        listing.insert(FAR_ROW, created);
    }
    listing
}

fn far_outline(cx: &mut TestAppContext) -> (Entity<Shell>, VisualTestContext) {
    let (shell, mut cx) = open(cx, "default");
    land(&shell, &mut cx, "/files", vec![row("A", true)], 1);
    cx.simulate_keystrokes("ctrl-right");
    cx.run_until_parked();
    let count = shell.read_with(&cx, |shell, _| {
        shell.panes[0].as_ref().unwrap().pane.first_count()
    });
    let rows = far_rows(false);
    let total = rows.len();
    let window = rows[..count.min(rows.len())].to_vec();
    reply(
        &shell,
        &mut cx,
        r#"{"t":"outlinedrew","listing":2,"drawn":[1],"left":[]}"#,
    );
    land_window(
        &shell,
        &mut cx,
        0,
        ("/files", total),
        facts(true),
        Reply::Rows {
            start: 0,
            rows: window,
            listing: 2,
        },
    );
    set_cursor(&shell, &mut cx, 2);
    sent();
    (shell, cx)
}

fn far_window(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    rows: &[RowFacts],
) -> (usize, Vec<RowFacts>) {
    let count = shell.read_with(cx, |shell, _| {
        shell.panes[0].as_ref().unwrap().pane.first_count()
    });
    let start = FAR_ROW.saturating_sub(count / 2).min(rows.len() - count);
    (start, rows[start..start + count].to_vec())
}

#[gpui::test]
fn issue_1084_r4_matching_parent_lands_the_far_item_on_its_first_window(cx: &mut TestAppContext) {
    let (shell, mut cx) = far_outline(cx);
    let request = mkdir(&mut cx);
    folder_reply(&shell, &mut cx, request);
    assert_eq!(
        field_str(&command("list"), "path").as_deref(),
        Some("/files")
    );
    let listing = far_rows(true);
    let (start, rows) = far_window(&shell, &mut cx, &listing);
    land_window(
        &shell,
        &mut cx,
        0,
        ("/files", listing.len()),
        facts(true),
        Reply::Rows {
            start,
            rows,
            listing: 3,
        },
    );
    let lines = sent();
    assert!(
        !lines.iter().any(|line| matches!(
            field_str(line, "c").as_deref(),
            Some("window") | Some("locate")
        )),
        "a matching parent must land on the first returned window: {lines:?}"
    );
    shell.read_with(&cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert_eq!(
            host.selected.as_slice(),
            &[FAR_ROW],
            "the far item is selected on its first landing"
        );
        assert_eq!(host.pane.cursor, FAR_ROW);
        let editor = shell
            .rename
            .edit
            .as_ref()
            .expect("New Folder opens inline rename immediately");
        assert_eq!(editor.source, NEW_FOLDER);
    });
    stop(&shell, &mut cx);
}

#[gpui::test]
fn issue_1084_r4_replaced_parent_keeps_the_old_cursor_on_its_row(cx: &mut TestAppContext) {
    let (shell, mut cx) = far_outline(cx);
    let request = mkdir(&mut cx);
    folder_reply(&shell, &mut cx, request);
    assert_eq!(
        field_str(&command("list"), "path").as_deref(),
        Some("/files")
    );
    let listing = far_rows(true);
    let (start, rows) = far_window(&shell, &mut cx, &listing);
    land_window(
        &shell,
        &mut cx,
        0,
        ("/files", listing.len()),
        replaced_facts(),
        Reply::Rows {
            start,
            rows,
            listing: 3,
        },
    );
    let lines = sent();
    assert!(
        !lines
            .iter()
            .any(|line| field_str(line, "c").as_deref() == Some("locate")),
        "a replaced parent must not locate its namesake child: {lines:?}"
    );
    let window = lines
        .iter()
        .find(|line| field_str(line, "c").as_deref() == Some("window"))
        .expect("a replaced parent restores the old viewport");
    let start = field_usize(window, "start").unwrap();
    let count = field_usize(window, "count").unwrap();
    let viewport = listing[start..start + count].to_vec();
    land_window(
        &shell,
        &mut cx,
        0,
        ("/files", listing.len()),
        replaced_facts(),
        Reply::Rows {
            start,
            rows: viewport,
            listing: 3,
        },
    );
    shell.read_with(&cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(
            host.selected.is_empty() && shell.rename.edit.is_none(),
            "a replacement parent must not select or rename its namesake child"
        );
        assert_eq!(
            host.pane.held.row(host.pane.cursor).unwrap().name,
            "A/B/deep.txt",
            "the cursor stays on its old row"
        );
    });
    stop(&shell, &mut cx);
}
