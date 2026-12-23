//! Settings > View > Opening "Extract archives when opened": every open of an archive runs the menu's Extract once.
use super::{launched, looking, quit, shell};
use crate::{
    backend::Backend,
    window::{
        dispatch::{
            opener_menu_tests::menu_open,
            opener_selection_tests::resolve_archive,
            test_shell::{land, row, sent, set_cursor, status},
        },
        u07_tests::{press, read},
    },
};
use flea::{json::field_str, jsondoc::Json};
use gpui::{Entity, TestAppContext, VisualTestContext};

const EXTRACT: &str = r#"{"c":"archive","op":"extract","path":"/files/backup.tar.zst","dest":"/files/backup","menuId":0}"#;

fn receive(shell: &Entity<crate::state::Shell>, cx: &mut VisualTestContext, line: &str) {
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            // The reader thread records each answer before the window sees it.
            let host = shell.panes[0].as_ref().unwrap();
            host.backend.as_ref().unwrap().test_answered(line);
            shell.receive(0, Backend::test_reply_line(line), window, cx)
        })
    });
    cx.run_until_parked();
}

// The panel's switch as an open window takes it, with a backend whose tools read every archive or none.
fn switch(shell: &Entity<crate::state::Shell>, cx: &mut VisualTestContext, on: bool, tools: bool) {
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let mut data = shell.launch.settings.data.clone();
            if let Json::Obj(fields) = &mut data {
                fields.retain(|(key, _)| key != "extractOnOpen");
                fields.push(("extractOnOpen".into(), Json::Bool(on)));
            }
            shell.apply_settings(data, window, cx)
        })
    });
    receive(
        shell,
        cx,
        &format!(
            r#"{{"t":"formats","archive":["zip"],"extract":{{"archive":{tools},"sevenZip":{tools},"zip":{tools}}}}}"#
        ),
    );
    sent();
}

// The archive requests sent since the last call.
fn extracts() -> Vec<String> {
    sent()
        .into_iter()
        .filter(|line| field_str(line, "c").as_deref() == Some("archive"))
        .collect()
}

fn finish(shell: &Entity<crate::state::Shell>, cx: &mut VisualTestContext, err: &str) {
    receive(shell, cx, r#"{"t":"archivestarted","id":7}"#);
    let ok = err.is_empty();
    receive(
        shell,
        cx,
        &format!(r#"{{"t":"archivedone","id":7,"ok":{ok},"verified":true,"err":"{err}"}}"#),
    );
}

#[gpui::test]
fn enter_and_a_double_click_extract_an_archive_once_while_it_unpacks(cx: &mut TestAppContext) {
    let (shell, cx, _, _keep) = shell(cx);
    switch(&shell, cx, true, true);
    set_cursor(&shell, cx, 2);
    cx.simulate_keystrokes("enter");
    assert_eq!(extracts(), [EXTRACT], "Enter extracts beside the archive");
    assert_eq!(looking(&shell, cx), "false", "no preview opens over it");
    cx.simulate_keystrokes("enter");
    assert_eq!(
        extracts(),
        Vec::<String>::new(),
        "a second Enter starts no second copy"
    );
    assert_eq!(
        status(&shell, cx),
        "Still opening the last file; try again in a moment."
    );
    // A failed extract lets go of the archive, so the next open tries again.
    finish(&shell, cx, "cancelled");
    let centre = read(&shell, cx, "rowCentre", &["2"]);
    press(cx, &centre, 1);
    assert_eq!(extracts(), Vec::<String>::new(), "one click only selects");
    press(cx, &centre, 2);
    assert_eq!(extracts(), [EXTRACT], "a double click extracts");
    assert!(
        launched().is_empty(),
        "an archive never reaches flea --open"
    );
    quit(&shell, cx);
}

#[gpui::test]
fn the_menu_a_marked_row_and_a_neighbour_column_extract_too(cx: &mut TestAppContext) {
    let (shell, cx, _, _keep) = shell(cx);
    switch(&shell, cx, true, true);
    set_cursor(&shell, cx, 1);
    assert!(menu_open(&shell, cx, 2, &["/files/backup.tar.zst"]));
    assert_eq!(extracts(), [EXTRACT], "the menu's Open");
    finish(&shell, cx, "cancelled");
    set_cursor(&shell, cx, 1);
    shell.update(cx, |shell, _| {
        *shell.panes[0].as_mut().unwrap().selected = vec![2]
    });
    cx.simulate_keystrokes("enter");
    resolve_archive(&shell, cx);
    assert_eq!(extracts(), [EXTRACT], "Enter on one marked archive");
    finish(&shell, cx, "cancelled");
    // A double click in a neighbour column opens its file by path alone.
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.open_file(0, "/files/backup.tar.zst".into(), window, cx)
        })
    });
    assert_eq!(extracts(), [EXTRACT], "a neighbour column's file");
    assert!(launched().is_empty(), "{:?}", launched());
    assert_eq!(looking(&shell, cx), "false");
    quit(&shell, cx);
}

#[gpui::test]
fn everything_else_opens_as_before(cx: &mut TestAppContext) {
    let (shell, cx, _, _keep) = shell(cx);
    switch(&shell, cx, true, true);
    set_cursor(&shell, cx, 1);
    cx.simulate_keystrokes("enter");
    assert_eq!(launched(), ["/files/notes.txt"], "a plain file");
    set_cursor(&shell, cx, 3);
    cx.simulate_keystrokes("enter");
    assert_eq!(launched(), ["/files/tool.AppImage"], "a program first");
    land(
        &shell,
        cx,
        "/files",
        vec![row("old.zip", true), row("disc.iso", false)],
        2,
    );
    set_cursor(&shell, cx, 1);
    cx.simulate_keystrokes("enter");
    assert_eq!(looking(&shell, cx), "true", "a disk image only previews");
    cx.simulate_keystrokes("escape");
    set_cursor(&shell, cx, 0);
    cx.simulate_keystrokes("enter");
    assert_eq!(extracts(), Vec::<String>::new(), "a folder navigates");
    quit(&shell, cx);
}

#[gpui::test]
fn an_archive_previews_while_the_setting_is_off_or_no_tool_reads_it(cx: &mut TestAppContext) {
    for (on, tools) in [(false, true), (true, false)] {
        let (shell, cx, _, _keep) = shell(cx);
        switch(&shell, cx, on, tools);
        set_cursor(&shell, cx, 2);
        cx.simulate_keystrokes("enter");
        assert_eq!(extracts(), Vec::<String>::new());
        assert_eq!(looking(&shell, cx), "true", "on {on}, tools {tools}");
        quit(&shell, cx);
    }
}
