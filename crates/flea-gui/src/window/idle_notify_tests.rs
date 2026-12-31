//! Regression checks for idle Shell frame stability and single-fsinfo class retention.
use crate::{
    backend::{status::Filesystem, Event as BackendEvent},
    g2::trash_browser::monitor::Heard,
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
    keys::Context as KeyContext,
    protocol::{Reply, RowFacts},
    ui_logic_rail_places::{
        order::{Heading, RailSection},
        rail::{Group, Kind, RailEntry},
    },
    ui_logic_settings_pages::palette::Eligibility,
};
use gpui::{px, size, Entity, TestAppContext, VisualTestContext};
use std::{cell::Cell, rc::Rc, time::Duration};

fn count_shell_notifies(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
) -> (Rc<Cell<usize>>, gpui::Subscription) {
    let count = Rc::new(Cell::new(0));
    let observed = Rc::clone(&count);
    let sub = cx.update(|_, app| app.observe(shell, move |_, _| observed.set(observed.get() + 1)));
    (count, sub)
}

fn frame_id(cx: &mut VisualTestContext) -> u64 {
    cx.update(|window, _| window.rendered_frame_id())
}

fn assert_idle(notifies: &Cell<usize>, before: u64, cx: &mut VisualTestContext, label: &str) {
    assert_eq!(notifies.get(), 0, "{label}: Shell notified");
    assert_eq!(frame_id(cx), before, "{label}: rendered_frame_id advanced");
}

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

fn count_cmd(lines: &[String], cmd: &str) -> usize {
    let needle = format!(r#""c":"{cmd}""#);
    lines.iter().filter(|l| l.contains(&needle)).count()
}

fn assert_ext_thumbs_live(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    side: usize,
    expected: &str,
) {
    shell.update_in(cx, |shell, window, cx| {
        let class = shell.panes[side].as_ref().unwrap().sizes.class();
        assert_eq!(class, Some(expected), "pane {side} class");
        let ctx = shell.listing_menu_context(side, &[0], 0, false);
        let mut elig = Eligibility::default();
        let _ = shell.sheet_menu_snapshot(side, &ctx, &[], &mut elig);
        assert!(elig.has(Eligibility::HAS_EXT_THUMBS), "sheet extThumbs");
        shell.focus_side = side;
        let action = Order::Action(ActionEvent::bare("extThumbs", KeyContext::Listing));
        assert!(shell.dispatch_claimed(action, window, cx), "extThumbs");
    });
}

#[gpui::test]
fn noop_plugin_host_notify_does_not_dirty_idle_shell(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root(cx, "default");
    land(&shell, &mut cx, "/files", vec![row("audit.txt", false)], 1);
    shell.update_in(&mut cx, |shell, window, cx| {
        shell.follow_plugins(window, cx);
    });
    cx.run_until_parked_with_frame();

    let (notifies, _sub) = count_shell_notifies(&shell, &mut cx);
    let before = frame_id(&mut cx);
    let host = shell.read_with(&cx, |shell, _| shell.plugins.host.clone().unwrap());
    host.update(&mut cx, |_, cx| cx.notify());
    cx.run_until_parked_with_frame();
    assert_idle(&notifies, before, &mut cx, "unchanged plugins host");
}

#[gpui::test]
fn noop_trash_zero_count_does_not_dirty_closed_shell(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root(cx, "default");
    land(&shell, &mut cx, "/files", vec![row("audit.txt", false)], 1);
    cx.run_until_parked_with_frame();

    let (notifies, _sub) = count_shell_notifies(&shell, &mut cx);
    let before = frame_id(&mut cx);
    let pane = shell.read_with(&cx, |shell, _| shell.trash.as_ref().unwrap().pane.clone());
    pane.update(&mut cx, |pane, cx| pane.heard(Heard::Count(0), cx));
    cx.run_until_parked_with_frame();
    assert_idle(&notifies, before, &mut cx, "closed Trash Count(0)");

    pane.update(&mut cx, |pane, cx| pane.heard(Heard::Count(3), cx));
    cx.run_until_parked_with_frame();
    assert_eq!(shell.read_with(&cx, |shell, _| shell.trash_count()), 3);
    assert_ne!(frame_id(&mut cx), before, "non-zero Trash count must draw");
}

#[gpui::test]
fn formats_and_empty_clip_replies_do_not_dirty_idle_shell(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root(cx, "default");
    land(&shell, &mut cx, "/files", vec![row("audit.txt", false)], 1);
    cx.run_until_parked_with_frame();

    let send = backend_tx(&shell, &cx, 0);
    let (notifies, _sub) = count_shell_notifies(&shell, &mut cx);
    let before = frame_id(&mut cx);
    send.try_send(BackendEvent::Producer(
        r#"{"t":"formats","archive":["zip","tar"],"extract":{"archive":true,"sevenZip":true,"zip":true}}"#
            .into(),
    ))
    .unwrap();
    cx.run_until_parked_with_frame();
    assert_idle(&notifies, before, &mut cx, "menu-closed formats");

    send.try_send(BackendEvent::Producer(
        r#"{"t":"clip","op":"changed","clip":"none","paths":[],"token":"","error":""}"#.into(),
    ))
    .unwrap();
    cx.run_until_parked_with_frame();
    assert_idle(&notifies, before, &mut cx, "empty clip");
}

#[gpui::test]
fn hidden_overlay_rail_updates_do_not_dirty_idle_shell(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root(cx, "default");
    land(&shell, &mut cx, "/files", vec![row("audit.txt", false)], 1);
    cx.simulate_resize(size(px(360.), px(720.)));
    cx.run_until_parked_with_frame();
    cx.run_until_parked_with_frame();

    let (devices, places, shown) = shell.read_with(&cx, |shell, cx| {
        let join = shell.rail.as_ref().unwrap();
        (
            join.devices.clone(),
            join.places.clone(),
            join.host.read(cx).rail.shown(),
        )
    });
    assert!(!shown, "narrow window places rail in closed Overlay mode");

    let (notifies, _sub) = count_shell_notifies(&shell, &mut cx);
    let before = frame_id(&mut cx);
    devices.update(&mut cx, |_, cx| cx.notify());
    places.update(&mut cx, |producer, cx| {
        producer.set_tail(
            vec![RailSection {
                heading: Heading::Key("settings.places.devices"),
                rows: vec![RailEntry {
                    group: Group::Device,
                    kind: Kind::Disk,
                    label: "System".into(),
                    path: "/".into(),
                    device: "/dev/sda1".into(),
                    mounted: Some(true),
                    ..RailEntry::default()
                }],
            }],
            cx,
        );
    });
    cx.run_until_parked_with_frame();
    assert_idle(&notifies, before, &mut cx, "hidden overlay rail");
}

#[gpui::test]
fn batched_fsinfo_preserves_local_walk_and_external_thumbs_with_one_request(
    cx: &mut TestAppContext,
) {
    let (shell, mut cx) = open_root(cx, "default");
    land(&shell, &mut cx, "/files", vec![row("audit.txt", false)], 1);
    cx.run_until_parked_with_frame();
    let _ = sent();

    nav(&shell, &mut cx, 0, "/next");
    let tx = backend_tx(&shell, &cx, 0);
    send_listing(&shell, &cx, 0, "/next", vec![row("sub", true)], 2);
    tx.try_send(fs_details("/next", "")).unwrap();
    tx.try_send(fs_details("/old", "network")).unwrap();
    cx.run_until_parked_with_frame();
    cx.advance_clock(Duration::from_millis(120));
    cx.run_until_parked_with_frame();

    let lines = sent();
    assert_eq!(count_cmd(&lines, "fsinfo"), 1, "batched local fsinfo");
    assert_eq!(count_cmd(&lines, "dirsize"), 1, "batched local dirsize");
    let class = shell.read_with(&cx, |s, _| {
        s.panes[0]
            .as_ref()
            .unwrap()
            .sizes
            .class()
            .map(str::to_owned)
    });
    assert_eq!(class, Some(String::new()), "stale /old class rejected");

    nav(&shell, &mut cx, 0, "/usb");
    send_listing(&shell, &cx, 0, "/usb", vec![row("photo.jpg", false)], 3);
    tx.try_send(fs_details("/usb", "usb")).unwrap();
    cx.run_until_parked_with_frame();
    assert_eq!(count_cmd(&sent(), "fsinfo"), 1, "batched USB fsinfo");
    assert_ext_thumbs_live(&shell, &mut cx, 0, "usb");
}

#[gpui::test]
fn busy_swap_grid_to_list_and_restored_split_keep_filesystem_class(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root(cx, "default");
    land(&shell, &mut cx, "/files", vec![row("audit.txt", false)], 1);
    cx.run_until_parked_with_frame();
    let _ = sent();

    // 1. Busy swap: FilesystemDetails arrives before listed+rows.
    nav(&shell, &mut cx, 0, "/busy-local");
    let tx0 = backend_tx(&shell, &cx, 0);
    tx0.try_send(fs_details("/busy-local", "")).unwrap();
    cx.run_until_parked();
    send_listing(&shell, &cx, 0, "/busy-local", vec![row("folder", true)], 2);
    cx.run_until_parked_with_frame();
    cx.advance_clock(Duration::from_millis(120));
    cx.run_until_parked_with_frame();
    let lines = sent();
    assert_eq!(count_cmd(&lines, "fsinfo"), 1, "busy swap fsinfo");
    assert_eq!(count_cmd(&lines, "dirsize"), 1, "busy swap dirsize");

    // 2. Grid -> List transition with external network class delivered during busy swap.
    switch_view(&shell, &mut cx, View::Grid);
    let _ = sent();
    nav(&shell, &mut cx, 0, "/net-grid");
    tx0.try_send(fs_details("/net-grid", "network")).unwrap();
    cx.run_until_parked();
    send_listing(&shell, &cx, 0, "/net-grid", vec![row("clip.mp4", false)], 3);
    cx.run_until_parked_with_frame();
    switch_view(&shell, &mut cx, View::List);
    assert_eq!(count_cmd(&sent(), "fsinfo"), 1, "Grid -> List fsinfo");
    assert_ext_thumbs_live(&shell, &mut cx, 0, "network");

    // 3. Restored split pane: side 1 receives early fsinfo while hidden in List, then restores Dual.
    switch_view(&shell, &mut cx, View::Dual);
    send_listing(&shell, &cx, 1, "/files", vec![row("seed.txt", false)], 1);
    cx.run_until_parked_with_frame();
    switch_view(&shell, &mut cx, View::List);
    let _ = sent();

    nav(&shell, &mut cx, 1, "/split-local");
    let tx1 = backend_tx(&shell, &cx, 1);
    tx1.try_send(fs_details("/split-local", "")).unwrap();
    cx.run_until_parked();
    send_listing(&shell, &cx, 1, "/split-local", vec![row("sub2", true)], 2);
    cx.run_until_parked_with_frame();
    switch_view(&shell, &mut cx, View::Dual);
    cx.advance_clock(Duration::from_millis(120));
    cx.run_until_parked_with_frame();
    let split = sent();
    assert_eq!(count_cmd(&split, "fsinfo"), 1, "restored split fsinfo");
    assert_eq!(count_cmd(&split, "dirsize"), 1, "restored split dirsize");
}
