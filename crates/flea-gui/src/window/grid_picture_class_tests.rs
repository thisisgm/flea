//! Regression checks for Grid picture class ordering when fsinfo beats an older listed class before first frame.
use crate::{
    backend::{status::Filesystem, Event as BackendEvent},
    state::Shell,
    window::{
        dispatch::test_shell::{land, open_root, row, sent},
        startup::View,
    },
};
use flea::protocol::{FolderFacts, Reply, RowFacts};
use gpui::{Entity, TestAppContext, VisualTestContext};
use std::time::Duration;

fn fs_details(path: &str, class: &str) -> BackendEvent {
    BackendEvent::FilesystemDetails {
        facts: Filesystem {
            path: path.into(),
            name: "ext4".into(),
            free: Some(1_000_000),
            class: class.into(),
            tagable: Some(class.is_empty()),
        },
        class: class.into(),
    }
}

fn backend_tx(
    shell: &Entity<Shell>,
    cx: &VisualTestContext,
    side: usize,
) -> async_channel::Sender<BackendEvent> {
    shell.read_with(cx, |shell, _| {
        shell.panes[side]
            .as_ref()
            .unwrap()
            .backend
            .as_ref()
            .unwrap()
            .test_output()
    })
}

fn nav(shell: &Entity<Shell>, cx: &mut VisualTestContext, side: usize, path: &str) {
    shell.update_in(cx, |shell, window, cx| {
        assert!(shell.navigate(side, path.into(), None, Default::default(), window, cx));
    });
}

fn switch_view(shell: &Entity<Shell>, cx: &mut VisualTestContext, view: View) {
    shell.update_in(cx, |shell, window, cx| shell.set_view(view, window, cx));
    cx.run_until_parked_with_frame();
}

fn image_row(name: &str) -> RowFacts {
    let mut facts = row(name, false);
    facts.icon = "image-x-generic".into();
    facts
}

fn count_cmd(lines: &[String], cmd: &str) -> usize {
    let needle = format!(r#""c":"{cmd}""#);
    lines.iter().filter(|line| line.contains(&needle)).count()
}

fn sizes_class(shell: &Entity<Shell>, cx: &VisualTestContext) -> Option<String> {
    shell.read_with(cx, |shell, _| {
        shell.panes[0]
            .as_ref()
            .unwrap()
            .sizes
            .class()
            .map(str::to_owned)
    })
}

fn navigate_grid_with_conflicting_classes(
    cx: &mut TestAppContext,
    listed_class: &str,
    fsinfo_class: &str,
) -> (Entity<Shell>, VisualTestContext, Vec<String>) {
    let (shell, mut cx) = open_root(cx, "default");
    land(&shell, &mut cx, "/files", vec![image_row("a.jpg")], 1);
    let tx = backend_tx(&shell, &cx, 0);
    tx.try_send(fs_details("/files", "")).unwrap();
    cx.run_until_parked_with_frame();
    switch_view(&shell, &mut cx, View::Grid);
    cx.advance_clock(Duration::from_millis(150));
    cx.run_until_parked_with_frame();
    let _ = sent();

    // Navigate /files -> /next without a loading hold; batch FolderListed(older), Rows, and newer fsinfo before first frame.
    nav(&shell, &mut cx, 0, "/next");
    let (listed, rows_event) = shell.read_with(&cx, |shell, _| {
        let pane = &shell.panes[0].as_ref().unwrap().pane;
        let listed = BackendEvent::test_listed(
            Reply::Listed {
                path: "/next".into(),
                total: 1,
            },
            FolderFacts {
                class: Some(listed_class.into()),
                ..Default::default()
            },
            pane,
        );
        let rows_event = BackendEvent::test_answer(
            Reply::Rows {
                start: 0,
                rows: vec![image_row("b.jpg")],
                listing: 2,
            },
            pane,
        );
        (listed, rows_event)
    });
    tx.try_send(listed).unwrap();
    tx.try_send(rows_event).unwrap();
    tx.try_send(fs_details("/next", fsinfo_class)).unwrap();
    cx.run_until_parked();

    cx.run_until_parked_with_frame();
    cx.advance_clock(Duration::from_millis(150));
    cx.run_until_parked_with_frame();

    assert_eq!(shell.read_with(&cx, |shell, _| shell.view), View::Grid);
    assert_eq!(
        shell.read_with(&cx, |shell, _| shell.panes[0]
            .as_ref()
            .unwrap()
            .path
            .clone()),
        "/next"
    );
    let lines = sent();
    (shell, cx, lines)
}

#[gpui::test]
fn grid_newer_network_fsinfo_beats_older_local_listed_class_before_first_frame(
    cx: &mut TestAppContext,
) {
    let (shell, cx, lines) = navigate_grid_with_conflicting_classes(cx, "", "network");
    assert_eq!(
        count_cmd(&lines, "fsinfo"),
        1,
        "conflicting classes must not emit a duplicate fsinfo: {lines:?}"
    );
    assert_eq!(sizes_class(&shell, &cx), Some("network".into()));
    assert!(
        lines
            .iter()
            .any(|line| line.contains(r#""c":"thumb""#) && line.contains(r#""cacheOnly":true"#)),
        "newer network fsinfo must keep cacheOnly:true thumbnail asks: {lines:?}"
    );
    assert!(
        !lines
            .iter()
            .any(|line| line.contains(r#""c":"thumb""#) && line.contains(r#""cacheOnly":false"#)),
        "older local listed class must not trigger cacheOnly:false generation on network storage: {lines:?}"
    );
}

#[gpui::test]
fn grid_newer_local_fsinfo_beats_older_network_listed_class_before_first_frame(
    cx: &mut TestAppContext,
) {
    let (shell, cx, lines) = navigate_grid_with_conflicting_classes(cx, "network", "");
    assert_eq!(
        count_cmd(&lines, "fsinfo"),
        1,
        "conflicting classes must not emit a duplicate fsinfo: {lines:?}"
    );
    assert_eq!(sizes_class(&shell, &cx), Some(String::new()));
    assert!(
        lines
            .iter()
            .any(|line| line.contains(r#""c":"thumb""#) && line.contains(r#""cacheOnly":false"#)),
        "newer local fsinfo must keep cacheOnly:false thumbnail generation: {lines:?}"
    );
    assert!(
        !lines
            .iter()
            .any(|line| line.contains(r#""c":"thumb""#) && line.contains(r#""cacheOnly":true"#)),
        "older network listed class must not suppress local thumbnail generation: {lines:?}"
    );
}
