//! Settings > View > Opening "Extract archives when opened" (on by default): real archives extract once on open while Space/l and package formats keep Quick Look.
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
const ALREADY_EXTRACTING: &str = "Already extracting that archive.";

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

fn report_formats(shell: &Entity<crate::state::Shell>, cx: &mut VisualTestContext, tools: bool) {
    receive(
        shell,
        cx,
        &format!(
            r#"{{"t":"formats","archive":["zip"],"extract":{{"archive":{tools},"sevenZip":{tools},"zip":{tools}}}}}"#
        ),
    );
    sent();
}

// Applies extractOnOpen through settings and reports backend archive tool capabilities.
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
    report_formats(shell, cx, tools);
}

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
fn default_on_enter_and_double_click_extract_and_block_double_press_before_extractstarted(
    cx: &mut TestAppContext,
) {
    let (shell, mut cx, _, _keep) = shell(cx);
    // Do NOT set extractOnOpen explicitly: verify default is ON.
    report_formats(&shell, &mut cx, true);
    set_cursor(&shell, &mut cx, 2);
    cx.simulate_keystrokes("enter");
    assert_eq!(
        extracts(),
        [EXTRACT],
        "Enter extracts beside the archive by default"
    );
    assert_eq!(
        looking(&shell, &mut cx),
        "false",
        "no preview opens over it"
    );
    // Second Enter BEFORE any archivestarted/extractstarted reply arrives is blocked by synchronous registration.
    cx.simulate_keystrokes("enter");
    assert_eq!(
        extracts(),
        Vec::<String>::new(),
        "a rapid second Enter starts no duplicate extract"
    );
    assert_eq!(status(&shell, &mut cx), ALREADY_EXTRACTING);
    // A cancelled/failed extract releases the guard so a retry extracts cleanly.
    finish(&shell, &mut cx, "cancelled");
    let centre = read(&shell, &mut cx, "rowCentre", &["2"]);
    press(&mut cx, &centre, 1);
    assert_eq!(extracts(), Vec::<String>::new(), "one click only selects");
    press(&mut cx, &centre, 2);
    assert_eq!(extracts(), [EXTRACT], "a double click extracts");
    assert!(
        launched().is_empty(),
        "an archive never reaches flea --open"
    );
    quit(&shell, &mut cx);
}

#[gpui::test]
fn menu_open_marked_row_and_neighbour_column_extract_by_default(cx: &mut TestAppContext) {
    let (shell, mut cx, _, _keep) = shell(cx);
    report_formats(&shell, &mut cx, true);
    set_cursor(&shell, &mut cx, 1);
    assert!(menu_open(&shell, &mut cx, 2, &["/files/backup.tar.zst"]));
    assert_eq!(extracts(), [EXTRACT], "context menu Open");
    finish(&shell, &mut cx, "cancelled");
    set_cursor(&shell, &mut cx, 1);
    shell.update(&mut cx, |shell, _| {
        *shell.panes[0].as_mut().unwrap().selected = vec![2]
    });
    cx.simulate_keystrokes("enter");
    resolve_archive(&shell, &mut cx);
    assert_eq!(extracts(), [EXTRACT], "Enter on one marked archive");
    finish(&shell, &mut cx, "cancelled");
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.open_file(0, "/files/backup.tar.zst".into(), window, cx)
        })
    });
    assert_eq!(extracts(), [EXTRACT], "neighbour column open_file");
    assert!(launched().is_empty(), "{:?}", launched());
    assert_eq!(looking(&shell, &mut cx), "false");
    quit(&shell, &mut cx);
}

#[gpui::test]
fn space_and_l_still_open_quick_look_without_extracting(cx: &mut TestAppContext) {
    for key in ["space", "l"] {
        let (shell, mut cx, _, _keep) = shell(cx);
        report_formats(&shell, &mut cx, true);
        set_cursor(&shell, &mut cx, 2);
        cx.simulate_keystrokes(key);
        assert_eq!(extracts(), Vec::<String>::new(), "{key} must not extract");
        assert_eq!(looking(&shell, &mut cx), "true", "{key} opens Quick Look");
        assert!(launched().is_empty());
        quit(&shell, &mut cx);
    }
}

#[gpui::test]
fn packages_disk_images_and_appimages_do_not_auto_extract_on_open(cx: &mut TestAppContext) {
    let (shell, mut cx, _, _keep) = shell(cx);
    report_formats(&shell, &mut cx, true);
    let archive_row = |name: &str| {
        let mut r = row(name, false);
        r.icon = "package-x-generic".into();
        r
    };
    land(
        &shell,
        &mut cx,
        "/files",
        vec![
            archive_row("app.deb"),
            archive_row("lib.jar"),
            archive_row("disc.iso"),
            row("tool.AppImage", false),
            row("notes.txt", false),
            row("old.zip", true),
        ],
        2,
    );
    for (idx, label) in [(0, ".deb"), (1, ".jar"), (2, ".iso")] {
        set_cursor(&shell, &mut cx, idx);
        cx.simulate_keystrokes("enter");
        assert_eq!(extracts(), Vec::<String>::new(), "{label} must not extract");
        assert_eq!(looking(&shell, &mut cx), "true", "{label} keeps Quick Look");
        cx.simulate_keystrokes("escape");
    }
    set_cursor(&shell, &mut cx, 3);
    cx.simulate_keystrokes("enter");
    assert_eq!(
        extracts(),
        Vec::<String>::new(),
        ".AppImage must not extract"
    );
    assert_eq!(
        launched(),
        ["/files/tool.AppImage"],
        ".AppImage launches as program"
    );
    set_cursor(&shell, &mut cx, 4);
    cx.simulate_keystrokes("enter");
    assert_eq!(
        launched(),
        ["/files/notes.txt"],
        "plain file opens normally"
    );
    set_cursor(&shell, &mut cx, 5);
    cx.simulate_keystrokes("enter");
    assert_eq!(
        extracts(),
        Vec::<String>::new(),
        "folder navigates normally"
    );
    quit(&shell, &mut cx);
}

#[gpui::test]
fn toggling_extract_on_open_off_or_missing_tools_restores_quick_look(cx: &mut TestAppContext) {
    for (on, tools) in [(false, true), (true, false)] {
        let (shell, mut cx, _, _keep) = shell(cx);
        switch(&shell, &mut cx, on, tools);
        set_cursor(&shell, &mut cx, 2);
        cx.simulate_keystrokes("enter");
        assert_eq!(extracts(), Vec::<String>::new(), "on={on} tools={tools}");
        assert_eq!(
            looking(&shell, &mut cx),
            "true",
            "Enter Quick Looks when on={on} tools={tools}"
        );
        cx.simulate_keystrokes("escape");
        let centre = read(&shell, &mut cx, "rowCentre", &["2"]);
        press(&mut cx, &centre, 2);
        assert_eq!(
            extracts(),
            Vec::<String>::new(),
            "double-click on={on} tools={tools}"
        );
        assert_eq!(
            looking(&shell, &mut cx),
            "true",
            "double-click Quick Looks when on={on} tools={tools}"
        );
        quit(&shell, &mut cx);
    }
}

#[gpui::test]
fn cancelling_password_card_releases_extract_guard_for_retry(cx: &mut TestAppContext) {
    let (shell, mut cx, _, _keep) = shell(cx);
    report_formats(&shell, &mut cx, true);
    set_cursor(&shell, &mut cx, 2);
    cx.simulate_keystrokes("enter");
    assert_eq!(extracts(), [EXTRACT]);
    receive(
        &shell,
        &mut cx,
        r#"{"t":"archivedone","id":7,"ok":false,"verified":true,"err":"encrypted","path":"/files/backup.tar.zst","dest":"/files/backup"}"#,
    );
    assert!(shell.read_with(&cx, |s, _| s.operations.archive.extract.opened()));
    cx.simulate_keystrokes("escape");
    assert!(shell.read_with(&cx, |s, _| !s.operations.archive.extract.opened()));
    // Guard must be cleared so pressing Enter again starts a fresh extract.
    cx.simulate_keystrokes("enter");
    assert_eq!(extracts(), [EXTRACT]);
    quit(&shell, &mut cx);
}

#[gpui::test]
fn plugin_place_archive_stays_off_auto_extract_and_falls_back_to_preview(cx: &mut TestAppContext) {
    let (shell, mut cx, _, _keep) = shell(cx);
    report_formats(&shell, &mut cx, true);
    shell.update(&mut cx, |shell, _| {
        let host = shell.panes[0].as_mut().unwrap();
        let now = host.pane.now();
        assert!(host
            .pane
            .begin("plugin://demo/files".into(), Default::default(), now));
    });
    let mut zip = row("bundle.zip", false);
    zip.icon = "package-x-generic".into();
    land(&shell, &mut cx, "plugin://demo/files", vec![zip], 2);
    sent();
    set_cursor(&shell, &mut cx, 0);
    cx.simulate_keystrokes("enter");
    assert!(extracts().is_empty(), "Enter must not extract here");
    assert_eq!(
        looking(&shell, &mut cx),
        "true",
        "plugin:// archive falls back to Quick Look"
    );
    cx.simulate_keystrokes("escape");
    let centre = read(&shell, &mut cx, "rowCentre", &["0"]);
    press(&mut cx, &centre, 2);
    assert!(extracts().is_empty(), "Double-click must not extract");
    assert_eq!(
        looking(&shell, &mut cx),
        "true",
        "double-click on plugin:// archive falls back to Quick Look"
    );
    quit(&shell, &mut cx);
}

fn set_writable(shell: &Entity<crate::state::Shell>, cx: &VisualTestContext, dir: &str, on: bool) {
    shell.read_with(cx, |s, _| {
        let host = s.panes[0].as_ref().unwrap();
        host.backend.as_ref().unwrap().test_writable(dir, on);
    });
}

#[gpui::test]
fn archive_open_respects_parent_permissions(cx: &mut TestAppContext) {
    for writable in [true, false] {
        let (shell, mut cx, _, _keep) = shell(cx);
        switch(&shell, &mut cx, true, true);
        land(&shell, &mut cx, "/files", vec![row("backup.zip", false)], 2);
        set_writable(&shell, &cx, "/files", writable);
        set_cursor(&shell, &mut cx, 0);
        cx.simulate_keystrokes("enter");
        assert_eq!(extracts().len(), usize::from(writable));
        assert_eq!(looking(&shell, &mut cx), (!writable).to_string());
        quit(&shell, &mut cx);
    }
}

#[gpui::test]
fn read_only_neighbour_archive_previews_the_requested_path(cx: &mut TestAppContext) {
    let (shell, mut cx, _, _keep) = shell(cx);
    switch(&shell, &mut cx, true, true);
    set_cursor(&shell, &mut cx, 1);
    set_writable(&shell, &cx, "/other", false);
    sent();
    let path = "/other/backup.tar.zst";
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| shell.open_file(0, path.into(), window, cx))
    });
    cx.run_until_parked();
    assert_eq!(looking(&shell, &mut cx), "true");
    let view = shell.read_with(&cx, |s, cx| {
        let host = s.quick_look.as_ref().unwrap();
        assert_eq!(host.row, None);
        assert_eq!(host.view.read(cx).subject().unwrap().name, "backup.tar.zst");
        host.view.clone()
    });
    let lines = sent();
    assert!(lines.iter().any(|line| {
        field_str(line, "c").as_deref() == Some("meta")
            && field_str(line, "path").as_deref() == Some(path)
            && flea::json::field_bool(line, "archive")
    }));
    assert!(!lines
        .iter()
        .any(|line| field_str(line, "c").as_deref() == Some("archive")));
    assert!(launched().is_empty());
    use crate::g2::quick_look_overlay::Hit;
    cx.update(|_, cx| view.update(cx, |ql, cx| ql.activate(Hit::OpenWith, cx)));
    cx.run_until_parked();
    shell.read_with(&cx, |s, _| assert!(s.open_with.is_none()));
    quit(&shell, &mut cx);
}

#[gpui::test]
fn neighbour_archive_uses_the_peek_permission_before_a_listing(cx: &mut TestAppContext) {
    use crate::{columns::peeks::Peeked, window::columns_tests::host};
    use flea::keys::Context as Keys;
    let (shell, mut cx, _, _keep) = shell(cx);
    switch(&shell, &mut cx, true, true);
    set_cursor(&shell, &mut cx, 1);
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.set_view(crate::window::startup::View::Columns, window, cx);
            let mut doc = host::document(shell, "/other", &[("requested.zip", false)], false);
            if let Json::Obj(fields) = &mut doc {
                fields.push(("w".into(), Json::Bool(false)));
            }
            let peek = Peeked::from_json(&doc).unwrap().unwrap();
            let pane = shell.panes[0].as_mut().unwrap();
            let peeks = &mut pane.columns.as_mut().unwrap().area.peeks;
            peeks.pending.track(&peek.path, &peek.sent());
            shell.columns_event(0, &crate::backend::Event::Peeked(doc), window, cx);
            shell.open_file(0, "/other/requested.zip".into(), window, cx);
        });
    });
    assert_eq!(looking(&shell, &mut cx), "true");
    assert!(extracts().is_empty());
    assert!(launched().is_empty());
    shell.read_with(&cx, |s, _| {
        assert_eq!(s.keyboard.context, Keys::Preview);
        assert_ne!(s.quick_look.as_ref().unwrap().meta, 0);
    });
    cx.simulate_keystrokes("escape");
    assert_eq!(looking(&shell, &mut cx), "false");
    shell.read_with(&cx, |s, _| {
        assert_eq!(s.keyboard.context, Keys::Listing);
        assert_eq!(s.quick_look.as_ref().unwrap().meta, 0);
    });
    assert_eq!(read(&shell, &mut cx, "cursor", &[]), "1");
    cx.simulate_keystrokes("down");
    assert_eq!(read(&shell, &mut cx, "cursor", &[]), "2");
    quit(&shell, &mut cx);
}
