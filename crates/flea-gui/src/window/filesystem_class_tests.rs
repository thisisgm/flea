//! Regression checks for delayed first-listing class staging, Grid timer commits, and source-after-dest fsinfo.
use crate::{
    backend::{status::Filesystem, Event as BackendEvent},
    feedback::delay::SHOW_AFTER_MS,
    pane::swap::MIN_SHOW_MS,
    state::Shell,
    window::{
        dispatch::{
            test_shell::{land, open_root, row, sent},
            Order,
        },
        input::ActionEvent,
        startup::View,
    },
};
use flea::{
    jsondoc::Json,
    keys::Context as KeyContext,
    protocol::{Reply, RowFacts},
    ui_logic_settings_pages::palette::Eligibility,
};
use gpui::{
    Entity, FrameOutcome, FrameTerminal, PresentationTime, RequestFrameOptions, TestAppContext,
    VisualTestContext,
};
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

fn send_listing(
    shell: &Entity<Shell>,
    cx: &VisualTestContext,
    side: usize,
    path: &str,
    rows: Vec<RowFacts>,
    listing: usize,
) {
    let tx = backend_tx(shell, cx, side);
    let (listed, rows_event) = shell.read_with(cx, |shell, _| {
        let pane = &shell.panes[side].as_ref().unwrap().pane;
        let listed = BackendEvent::test_listed(
            Reply::Listed {
                path: path.into(),
                total: rows.len(),
            },
            Default::default(),
            pane,
        );
        let rows_event = BackendEvent::test_answer(
            Reply::Rows {
                start: 0,
                rows,
                listing,
            },
            pane,
        );
        (listed, rows_event)
    });
    tx.try_send(listed).unwrap();
    tx.try_send(rows_event).unwrap();
}

fn image_row(name: &str) -> RowFacts {
    let mut facts = row(name, false);
    facts.icon = "image-x-generic".into();
    facts
}

fn count_cmd(lines: &[String], cmd: &str) -> usize {
    let needle = format!(r#""c":"{cmd}""#);
    lines.iter().filter(|l| l.contains(&needle)).count()
}

fn thumb_usb_setting(shell: &Entity<Shell>, cx: &VisualTestContext) -> Option<bool> {
    shell.read_with(cx, |shell, _| {
        shell
            .launch
            .settings
            .data
            .get("preview")
            .and_then(|preview| preview.get("thumbUsb"))
            .and_then(Json::as_bool)
    })
}

fn ext_thumbs_eligible(shell: &Entity<Shell>, cx: &mut VisualTestContext, side: usize) -> bool {
    shell.update_in(cx, |shell, _, _| {
        let ctx = shell.listing_menu_context(side, &[0], 0, false);
        let mut elig = Eligibility::default();
        let _ = shell.sheet_menu_snapshot(side, &ctx, &[], &mut elig);
        elig.has(Eligibility::HAS_EXT_THUMBS)
    })
}

fn dispatch_ext_thumbs(shell: &Entity<Shell>, cx: &mut VisualTestContext, side: usize) -> bool {
    shell.update_in(cx, |shell, window, cx| {
        shell.focus_side = side;
        let action = Order::Action(ActionEvent::bare("extThumbs", KeyContext::Listing));
        shell.dispatch_claimed(action, window, cx)
    })
}

fn sizes_class(shell: &Entity<Shell>, cx: &VisualTestContext) -> Option<String> {
    shell.read_with(cx, |s, _| {
        s.panes[0]
            .as_ref()
            .unwrap()
            .sizes
            .class()
            .map(str::to_owned)
    })
}

fn enable_loading_minimum(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    cx.platform_window().enable_frame_feedback();
    shell.update_in(cx, |shell, window, cx| {
        cx.set_reduce_motion(true);
        shell.presentation.close();
        shell.follow_frame_feedback(window, cx);
        assert!(shell.presentation.observer.is_some());
    });
}

fn submit_and_present(cx: &mut VisualTestContext) {
    let before = cx.update(|window, _| window.presented_frames().unwrap().committed);
    cx.platform_window()
        .simulate_frame_request(RequestFrameOptions {
            require_presentation: true,
            ..Default::default()
        });
    cx.run_until_parked();
    let id = cx.update(|window, _| window.presented_frames().unwrap().committed);
    assert!(id > before, "frame submission must issue a receipt");
    cx.platform_window().simulate_frame_terminal(FrameTerminal {
        frame_id: id,
        outcome: FrameOutcome::Presented(PresentationTime {
            timestamp: None,
            clock_id: None,
        }),
    });
    cx.run_until_parked();
}

fn show_loading_mark(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    cx.advance_clock(Duration::from_millis(SHOW_AFTER_MS));
    cx.run_until_parked_with_frame();
    submit_and_present(cx);
    shell.read_with(cx, |shell, _| {
        let pane = &shell.panes[0].as_ref().unwrap().pane;
        assert!(
            pane.busy(),
            "pane must remain busy while loading mark shows"
        );
        assert!(shell.mark_drawn(0), "loading mark must be drawn");
        assert!(pane.swap.mark_since.is_some(), "loading minimum must start");
    });
}

#[gpui::test]
fn delayed_first_listing_local_inside_loading_minimum_runs_dirsize(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root(cx, "default");
    enable_loading_minimum(&shell, &mut cx);
    let _ = sent();
    shell.update(&mut cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        shell.surfaces[0]
            .filesystem
            .ask_for_listing(&host.pane, host.backend.as_ref().unwrap());
    });
    show_loading_mark(&shell, &mut cx);

    let tx = backend_tx(&shell, &cx, 0);
    send_listing(&shell, &cx, 0, "/files", vec![row("sub", true)], 1);
    tx.try_send(fs_details("/files", "")).unwrap();
    cx.advance_clock(Duration::from_millis(10));
    cx.run_until_parked_with_frame();
    assert!(
        shell.read_with(&cx, |s, _| s.panes[0].as_ref().unwrap().pane.busy()),
        "listing must stay held inside the 100 ms loading minimum"
    );

    cx.advance_clock(Duration::from_millis(MIN_SHOW_MS));
    cx.run_until_parked_with_frame();
    cx.advance_clock(Duration::from_millis(120));
    cx.run_until_parked_with_frame();

    let lines = sent();
    assert_eq!(count_cmd(&lines, "fsinfo"), 1, "delayed first local fsinfo");
    assert_eq!(
        count_cmd(&lines, "dirsize"),
        1,
        "delayed first local dirsize"
    );
    assert_eq!(sizes_class(&shell, &cx), Some(String::new()));
}

#[gpui::test]
fn delayed_first_listing_usb_keeps_ext_thumbs_and_reload_guard(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root(cx, "default");
    enable_loading_minimum(&shell, &mut cx);
    let _ = sent();
    shell.update(&mut cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        shell.surfaces[0]
            .filesystem
            .ask_for_listing(&host.pane, host.backend.as_ref().unwrap());
    });
    show_loading_mark(&shell, &mut cx);

    let tx = backend_tx(&shell, &cx, 0);
    send_listing(&shell, &cx, 0, "/files", vec![image_row("pic.jpg")], 1);
    tx.try_send(fs_details("/files", "usb")).unwrap();
    cx.advance_clock(Duration::from_millis(10));
    cx.run_until_parked_with_frame();
    assert!(shell.read_with(&cx, |s, _| s.panes[0].as_ref().unwrap().pane.busy()));

    cx.advance_clock(Duration::from_millis(MIN_SHOW_MS));
    cx.run_until_parked_with_frame();
    assert_eq!(count_cmd(&sent(), "fsinfo"), 1, "delayed first USB fsinfo");
    assert_eq!(sizes_class(&shell, &cx), Some("usb".into()));
    assert!(
        ext_thumbs_eligible(&shell, &mut cx, 0),
        "USB extThumbs offered"
    );

    // A stale pre-reload reply arriving before the reload's listing must preserve the USB class.
    nav(&shell, &mut cx, 0, "/files");
    tx.try_send(fs_details("/files", "")).unwrap();
    cx.run_until_parked();
    send_listing(&shell, &cx, 0, "/files", vec![row("sub", true)], 2);
    cx.run_until_parked_with_frame();
    cx.advance_clock(Duration::from_millis(120));
    cx.run_until_parked_with_frame();
    assert_eq!(
        sizes_class(&shell, &cx),
        Some("usb".into()),
        "same-path busy reload must preserve existing USB class"
    );
    assert!(
        ext_thumbs_eligible(&shell, &mut cx, 0),
        "preserved USB class must keep extThumbs eligible after busy local reload"
    );
    assert!(
        dispatch_ext_thumbs(&shell, &mut cx, 0),
        "USB extThumbs works"
    );
    assert_eq!(thumb_usb_setting(&shell, &cx), Some(false));
}

#[gpui::test]
fn grid_timer_commit_syncs_usb_and_local_class_without_leaving_grid(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root(cx, "default");
    enable_loading_minimum(&shell, &mut cx);
    land(&shell, &mut cx, "/files", vec![image_row("a.jpg")], 1);
    let tx = backend_tx(&shell, &cx, 0);
    tx.try_send(fs_details("/files", "usb")).unwrap();
    cx.run_until_parked_with_frame();
    switch_view(&shell, &mut cx, View::Grid);
    assert!(ext_thumbs_eligible(&shell, &mut cx, 0), "seed USB in Grid");
    assert_eq!(thumb_usb_setting(&shell, &cx), None);
    let _ = sent();

    // 1. USB -> local in Grid with loading-mark timer commit.
    nav(&shell, &mut cx, 0, "/local");
    show_loading_mark(&shell, &mut cx);
    send_listing(&shell, &cx, 0, "/local", vec![image_row("b.jpg")], 2);
    tx.try_send(fs_details("/local", "")).unwrap();
    cx.advance_clock(Duration::from_millis(10));
    cx.run_until_parked_with_frame();
    assert!(shell.read_with(&cx, |s, _| s.panes[0].as_ref().unwrap().pane.busy()));

    cx.advance_clock(Duration::from_millis(MIN_SHOW_MS));
    cx.run_until_parked_with_frame();
    assert_eq!(shell.read_with(&cx, |s, _| s.view), View::Grid);
    assert_eq!(
        shell.read_with(&cx, |s, _| s.panes[0].as_ref().unwrap().path.clone()),
        "/local"
    );
    assert_eq!(count_cmd(&sent(), "fsinfo"), 1, "Grid USB->local fsinfo");
    assert_eq!(sizes_class(&shell, &cx), Some(String::new()));
    assert!(
        !ext_thumbs_eligible(&shell, &mut cx, 0),
        "USB action must clear on local folder while still in Grid"
    );
    assert!(
        !dispatch_ext_thumbs(&shell, &mut cx, 0),
        "extThumbs must be refused on local folder while still in Grid"
    );
    assert_eq!(
        thumb_usb_setting(&shell, &cx),
        None,
        "thumbUsb must stay unchanged on local folder in Grid"
    );

    // 2. local -> USB in Grid with loading-mark timer commit.
    nav(&shell, &mut cx, 0, "/usb");
    show_loading_mark(&shell, &mut cx);
    send_listing(&shell, &cx, 0, "/usb", vec![image_row("c.jpg")], 3);
    tx.try_send(fs_details("/usb", "usb")).unwrap();
    cx.advance_clock(Duration::from_millis(10));
    cx.run_until_parked_with_frame();
    assert!(shell.read_with(&cx, |s, _| s.panes[0].as_ref().unwrap().pane.busy()));

    cx.advance_clock(Duration::from_millis(MIN_SHOW_MS));
    cx.run_until_parked_with_frame();
    assert_eq!(shell.read_with(&cx, |s, _| s.view), View::Grid);
    assert_eq!(
        shell.read_with(&cx, |s, _| s.panes[0].as_ref().unwrap().path.clone()),
        "/usb"
    );
    assert_eq!(count_cmd(&sent(), "fsinfo"), 1, "Grid local->USB fsinfo");
    assert_eq!(sizes_class(&shell, &cx), Some("usb".into()));
    assert!(
        ext_thumbs_eligible(&shell, &mut cx, 0),
        "USB action must appear on USB folder while still in Grid"
    );
    assert!(
        dispatch_ext_thumbs(&shell, &mut cx, 0),
        "extThumbs must toggle thumbUsb while still in Grid"
    );
    assert_eq!(thumb_usb_setting(&shell, &cx), Some(false));
}

#[gpui::test]
fn grid_dest_fsinfo_then_source_fsinfo_before_commit_keeps_dest_class(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root(cx, "default");
    land(&shell, &mut cx, "/files", vec![image_row("a.jpg")], 1);
    let tx = backend_tx(&shell, &cx, 0);
    tx.try_send(fs_details("/files", "usb")).unwrap();
    cx.run_until_parked_with_frame();
    switch_view(&shell, &mut cx, View::Grid);
    cx.advance_clock(Duration::from_millis(120));
    cx.run_until_parked_with_frame();
    let _ = sent();

    // Navigate /files -> /local; deliver destination fsinfo first, then displayed source fsinfo.
    nav(&shell, &mut cx, 0, "/local");
    tx.try_send(fs_details("/local", "")).unwrap();
    tx.try_send(fs_details("/files", "usb")).unwrap();
    cx.run_until_parked();

    send_listing(&shell, &cx, 0, "/local", vec![image_row("b.jpg")], 2);
    cx.run_until_parked_with_frame();
    cx.advance_clock(Duration::from_millis(150));
    cx.run_until_parked_with_frame();

    let lines = sent();
    assert_eq!(
        count_cmd(&lines, "fsinfo"),
        1,
        "source fsinfo after dest fsinfo must not trigger a second picture fsinfo: {lines:?}"
    );
    assert!(
        lines
            .iter()
            .any(|line| line.contains(r#""c":"thumb""#) && line.contains(r#""cacheOnly":false"#)),
        "Grid pictures must keep destination local class (cacheOnly:false): {lines:?}"
    );
}

#[path = "filesystem_reload_class_tests.rs"]
mod reload_tests;
