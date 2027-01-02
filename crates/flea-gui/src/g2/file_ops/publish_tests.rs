//! A card frame the shell does not own leaves its cached view alone, and the user's own fold lands in one frame.
use super::atomic_tests::{advance, drawn, finish, open_with, start};
use crate::{
    backend::{Backend, Event},
    list::columns::Column,
    state::Shell,
    window::root::Root,
};
use flea::jsondoc::{parse, Json};
use gpui::{
    point, px, size, AppContext, Modifiers, Pixels, Point, TestAppContext, VisualTestContext,
    WindowHandle,
};

fn live_line(cx: &mut TestAppContext, handle: WindowHandle<Root>, line: &str) {
    handle
        .update(cx, |root, window, cx| {
            root.shell.update(cx, |shell, cx| {
                shell.receive(0, Event::Operations(line.into()), window, cx);
            });
        })
        .unwrap();
}

fn fold(cx: &mut TestAppContext, handle: WindowHandle<Root>) {
    handle
        .update(cx, |root, _, cx| {
            let view = gpui::Entity::read(&root.shell, cx)
                .operation_view(0)
                .unwrap();
            view.update(cx, |overlay, cx| overlay.fold_jobs(cx));
        })
        .unwrap();
}

// A test window has no frame loop, so each spiral frame is delivered by hand and then drawn.
fn spiral_frame(cx: &mut TestAppContext, handle: WindowHandle<Root>) {
    let delivered = cx
        .update_window(handle.into(), |_, window, cx| {
            window.run_next_frame_callbacks(cx)
        })
        .unwrap();
    assert!(delivered > 0, "a running spiral asks for its next frame");
    assert!(drawn(cx, handle));
}

#[gpui::test]
fn u13_fix2_a_live_spiral_never_renders_the_shell(cx: &mut TestAppContext) {
    let (backend, _received) = Backend::test_operation_channel();
    let handle = open_with(cx, backend);
    live_line(
        cx,
        handle,
        r#"{"t":"transferstarted","id":13,"n":1,"moving":false}"#,
    );
    live_line(
        cx,
        handle,
        r#"{"t":"job","job":{"id":13,"kind":"copy","head":"Copying a.bin","state":"running","done":0,"total":1}}"#,
    );
    advance(cx, handle, 150);
    assert!(drawn(cx, handle), "the Jobs card is open on a running job");
    for _ in 0..4 {
        spiral_frame(cx, handle);
    }
    // Both ready surfaces are mounted, so real cached Shell layout must advance these existing counters.
    let list = handle
        .update(cx, |root, _, cx| {
            let shell = gpui::Entity::read(&root.shell, cx);
            let host = shell.panes[0].as_ref().unwrap();
            assert!(host.drawn_list);
            assert_eq!(host.drawn_view, Some(crate::window::startup::View::List));
            host.list.clone()
        })
        .unwrap();
    let frames = || {
        let list = list.borrow();
        (list.header.drawn.frames, list.drawn.frames)
    };
    let settled = frames();
    assert!(
        settled.0 > 0 && settled.1 > 0,
        "actual header and List have both been mounted"
    );
    for _ in 0..40 {
        advance(cx, handle, 8);
        spiral_frame(cx, handle);
    }
    assert_eq!(
        frames(),
        settled,
        "40 spiral frames with no status change leave the shell unrendered"
    );
    live_line(
        cx,
        handle,
        r#"{"t":"job","job":{"id":13,"kind":"copy","head":"Copied a.bin","state":"done","done":1,"total":1}}"#,
    );
    live_line(
        cx,
        handle,
        r#"{"t":"transferdone","id":13,"ok":1,"failed":0}"#,
    );
    advance(cx, handle, 100);
    drawn(cx, handle);
    assert!(
        frames().0 > settled.0 && frames().1 > settled.1,
        "a real status change still renders the shell"
    );
}

#[gpui::test]
fn u13_fix2_unfolding_a_running_card_lands_in_one_frame(cx: &mut TestAppContext) {
    let (backend, _received) = Backend::test_operation_channel();
    let handle = open_with(cx, backend);
    start(cx, handle);
    advance(cx, handle, 150);
    assert!(drawn(cx, handle));
    advance(cx, handle, 250);
    fold(cx, handle);
    assert!(!drawn(cx, handle), "the fold leaves in one frame");
    advance(cx, handle, 400);
    fold(cx, handle);
    assert!(
        drawn(cx, handle),
        "the unfold draws in one frame, with no 150 ms hold"
    );
}

#[gpui::test]
fn u13_fix2_a_fold_within_the_minimum_leaves_at_once(cx: &mut TestAppContext) {
    let (backend, _received) = Backend::test_operation_channel();
    let handle = open_with(cx, backend);
    start(cx, handle);
    advance(cx, handle, 150);
    assert!(drawn(cx, handle));
    advance(cx, handle, 10);
    fold(cx, handle);
    assert!(
        !drawn(cx, handle),
        "10 ms after the first draw is inside the minimum, but the fold is the user's own"
    );
    fold(cx, handle);
    assert!(drawn(cx, handle), "the unfold returns in one frame too");
    advance(cx, handle, 20);
    finish(cx, handle);
    assert!(
        drawn(cx, handle),
        "a result still waits out its own minimum"
    );
}

#[gpui::test]
fn jobs_r5_spiral_frames_reuse_the_footer_summary(cx: &mut TestAppContext) {
    let (backend, _received) = Backend::test_operation_channel();
    let handle = open_with(cx, backend);
    live_line(
        cx,
        handle,
        r#"{"t":"job","job":{"id":13,"kind":"copy","head":"Copying a.bin","state":"running","done":0,"total":1}}"#,
    );
    advance(cx, handle, 150);
    assert!(drawn(cx, handle));
    let counters = handle
        .update(cx, |root, _, cx| {
            let shell = root.shell.read(cx);
            let overlay = shell.operation_view(0).expect("operation overlay");
            assert!(overlay.read(cx).pinned.is_none());
            let footer = shell.surfaces[0].footer.as_ref().expect("footer");
            footer.read(cx).message_line().read(cx).counters.clone()
        })
        .unwrap();
    spiral_frame(cx, handle);
    let settled = counters.jobs_rebuilds.get();
    assert!(settled > 0, "the jobs summary was built");
    for _ in 0..40 {
        advance(cx, handle, 8);
        spiral_frame(cx, handle);
    }
    assert_eq!(
        counters.jobs_rebuilds.get() - settled,
        0,
        "summary rebuilds across 40 spinner frames"
    );
}

fn click_jobs_footer(cx: &mut TestAppContext, handle: WindowHandle<Root>) {
    let at = VisualTestContext::from_window(handle.into(), cx)
        .debug_bounds("fb1-jobs")
        .expect("mounted footer Jobs control")
        .center();
    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    visual.simulate_click(at, Modifiers::none());
    visual.run_until_parked();
}

fn cursor_style(cx: &TestAppContext, handle: WindowHandle<Root>) -> Option<String> {
    let want = handle.window_id().as_u64();
    let doc = parse(&cx.read(|app| app.debug_state().to_string())).expect("debug_state JSON");
    let windows = doc
        .get("windows")
        .and_then(Json::as_array)
        .expect("windows");
    let window = windows
        .iter()
        .find(|w| w.get("id").and_then(Json::as_f64) == Some(want as f64))
        .expect("mounted window");
    match window.get("cursor_style").expect("cursor_style key") {
        Json::Str(name) => Some(name.clone()),
        Json::Null => None,
        other => panic!("unexpected cursor_style: {other:?}"),
    }
}

fn header_hot(cx: &mut TestAppContext, handle: WindowHandle<Root>) -> Option<Column> {
    handle
        .update(cx, |root, _, cx| {
            let pane = root.shell.read(cx).panes[0].as_ref().unwrap();
            pane.list.borrow().header.hot
        })
        .unwrap()
}

fn size_edge(cx: &mut TestAppContext, handle: WindowHandle<Root>) -> Point<Pixels> {
    handle
        .update(cx, |root, _, cx| {
            let list = root.shell.read(cx).panes[0].as_ref().unwrap().list.borrow();
            let header = list.header.drawn.bounds;
            let cell = list.header.drawn.layout.cell(Column::Size).unwrap();
            point(header.left() + px(cell.x), header.center().y)
        })
        .unwrap()
}

fn hover_live(cx: &mut TestAppContext, handle: WindowHandle<Root>, at: Point<Pixels>) {
    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    visual.simulate_mouse_move(at, None, Modifiers::none());
    visual.run_until_parked();
    let _ = drawn(cx, handle);
}

#[gpui::test]
fn search_with_jobs_spiral_never_rebuilds_shell_and_restores_header_cursor(
    cx: &mut TestAppContext,
) {
    cx.update(Shell::observe_empty_omi_shell_renders);
    let (backend, _received) = Backend::test_operation_channel();
    let handle = open_with(cx, backend);
    let visual = VisualTestContext::from_window(handle.into(), cx);
    visual.simulate_resize(size(px(1100.), px(600.)));
    visual.run_until_parked();
    assert!(!drawn(cx, handle));

    // Start a running transfer, fold Jobs, and confirm an unblocked List header is drawn.
    live_line(
        cx,
        handle,
        r#"{"t":"transferstarted","id":13,"n":1,"moving":false}"#,
    );
    live_line(
        cx,
        handle,
        r#"{"t":"job","job":{"id":13,"kind":"copy","head":"Copying a.bin","state":"running","done":0,"total":1}}"#,
    );
    advance(cx, handle, 150);
    assert!(drawn(cx, handle), "Jobs card is open on a running job");
    click_jobs_footer(cx, handle);
    assert!(!drawn(cx, handle), "folding Jobs hides the card");
    handle
        .update(cx, |root, _, cx| {
            let list = root.shell.read(cx).panes[0].as_ref().unwrap().list.borrow();
            assert!(list.header.drawn.frames > 0, "List header was drawn");
            assert!(
                !list.header.drawn.blocked,
                "folded Jobs draws an unblocked List header"
            );
        })
        .unwrap();

    // Open names Search so the search strip owns the header slot, then unfold Jobs via the footer.
    handle
        .update(cx, |root, window, cx| {
            root.shell.update(cx, |shell, cx| {
                assert!(shell.search_action("search", window, cx))
            });
        })
        .unwrap();
    cx.run_until_parked();
    assert!(!drawn(cx, handle));
    handle
        .update(cx, |root, _, cx| {
            let host = root.shell.read(cx).panes[0].as_ref().unwrap();
            assert!(host.search.owner.active(), "Search owns the header slot");
            assert!(
                host.search.strip.borrow().prepared.is_some(),
                "Search strip painted in the header slot"
            );
            let header = &host.list.borrow().header.drawn;
            assert!(header.frames > 0 && !header.blocked);
        })
        .unwrap();

    click_jobs_footer(cx, handle);
    assert!(
        drawn(cx, handle),
        "unfolding Jobs via footer draws the card"
    );
    for _ in 0..4 {
        spiral_frame(cx, handle);
    }
    let settled = cx.read(Shell::empty_omi_shell_renders);
    for _ in 0..40 {
        advance(cx, handle, 8);
        spiral_frame(cx, handle);
    }
    assert_eq!(
        cx.read(Shell::empty_omi_shell_renders),
        settled,
        "40 spiral frames with Search owning the header slot must not rebuild Shell"
    );

    // Leave Search while Jobs stays open; List header must suppress cursor and hover hairline.
    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    visual.simulate_keystrokes("escape");
    visual.run_until_parked();
    assert!(drawn(cx, handle), "leaving Search keeps Jobs card open");
    handle
        .update(cx, |root, _, cx| {
            let host = root.shell.read(cx).panes[0].as_ref().unwrap();
            assert!(!host.search.owner.active(), "Escape closed names Search");
            assert!(
                host.list.borrow().header.drawn.blocked,
                "List header paints blocked while Jobs stays open"
            );
        })
        .unwrap();
    let edge = size_edge(cx, handle);
    let jobs = VisualTestContext::from_window(handle.into(), cx)
        .debug_bounds("op1-jobs")
        .expect("Jobs card bounds");
    assert!(!jobs.contains(&edge), "Size header edge sits outside Jobs");
    hover_live(cx, handle, edge);
    assert_eq!(cursor_style(cx, handle), None);
    assert_eq!(header_hot(cx, handle), None);

    // Fold Jobs on ordinary List header: 0 redundant next-frame Shell rebuild and cursor restores.
    click_jobs_footer(cx, handle);
    assert!(!drawn(cx, handle));
    let after_fold = cx.read(Shell::empty_omi_shell_renders);
    assert!(!drawn(cx, handle));
    assert_eq!(
        cx.read(Shell::empty_omi_shell_renders),
        after_fold,
        "ordinary List header must not trigger a redundant next-frame Shell rebuild after fold"
    );
    hover_live(cx, handle, edge);
    assert_eq!(cursor_style(cx, handle).as_deref(), Some("ResizeLeftRight"));
    assert_eq!(header_hot(cx, handle), Some(Column::Size));

    // Unfold Jobs on ordinary List header: 0 redundant next-frame Shell rebuild and cursor suppresses.
    click_jobs_footer(cx, handle);
    assert!(drawn(cx, handle));
    let after_unfold = cx.read(Shell::empty_omi_shell_renders);
    advance(cx, handle, 8);
    spiral_frame(cx, handle);
    assert_eq!(
        cx.read(Shell::empty_omi_shell_renders),
        after_unfold,
        "ordinary List header must not trigger a redundant next-frame Shell rebuild after unfold"
    );
    hover_live(cx, handle, edge);
    assert_eq!(cursor_style(cx, handle), None);
    assert_eq!(header_hot(cx, handle), None);

    // Finish and clear Jobs past hold: cursor and hover hairline restore cleanly.
    live_line(
        cx,
        handle,
        r#"{"t":"job","job":{"id":13,"kind":"copy","head":"Copied a.bin","state":"done","done":1,"total":1}}"#,
    );
    live_line(
        cx,
        handle,
        r#"{"t":"transferdone","id":13,"ok":1,"failed":0}"#,
    );
    live_line(cx, handle, r#"{"t":"jobs","jobs":[]}"#);
    advance(cx, handle, 120);
    assert!(!drawn(cx, handle));
    hover_live(cx, handle, edge);
    assert_eq!(cursor_style(cx, handle).as_deref(), Some("ResizeLeftRight"));
    assert_eq!(header_hot(cx, handle), Some(Column::Size));
}
