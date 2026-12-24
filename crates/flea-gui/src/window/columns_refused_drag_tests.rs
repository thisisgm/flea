//! A parent or child column press whose drag "Drag files" refuses keeps its click and double click inside the slop (#534).
use super::super::neighbour_click::{child, land_promoted_child, record, OPENED};
use super::{at, host, open, Root};
use crate::{columns::geometry::Slot, state::Shell};
use gpui::{
    point, px, Modifiers, MouseButton, MouseDownEvent, Pixels, Point, TestAppContext,
    VisualTestContext, WindowHandle,
};

const GUARDED: [&str; 2] = ["modifier", "disabled"];
const SLIPS: [&[(f32, f32)]; 4] = [
    &[(3., 0.)],
    &[(5., 0.)],
    &[(9., 0.)],
    &[(4., 0.), (8., 0.), (1., 0.)],
];
const AWAY: [&[(f32, f32)]; 4] = [
    &[(10., 0.)],
    &[(40., 0.), (0., 0.)],
    &[(3., 0.), (300., 0.), (3., 0.)],
    &[(3., 0.), (0., 31.)],
];

fn store(cx: &mut TestAppContext, handle: WindowHandle<Shell>, mode: &str, open: &str) {
    OPENED.with(|paths| paths.borrow_mut().clear());
    host::change(cx, handle, |shell, _, _| {
        let settings = format!(r#"{{"fileDragMode":"{mode}","openMode":"{open}"}}"#);
        shell.launch.settings.data = flea::jsondoc::parse(&settings).unwrap();
        shell.opener[0].launch = record;
    });
}

/// One press that moves through `route` with the button held; returns where it stands.
fn hold(
    vcx: &mut VisualTestContext,
    from: Point<Pixels>,
    click_count: usize,
    route: &[(f32, f32)],
) -> Point<Pixels> {
    vcx.simulate_event(MouseDownEvent {
        position: from,
        button: MouseButton::Left,
        click_count,
        ..Default::default()
    });
    let mut last = from;
    for (x, y) in route {
        last = from + point(px(*x), px(*y));
        vcx.simulate_mouse_move(last, Some(MouseButton::Left), Modifiers::none());
        vcx.run_until_parked();
    }
    last
}

fn release(vcx: &mut VisualTestContext, at: Point<Pixels>) {
    vcx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    vcx.run_until_parked();
}

/// One whole press through `route`, released at its end.
fn tap(vcx: &mut VisualTestContext, from: Point<Pixels>, click_count: usize, route: &[(f32, f32)]) {
    vcx.simulate_mouse_move(from, None, Modifiers::none());
    let last = hold(vcx, from, click_count, route);
    release(vcx, last);
}

fn place(vcx: &mut VisualTestContext, handle: WindowHandle<Shell>) -> String {
    handle
        .read_with(vcx, |shell, _| {
            shell.panes[0].as_ref().unwrap().pane.place().to_string()
        })
        .unwrap()
}

fn opened() -> Vec<String> {
    OPENED.with(|paths| {
        let paths = paths.borrow();
        paths
            .iter()
            .filter_map(|argv| argv.last().cloned())
            .collect()
    })
}

#[test]
fn a_refused_parent_folder_press_inside_the_slop_still_enters_it() {
    for mode in GUARDED {
        for route in SLIPS {
            let root = Root::new();
            let mut cx = host::context();
            let (handle, _lines) = open(&mut cx, &root);
            store(&mut cx, handle, mode, "double");
            let empty = at(&mut cx, handle, Slot::Parent, 0, 50.);
            let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
            tap(&mut vcx, empty, 1, route);
            assert_eq!(
                place(&mut vcx, handle),
                root.0.join("Empty").to_str().unwrap(),
                "{mode}, {route:?}"
            );
        }
    }
}

#[test]
fn a_refused_parent_file_double_click_inside_the_slop_opens_it_once() {
    for mode in GUARDED {
        for route in SLIPS {
            let mut cx = host::context();
            let (handle, _requests) = host::open(&mut cx, "/srv/a/b/c");
            host::change(&mut cx, handle, |shell, window, cx| {
                let rows = [("c", true), ("notes.txt", false)];
                host::peek(shell, "/srv/a/b", &rows, false, window, cx);
                host::settle(shell, window, cx);
            });
            host::frame(&mut cx, handle);
            store(&mut cx, handle, mode, "double");
            let file = at(&mut cx, handle, Slot::Parent, 1, 50.);
            let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
            tap(&mut vcx, file, 1, route);
            assert_eq!(place(&mut vcx, handle), "/srv/a/b", "{mode}, {route:?}");
            assert!(opened().is_empty(), "{mode}, {route:?}: one tap selects");
            tap(&mut vcx, file, 2, route);
            assert_eq!(opened(), ["/srv/a/b/notes.txt"], "{mode}, {route:?}");
        }
    }
}

#[test]
fn a_refused_child_press_inside_the_slop_selects_then_opens_like_a_still_one() {
    for mode in GUARDED {
        for route in SLIPS {
            for landed in [false, true] {
                let said = format!("{mode}, {route:?}, landed={landed}");
                let mut cx = host::context();
                let (handle, folder, _requests) = child(&mut cx);
                store(&mut cx, handle, mode, "double");
                let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
                tap(&mut vcx, folder, 1, route);
                assert_eq!(place(&mut vcx, handle), "/srv/a/b/c/d01", "{said}");
                if landed {
                    host::change(&mut vcx, handle, land_promoted_child);
                    host::frame(&mut vcx, handle);
                }
                tap(&mut vcx, folder, 2, route);
                assert_eq!(place(&mut vcx, handle), "/srv/a/b/c/d01/inside", "{said}");
            }
            let mut cx = host::context();
            let (handle, folder, _requests) = child(&mut cx);
            store(&mut cx, handle, mode, "double");
            let file = folder + point(px(0.), px(crate::pane::ROW_HEIGHT));
            let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
            tap(&mut vcx, file, 1, route);
            tap(&mut vcx, file, 2, route);
            assert_eq!(opened(), ["/srv/a/b/c/d01/notes.txt"], "{mode}, {route:?}");
        }
    }
}

#[test]
fn a_refused_child_folder_press_inside_the_slop_enters_it_with_single_click_open() {
    for mode in GUARDED {
        for route in SLIPS {
            let mut cx = host::context();
            let (handle, folder, _requests) = child(&mut cx);
            store(&mut cx, handle, mode, "single");
            let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
            tap(&mut vcx, folder, 1, route);
            assert_eq!(
                place(&mut vcx, handle),
                "/srv/a/b/c/d01/inside",
                "{mode}, {route:?}"
            );
        }
    }
}

#[test]
fn a_refused_neighbour_press_past_the_slop_or_off_its_row_does_nothing() {
    for mode in GUARDED {
        for route in AWAY {
            let mut cx = host::context();
            let (handle, folder, _requests) = child(&mut cx);
            store(&mut cx, handle, mode, "single");
            let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
            tap(&mut vcx, folder, 1, route);
            assert_eq!(place(&mut vcx, handle), "/srv/a/b/c", "{mode}, {route:?}");

            let root = Root::new();
            let mut cx = host::context();
            let (handle, _lines) = open(&mut cx, &root);
            store(&mut cx, handle, mode, "single");
            let empty = at(&mut cx, handle, Slot::Parent, 0, 50.);
            let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
            tap(&mut vcx, empty, 1, route);
            assert_eq!(
                place(&mut vcx, handle),
                root.0.join("Kinds").to_str().unwrap(),
                "{mode}, {route:?}"
            );
        }
        // 8 px down from near a row's foot is inside the slop but on the next row.
        let mut cx = host::context();
        let (handle, folder, _requests) = child(&mut cx);
        store(&mut cx, handle, mode, "single");
        let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
        let foot = folder + point(px(0.), px(crate::pane::ROW_HEIGHT / 2. - 3.));
        tap(&mut vcx, foot, 1, &[(0., 8.)]);
        assert_eq!(place(&mut vcx, handle), "/srv/a/b/c", "{mode}");
    }
}

#[path = "columns_refused_promoted_tests.rs"]
mod promoted;
