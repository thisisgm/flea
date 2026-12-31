//! Regression checks for same-path busy reload storage-class transitions and stale reply rejection.
use super::*;

#[gpui::test]
fn same_path_busy_reload_publishes_own_class_at_commit_and_rejects_stale_replies(
    cx: &mut TestAppContext,
) {
    let (shell, mut cx) = open_root(cx, "default");
    enable_loading_minimum(&shell, &mut cx);
    land(&shell, &mut cx, "/files", vec![image_row("pic.jpg")], 1);
    let tx = backend_tx(&shell, &cx, 0);
    tx.try_send(fs_details("/files", "usb")).unwrap();
    cx.run_until_parked_with_frame();
    assert_eq!(sizes_class(&shell, &cx), Some("usb".into()));
    assert!(
        ext_thumbs_eligible(&shell, &mut cx, 0),
        "seed /files as USB"
    );
    let _ = sent();

    // 1. Wrong-path and superseded-request fsinfo during a busy reload must not corrupt class.
    nav(&shell, &mut cx, 0, "/files");
    show_loading_mark(&shell, &mut cx);
    send_listing(&shell, &cx, 0, "/files", vec![row("sub", true)], 2);
    tx.try_send(fs_details("/files", "")).unwrap();
    tx.try_send(fs_details("/other", "network")).unwrap();
    cx.advance_clock(Duration::from_millis(10));
    cx.run_until_parked_with_frame();
    assert!(shell.read_with(&cx, |s, _| s.panes[0].as_ref().unwrap().pane.busy()));
    assert_eq!(
        sizes_class(&shell, &cx),
        Some("usb".into()),
        "pre-commit displayed USB class must stay intact while reload is busy"
    );

    // Supersede reload #2 before commit (via /other -> /files); the newer reload has no fsinfo yet.
    for path in ["/other", "/files"] {
        shell.update_in(&mut cx, |shell, window, cx| {
            assert!(shell.navigate(
                0,
                path.into(),
                None,
                crate::pane::swap::Options {
                    supersede: true,
                    ..Default::default()
                },
                window,
                cx,
            ));
        });
    }
    send_listing(&shell, &cx, 0, "/files", vec![row("sub", true)], 3);
    cx.advance_clock(Duration::from_millis(MIN_SHOW_MS));
    cx.run_until_parked_with_frame();
    assert_eq!(
        sizes_class(&shell, &cx),
        Some("usb".into()),
        "superseded reload's staged class must not apply to the newer reload"
    );
    let _ = sent();

    // 2. A busy same-path reload whose own fsinfo reports USB -> local keeps USB while busy,
    // then publishes local cleanly at commit and runs local dirsize without extra fsinfo.
    nav(&shell, &mut cx, 0, "/files");
    show_loading_mark(&shell, &mut cx);
    send_listing(&shell, &cx, 0, "/files", vec![row("sub", true)], 4);
    tx.try_send(fs_details("/files", "")).unwrap();
    cx.advance_clock(Duration::from_millis(10));
    cx.run_until_parked_with_frame();
    assert!(
        shell.read_with(&cx, |s, _| s.panes[0].as_ref().unwrap().pane.busy()),
        "reload must stay held inside the 100 ms loading minimum"
    );
    assert_eq!(
        sizes_class(&shell, &cx),
        Some("usb".into()),
        "displayed class stays USB until commit"
    );
    assert!(
        ext_thumbs_eligible(&shell, &mut cx, 0),
        "USB extThumbs stays eligible while busy pre-commit"
    );

    cx.advance_clock(Duration::from_millis(MIN_SHOW_MS));
    cx.run_until_parked_with_frame();
    cx.advance_clock(Duration::from_millis(120));
    cx.run_until_parked_with_frame();

    let lines = sent();
    assert_eq!(
        count_cmd(&lines, "fsinfo"),
        1,
        "same-path reload must not emit duplicate fsinfo: {lines:?}"
    );
    assert_eq!(
        count_cmd(&lines, "dirsize"),
        1,
        "same-path USB -> local reload must walk local folder sizes after commit: {lines:?}"
    );
    assert_eq!(
        sizes_class(&shell, &cx),
        Some(String::new()),
        "same-path busy reload must publish its new local class at commit"
    );
    assert!(
        !ext_thumbs_eligible(&shell, &mut cx, 0),
        "USB extThumbs must clear after same-path reload commits local class"
    );
}

#[gpui::test]
fn same_path_reload_onto_local_uses_local_grid_thumbs_and_keeps_live_slow_updates(
    cx: &mut TestAppContext,
) {
    let (shell, mut cx) = open_root(cx, "default");
    enable_loading_minimum(&shell, &mut cx);
    let rows = || vec![row("sub", true), image_row("pic.jpg")];
    land(&shell, &mut cx, "/files", rows(), 1);
    let tx = backend_tx(&shell, &cx, 0);
    tx.try_send(fs_details("/files", "network")).unwrap();
    cx.run_until_parked_with_frame();
    assert_eq!(sizes_class(&shell, &cx), Some("network".into()));
    let _ = sent();

    // 1. Same-path reload from network onto local storage with one local fs_details("/files", "")
    // (no obsolete network completion on the wire): commits local, runs local dirsize, and emits 1 fsinfo.
    nav(&shell, &mut cx, 0, "/files");
    show_loading_mark(&shell, &mut cx);
    send_listing(&shell, &cx, 0, "/files", rows(), 2);
    tx.try_send(fs_details("/files", "")).unwrap();
    cx.advance_clock(Duration::from_millis(10));
    cx.run_until_parked_with_frame();
    assert!(shell.read_with(&cx, |s, _| s.panes[0].as_ref().unwrap().pane.busy()));
    assert_eq!(
        sizes_class(&shell, &cx),
        Some("network".into()),
        "displayed class stays network until commit"
    );

    cx.advance_clock(Duration::from_millis(MIN_SHOW_MS));
    cx.run_until_parked_with_frame();
    cx.advance_clock(Duration::from_millis(120));
    cx.run_until_parked_with_frame();

    let lines = sent();
    assert_eq!(
        count_cmd(&lines, "fsinfo"),
        1,
        "network -> local same-path reload must emit exactly one fsinfo: {lines:?}"
    );
    assert_eq!(
        count_cmd(&lines, "dirsize"),
        1,
        "network -> local same-path reload must walk local folder sizes once: {lines:?}"
    );
    assert_eq!(sizes_class(&shell, &cx), Some(String::new()));
    assert!(
        lines
            .iter()
            .any(|l| l.contains(r#""c":"thumb""#) && l.contains(r#""cacheOnly":false"#)),
        "local reload must ask thumbnails with cacheOnly:false: {lines:?}"
    );
    assert!(
        !lines
            .iter()
            .any(|l| l.contains(r#""c":"thumb""#) && l.contains(r#""cacheOnly":true"#)),
        "local reload must not ask cacheOnly:true thumbnails: {lines:?}"
    );

    // 2. Switch to Grid and reload onto a still-current slow mount: Grid uses cacheOnly:true,
    // and a genuine subsequent slow-mount update continues to update facts and tagable cleanly.
    switch_view(&shell, &mut cx, View::Grid);
    cx.advance_clock(Duration::from_millis(150));
    cx.run_until_parked_with_frame();
    let _ = sent();
    nav(&shell, &mut cx, 0, "/files");
    show_loading_mark(&shell, &mut cx);
    send_listing(&shell, &cx, 0, "/files", vec![image_row("pic.jpg")], 3);
    tx.try_send(fs_details("/files", "network")).unwrap();
    cx.advance_clock(Duration::from_millis(MIN_SHOW_MS));
    cx.run_until_parked_with_frame();
    cx.advance_clock(Duration::from_millis(150));
    cx.run_until_parked_with_frame();
    let net_lines = sent();
    assert_eq!(count_cmd(&net_lines, "fsinfo"), 1);
    assert_eq!(sizes_class(&shell, &cx), Some("network".into()));
    assert!(
        net_lines
            .iter()
            .any(|l| l.contains(r#""c":"thumb""#) && l.contains(r#""cacheOnly":true"#)),
        "Grid on still-current network mount must use cacheOnly:true: {net_lines:?}"
    );

    tx.try_send(BackendEvent::FilesystemDetails {
        facts: Filesystem {
            path: "/files".into(),
            name: "cifs".into(),
            free: Some(555_000),
            class: "network".into(),
            tagable: Some(false),
        },
        class: "network".into(),
    })
    .unwrap();
    cx.run_until_parked_with_frame();
    assert_eq!(sizes_class(&shell, &cx), Some("network".into()));
    shell.read_with(&cx, |shell, _| {
        let fs = &shell.surfaces[0].filesystem;
        assert_eq!(fs.facts.as_ref().and_then(|f| f.free), Some(555_000));
        assert!(
            !fs.can_tag(),
            "genuine slow-mount tag refusal must still land"
        );
    });

    // 3. Reloading directly in Grid back onto local storage switches Grid's first thumb ask to cacheOnly:false.
    let _ = sent();
    nav(&shell, &mut cx, 0, "/files");
    show_loading_mark(&shell, &mut cx);
    send_listing(&shell, &cx, 0, "/files", vec![image_row("pic.jpg")], 4);
    tx.try_send(fs_details("/files", "")).unwrap();
    cx.advance_clock(Duration::from_millis(MIN_SHOW_MS));
    cx.run_until_parked_with_frame();
    cx.advance_clock(Duration::from_millis(150));
    cx.run_until_parked_with_frame();
    let local_grid = sent();
    assert_eq!(count_cmd(&local_grid, "fsinfo"), 1);
    assert_eq!(sizes_class(&shell, &cx), Some(String::new()));
    assert!(
        local_grid
            .iter()
            .any(|l| l.contains(r#""c":"thumb""#) && l.contains(r#""cacheOnly":false"#)),
        "Grid same-path reload onto local must use cacheOnly:false: {local_grid:?}"
    );
    assert!(
        !local_grid
            .iter()
            .any(|l| l.contains(r#""c":"thumb""#) && l.contains(r#""cacheOnly":true"#)),
        "Grid same-path reload onto local must not send cacheOnly:true: {local_grid:?}"
    );
}
