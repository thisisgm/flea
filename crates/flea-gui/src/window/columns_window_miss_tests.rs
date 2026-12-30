use super::host;
use crate::{
    backend::Event,
    columns::{geometry::Slot, TrackRows, TrackView},
    g2::drag_drop::join::pane_spot,
    list::pane::{Held, Move},
    state::Shell,
    window::{
        columns::{drop_spot, spring_spot},
        startup::View,
    },
};
use flea::protocol::Reply;
use gpui::{
    point, px, Bounds, ExternalDragPayload, Modifiers, MouseButton, Pixels, Point, TestAppContext,
    VisualTestContext, WindowHandle,
};
use std::rc::Rc;

const ACTIVE: &str = "/srv/a/b/c";
const CHILD: &str = "/srv/a/b/c/d01";
const REPLACEMENT: &str = "/srv/a/b/c/row-999";

fn open(
    cx: &mut TestAppContext,
    rows: &[(&str, bool)],
) -> (
    WindowHandle<Shell>,
    impl FnMut() -> Option<(usize, usize)> + use<>,
) {
    let (handle, requests) = host::open(cx, ACTIVE);
    host::change(cx, handle, |shell, window, cx| {
        let pane = &mut shell.panes[0].as_mut().unwrap().pane;
        let mut held_rows = pane.held.rows.clone();
        held_rows.extend((2..320).map(|index| host::row(&format!("row-{index}"), true)));
        pane.held = Rc::new(Held {
            listing: pane.held.listing,
            total: 1000,
            start: 0,
            rows: held_rows,
        });
        shell.sync_columns(window, cx);
        host::peek(shell, CHILD, rows, false, window, cx);
        host::settle(shell, window, cx);
    });
    (handle, requests)
}

struct ChildFrame {
    view: TrackView,
    bounds: Bounds<Pixels>,
    divider: Option<f32>,
    row: Point<Pixels>,
}

fn child_frame(cx: &mut TestAppContext, handle: WindowHandle<Shell>) -> ChildFrame {
    host::frame(cx, handle);
    handle
        .update(cx, |shell, _, _| {
            let columns = shell.panes[0].as_ref().unwrap().columns.as_ref().unwrap();
            let child = columns.painters.get(Slot::Child).unwrap().borrow();
            let drawn = child.drawn.as_ref().unwrap();
            assert!(matches!(drawn.view().rows, TrackRows::Peek(_)));
            let active = columns
                .area
                .tracks()
                .iter()
                .find(|view| view.slot == Slot::Active)
                .unwrap();
            ChildFrame {
                view: drawn.view().clone(),
                bounds: drawn.bounds,
                divider: active.divider_x(),
                row: point(
                    drawn.bounds.left() + px(60.),
                    drawn.bounds.top() + px(drawn.row_height / 2. - drawn.scroll),
                ),
            }
        })
        .unwrap()
}

fn miss(cx: &mut TestAppContext, handle: WindowHandle<Shell>) -> (usize, usize) {
    handle
        .update(cx, |shell, window, cx| {
            let pane = &mut shell.panes[0].as_mut().unwrap().pane;
            assert!(pane.move_cursor(Move::End));
            assert!(pane.held.row(pane.cursor).is_none());
            let request = pane.wanted_window().unwrap();
            shell.sync_columns(window, cx);
            request
        })
        .unwrap()
}

fn land_rows(cx: &mut TestAppContext, handle: WindowHandle<Shell>, (start, count): (usize, usize)) {
    host::change(cx, handle, |shell, window, cx| {
        let rows = (start..(start + count).min(1000))
            .map(|index| host::row(&format!("row-{index}"), true))
            .collect();
        shell.receive(
            0,
            Event::Reply(Reply::Rows {
                start,
                listing: 3,
                rows,
            }),
            window,
            cx,
        );
        let pane = &shell.panes[0].as_ref().unwrap().pane;
        assert_eq!(pane.held.row(pane.cursor).unwrap().name, "row-999");
    });
}

fn list_requests(cx: &mut TestAppContext, handle: WindowHandle<Shell>) -> usize {
    handle
        .read_with(cx, |shell, _| {
            shell.panes[0].as_ref().unwrap().pane.list_requests
        })
        .unwrap()
}

fn assert_no_navigation(cx: &mut TestAppContext, handle: WindowHandle<Shell>, before: usize) {
    host::change(cx, handle, |shell, _, _| {
        let pane = shell.panes[0].as_ref().unwrap();
        assert_eq!(pane.pane.list_requests, before);
        assert_eq!(pane.pane.place(), ACTIVE);
        assert!(pane.nav.pending_select.is_none());
    });
}

fn press(visual: &mut VisualTestContext, at: Point<Pixels>, button: MouseButton) {
    visual.simulate_mouse_move(at, None, Modifiers::none());
    visual.simulate_mouse_down(at, button, Modifiers::none());
}

fn click(visual: &mut VisualTestContext, at: Point<Pixels>, button: MouseButton) {
    press(visual, at, button);
    visual.simulate_mouse_up(at, button, Modifiers::none());
}

fn drag_to(visual: &mut VisualTestContext, to: Point<Pixels>) {
    visual.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::none());
    visual.run_until_parked();
}

#[test]
fn blank_child_background_drops_resolve_to_active() {
    let mut cx = host::context();
    let (handle, _requests) = host::open(&mut cx, ACTIVE);
    host::change(&mut cx, handle, |shell, window, cx| {
        shell.launch.settings.data =
            flea::jsondoc::parse(r#"{"preview":{"column":false}}"#).unwrap();
        let host = shell.panes[0].as_mut().unwrap();
        host.pane.held = Rc::new(Held {
            listing: host.pane.held.listing,
            total: 2,
            start: 0,
            rows: vec![host::row("file.txt", false), host::row("d02", true)],
        });
        *host.selected = vec![0];
        host.changed(&shell.locale);
        shell.sync_columns(window, cx);
        host::settle(shell, window, cx);
    });
    host::frame(&mut cx, handle);
    host::change(&mut cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert_eq!(host.drawn_view, Some(View::Columns));
        assert_eq!(host.path, ACTIVE);
        assert_eq!(host.selected, [0]);
        let columns = host.columns.as_ref().unwrap();
        let child = columns.painters.get(Slot::Child).unwrap().borrow();
        let drawn = child.drawn.as_ref().unwrap();
        assert_eq!(drawn.view().rows, TrackRows::Blank);
        assert!(drawn.view().enabled && drawn.view().path.is_empty());
        let at = drawn.bounds.center();
        for carried in [&[0][..], &[][..]] {
            assert_eq!(drop_spot(host, at, carried), None, "carried {carried:?}");
            assert_eq!(pane_spot(host, at, carried), ACTIVE, "carried {carried:?}");
            assert_eq!(spring_spot(host, at, carried), None, "carried {carried:?}");
        }
    });
}

#[test]
fn a_missing_cursor_window_keeps_the_painted_child_inert_until_its_replacement_answers() {
    let mut cx = host::context();
    let (handle, _requests) = open(&mut cx, &[("old-folder", true)]);
    let before = child_frame(&mut cx, handle);
    assert!(before.view.enabled);
    assert_eq!(before.view.path, CHILD);
    assert!(before.divider.is_some());

    let request = miss(&mut cx, handle);
    let held = child_frame(&mut cx, handle);
    assert!(!held.view.enabled);
    assert_eq!(
        TrackView {
            enabled: before.view.enabled,
            ..held.view
        },
        before.view
    );
    assert_eq!(
        (held.bounds, held.divider, held.row),
        (before.bounds, before.divider, before.row)
    );

    land_rows(&mut cx, handle, request);
    let waiting = child_frame(&mut cx, handle);
    assert!(!waiting.view.enabled);
    assert_eq!(waiting.view.path, CHILD);
    host::change(&mut cx, handle, |shell, window, cx| {
        host::peek(
            shell,
            REPLACEMENT,
            &[("new-folder", true)],
            false,
            window,
            cx,
        );
    });
    let after = child_frame(&mut cx, handle);
    assert_eq!(after.view.path, REPLACEMENT);
    assert!(after.view.enabled);
    assert_eq!(
        (after.bounds, after.divider),
        (before.bounds, before.divider)
    );

    let requests = list_requests(&mut cx, handle);
    let mut visual = VisualTestContext::from_window(handle.into(), &cx);
    click(&mut visual, after.row, MouseButton::Left);
    host::change(&mut visual, handle, |shell, _, _| {
        let pane = shell.panes[0].as_ref().unwrap();
        assert_eq!(pane.pane.list_requests, requests + 1);
        assert_eq!(pane.pane.place(), REPLACEMENT);
        assert_eq!(
            pane.nav.pending_select.as_deref(),
            Some("/srv/a/b/c/row-999/new-folder")
        );
    });
}

#[test]
fn a_missing_cursor_window_ignores_held_child_folder_clicks_in_both_open_modes() {
    for mode in ["double", "single"] {
        let mut cx = host::context();
        let (handle, _requests) = open(&mut cx, &[("old-folder", true)]);
        host::change(&mut cx, handle, |shell, _, _| {
            shell.launch.settings.data =
                flea::jsondoc::parse(&format!(r#"{{"openMode":"{mode}"}}"#)).unwrap();
        });
        child_frame(&mut cx, handle);
        let before = list_requests(&mut cx, handle);
        miss(&mut cx, handle);
        let at = child_frame(&mut cx, handle).row;
        let mut visual = VisualTestContext::from_window(handle.into(), &cx);
        click(&mut visual, at, MouseButton::Left);
        assert_no_navigation(&mut visual, handle, before);
    }
}

#[test]
fn a_missing_cursor_window_ignores_held_child_row_and_background_menus() {
    let cases: &[&[(&str, bool)]] = &[&[], &[("old-folder", true)]];
    for &rows in cases {
        let mut cx = host::context();
        let (handle, _requests) = open(&mut cx, rows);
        let at = child_frame(&mut cx, handle).row;
        let mut visual = VisualTestContext::from_window(handle.into(), &cx);
        click(&mut visual, at, MouseButton::Right);
        host::change(&mut visual, handle, |shell, _, _| {
            let captured = shell.menu.captured.as_ref().expect("Child menu");
            assert_eq!(captured.background, rows.is_empty());
            assert_eq!(captured.path, CHILD);
            assert_eq!(
                captured.target.as_ref().map(|row| row.name.as_str()),
                rows.first().map(|&(name, _)| name)
            );
        });
        visual.simulate_keystrokes("escape");
        host::change(&mut visual, handle, |shell, _, _| {
            assert!(shell.menu.captured.is_none());
        });

        miss(&mut visual, handle);
        assert_eq!(child_frame(&mut visual, handle).row, at);
        click(&mut visual, at, MouseButton::Right);
        host::change(&mut visual, handle, |shell, _, _| {
            assert!(shell.menu.captured.is_none(), "menu opened for {rows:?}");
        });
    }
}

#[test]
fn a_missing_cursor_window_rejects_new_and_retained_child_drags_and_releases() {
    for (press_before_miss, drag) in [(false, true), (true, true), (true, false)] {
        let mut cx = host::context();
        let (handle, _requests) = open(&mut cx, &[("old-folder", true)]);
        let at = child_frame(&mut cx, handle).row;
        let to = point(at.x + px(24.), at.y);
        let before = list_requests(&mut cx, handle);
        let mut visual = VisualTestContext::from_window(handle.into(), &cx);
        press(&mut visual, at, MouseButton::Left);
        drag_to(&mut visual, to);
        host::change(&mut visual, handle, |shell, window, cx| {
            let Some(ExternalDragPayload::Mime(payload)) = shell.file_drag_payload(window, cx)
            else {
                panic!("Child row should lift a MIME drag payload");
            };
            let expected = format!("file://{CHILD}/old-folder\r\n");
            let uris = payload.data.get("text/uri-list").expect("Child drag URIs");
            assert_eq!(&uris[..], expected.as_bytes());
        });
        visual.simulate_keystrokes("escape");
        visual.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
        visual.run_until_parked();
        host::change(&mut visual, handle, |shell, window, cx| {
            assert!(shell.file_drag_payload(window, cx).is_none());
        });
        assert_no_navigation(&mut visual, handle, before);

        if !press_before_miss {
            miss(&mut visual, handle);
            host::frame(&mut visual, handle);
        }
        press(&mut visual, at, MouseButton::Left);
        if press_before_miss {
            miss(&mut visual, handle);
            host::frame(&mut visual, handle);
        }
        let up = if drag {
            drag_to(&mut visual, to);
            host::change(&mut visual, handle, |shell, window, cx| {
                assert!(shell.file_drag_payload(window, cx).is_none());
            });
            to
        } else {
            at
        };
        visual.simulate_mouse_up(up, MouseButton::Left, Modifiers::none());
        host::change(&mut visual, handle, |shell, window, cx| {
            assert!(shell.file_drag_payload(window, cx).is_none());
        });
        assert_no_navigation(&mut visual, handle, before);
    }
}
