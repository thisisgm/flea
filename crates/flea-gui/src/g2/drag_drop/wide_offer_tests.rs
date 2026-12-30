//! A drag of more files than the held rows offers other programs every path, once the backend has named them.
use super::mounted_tests::{centre, drain, frame, transfer, Root};
use super::rail_drop_tests::{rail, rail_centre};
use super::vf3_tests::{crumb_point, open};
use crate::{backend::Event, list::bench, state::Shell};
use gpui::{
    point, px, ExternalDragPayload, Modifiers, MouseButton, Pixels, Point, TestAppContext,
    VisualTestContext, WindowHandle,
};
use std::rc::Rc;

pub(super) const WIDE: usize = 351;
pub(super) const ALL: [&str; 3] = ["application/x-flea-rows", "text/uri-list", "text/plain"];

pub(super) fn paths(root: &Root) -> Vec<String> {
    (0..WIDE)
        .map(|n| format!("{}/f{n:04}.txt", root.src()))
        .collect()
}

// Each native start so far: its offered types and the number of files in its list.
pub(super) fn offers(
    cx: &TestAppContext,
    handle: WindowHandle<Shell>,
) -> Vec<(Vec<String>, usize)> {
    cx.platform()
        .window(handle.into())
        .unwrap()
        .external_drag_payloads()
        .iter()
        .map(|payload| {
            let ExternalDragPayload::Mime(payload) = payload else {
                panic!("a file drag offers its own types");
            };
            let types = payload.data.representations().iter();
            let types = types.map(|entry| entry.mime_type().to_owned()).collect();
            let list = payload.data.get("text/uri-list");
            let files = list.map_or(0, |list| {
                String::from_utf8_lossy(&list).matches("file:///").count()
            });
            (types, files)
        })
        .collect()
}

pub(super) fn all(count: usize) -> Vec<(Vec<String>, usize)> {
    vec![(ALL.map(str::to_owned).to_vec(), count)]
}

pub(super) fn answer(cx: &mut VisualTestContext, handle: WindowHandle<Shell>, event: Event) {
    handle
        .update(cx, |shell, window, cx| shell.receive(0, event, window, cx))
        .unwrap();
    cx.run_until_parked();
}

// Every row of a folder wider than the held rows is selected, and the press on one of them has just travelled.
fn lift(cx: &mut TestAppContext, root: &Root) -> (WindowHandle<Shell>, Point<Pixels>) {
    let (handle, row, _) = lift_with_lines(cx, root);
    (handle, row)
}

pub(super) fn lift_with_lines(
    cx: &mut TestAppContext,
    root: &Root,
) -> (
    WindowHandle<Shell>,
    Point<Pixels>,
    impl FnMut() -> Option<String> + use<>,
) {
    lift_from(cx, root, 0..WIDE, |cx, handle| {
        let row = centre(cx, handle, 1);
        (row, row + point(px(12.), px(0.)))
    })
}

// The same for the rows `carried`, pressed and moved between the two points `gesture` picks.
pub(super) fn lift_from<G>(
    cx: &mut TestAppContext,
    root: &Root,
    carried: std::ops::Range<usize>,
    gesture: G,
) -> (
    WindowHandle<Shell>,
    Point<Pixels>,
    impl FnMut() -> Option<String> + use<G>,
)
where
    G: FnOnce(&mut TestAppContext, WindowHandle<Shell>) -> (Point<Pixels>, Point<Pixels>),
{
    let (handle, lines) = open(cx, root.src());
    handle
        .update(cx, |shell, window, cx| {
            shell.follow_file_drags(window, cx);
            let host = shell.panes[0].as_mut().unwrap();
            let held = &host.pane.held;
            host.pane.held = Rc::new(crate::list::pane::Held {
                listing: held.listing,
                total: WIDE,
                start: held.start,
                rows: held.rows.clone(),
            });
            *host.selected = carried.collect();
            host.input.selection.sync(&host.selected);
        })
        .unwrap();
    frame(cx, handle);
    cx.platform()
        .window(handle.into())
        .unwrap()
        .set_start_external_drag_result(true);
    let (press, to) = gesture(cx, handle);
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    vcx.simulate_mouse_move(press, None, Modifiers::default());
    vcx.simulate_mouse_down(press, MouseButton::Left, Modifiers::default());
    travel(&mut vcx, to);
    (handle, press, lines)
}

// The source's parent folder, as a crumb or as a sidebar place.
pub(super) fn parent(
    cx: &mut TestAppContext,
    handle: WindowHandle<Shell>,
    root: &Root,
    sidebar: bool,
) -> Point<Pixels> {
    if !sidebar {
        return crumb_point(cx, handle, root, false);
    }
    rail(cx, handle, root.src().trim_end_matches("/src"));
    rail_centre(cx, handle, 0)
}

pub(super) fn travel(cx: &mut VisualTestContext, to: Point<Pixels>) {
    cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::default());
    cx.run_until_parked();
}

#[test]
fn a_wide_selection_offers_other_programs_every_path() {
    let root = Root::new("wide-offer");
    let mut cx = bench::real_cx();
    let (handle, _) = lift(&mut cx, &root);
    let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
    answer(&mut vcx, handle, Event::Paths(paths(&root)));
    assert_eq!(offers(&vcx, handle), all(WIDE), "one start, with the list");
}

#[test]
fn a_wide_drag_that_left_before_the_answer_still_offers_every_path() {
    let root = Root::new("wide-offer-left");
    let mut cx = bench::real_cx();
    let (handle, row) = lift(&mut cx, &root);
    let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
    travel(&mut vcx, point(px(-20.), row.y));
    travel(&mut vcx, point(px(-40.), row.y));
    assert_eq!(offers(&vcx, handle), vec![], "nothing goes out half named");
    answer(&mut vcx, handle, Event::Paths(paths(&root)));
    assert_eq!(offers(&vcx, handle), all(WIDE));
}

#[test]
fn a_wide_drag_whose_paths_cannot_come_offers_the_marker_alone() {
    let refused = |_: &Root| Event::Refused {
        operation: "paths".into(),
        path: String::new(),
        message: String::new(),
        mode: 0,
    };
    let short = |root: &Root| Event::Paths(paths(root)[1..].to_vec());
    for (name, reply) in [
        ("refused", &refused as &dyn Fn(&Root) -> Event),
        ("another listing", &short),
    ] {
        let root = Root::new("wide-offer-none");
        let mut cx = bench::real_cx();
        let (handle, _) = lift(&mut cx, &root);
        let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
        answer(&mut vcx, handle, reply(&root));
        let marker = vec![(vec![ALL[0].to_owned()], 0)];
        assert_eq!(offers(&vcx, handle), marker, "{name}");
    }
}

#[test]
fn an_answer_after_escape_or_release_starts_no_drag() {
    for escape in [true, false] {
        let root = Root::new("wide-offer-late");
        let mut cx = bench::real_cx();
        let (handle, row) = lift(&mut cx, &root);
        let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
        if escape {
            vcx.simulate_keystrokes("escape");
        }
        vcx.simulate_mouse_up(row, MouseButton::Left, Modifiers::default());
        answer(&mut vcx, handle, Event::Paths(paths(&root)));
        assert_eq!(offers(&vcx, handle), vec![], "escape {escape}");
        assert!(!vcx.update(|_, cx| cx.has_active_drag()));
    }
}

pub(super) fn moved(sent: &str, root: &Root) -> usize {
    sent.matches(&format!("\"{}/", root.src())).count()
}

// The compositor refuses a drag whose button is already up: the release still reaches the window and no drop does.
#[test]
fn a_release_queued_behind_the_handover_lands_inside_flea() {
    for sidebar in [false, true] {
        let root = Root::new("wide-offer-raced");
        let mut cx = bench::real_cx();
        let (handle, _, mut lines) = lift_with_lines(&mut cx, &root);
        let to = parent(&mut cx, handle, &root, sidebar);
        let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
        answer(&mut vcx, handle, Event::Paths(paths(&root)));
        assert_eq!(offers(&vcx, handle), all(WIDE), "handed to the platform");
        vcx.simulate_event(gpui::FileDropEvent::OwnDragEntered {
            position: to,
            paths: gpui::ExternalPaths(Default::default()),
        });
        vcx.simulate_event(gpui::FileDropEvent::Submit { position: to });
        vcx.run_until_parked();
        let sent = transfer(&mut vcx, handle, &mut lines);
        assert_eq!(moved(&sent, &root), WIDE, "sidebar {sidebar}");
        assert!(!vcx.update(|_, cx| cx.has_active_drag()));
    }
}

#[test]
fn a_release_on_the_sidebar_before_the_answer_waits_for_it() {
    let root = Root::new("wide-offer-early");
    let mut cx = bench::real_cx();
    let (handle, _, mut lines) = lift_with_lines(&mut cx, &root);
    let to = parent(&mut cx, handle, &root, true);
    let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
    vcx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    answer(&mut vcx, handle, Event::Paths(paths(&root)));
    assert_eq!(
        offers(&vcx, handle),
        vec![],
        "no drag for a button already up"
    );
    let sent = transfer(&mut vcx, handle, &mut lines);
    assert_eq!(moved(&sent, &root), WIDE);
}

#[test]
fn a_click_after_a_wide_drag_ended_lands_nothing() {
    let root = Root::new("wide-offer-click");
    let mut cx = bench::real_cx();
    let (handle, _, mut lines) = lift_with_lines(&mut cx, &root);
    let to = parent(&mut cx, handle, &root, true);
    let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
    answer(&mut vcx, handle, Event::Paths(paths(&root)));
    drain(&mut lines);
    vcx.simulate_event(gpui::FileDropEvent::Ended);
    vcx.platform()
        .window(handle.into())
        .unwrap()
        .set_cancel_external_drag_handler(|_| false);
    vcx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    vcx.run_until_parked();
    assert_eq!(drain(&mut lines), Vec::<String>::new());
}

#[test]
fn moves_of_one_wide_lift_read_its_list_once() {
    use super::{
        files::Files,
        router::{Client, Native},
    };
    let (send, _drops) = async_channel::unbounded();
    let files = Files {
        window: 1,
        send,
        held: Rc::default(),
        hover: Rc::default(),
        ended: None,
    };
    let reads = std::cell::Cell::new(0);
    let types = ALL.map(str::to_owned);
    let hover = |lift: &str, x: f32, ctrl: bool| {
        let data = |mime: &str| {
            reads.set(reads.get() + usize::from(mime == ALL[1]));
            Some(std::sync::Arc::from(match mime {
                "text/uri-list" => b"file:///a/x\r\n".as_slice(),
                "application/x-flea-rows" => lift.as_bytes(),
                _ => return None,
            }))
        };
        let native = Native::new(1, (x, 0.), false, &types, &data, None, ctrl, false);
        assert_eq!(files.land(&native), Some(true));
        let held = files.hover.borrow();
        let held = held.as_ref().unwrap();
        assert_eq!((held.position.0, held.ctrl), (x, ctrl));
        assert_eq!(held.urls, ["file:///a/x"]);
    };
    for x in 0..5 {
        hover("one", x as f32, x == 3);
    }
    assert_eq!(reads.get(), 1, "five moves of one lift");
    hover("two", 9., false);
    assert_eq!(reads.get(), 2, "another lift is read anew");
}
