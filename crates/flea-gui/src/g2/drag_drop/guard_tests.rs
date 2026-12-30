//! Settings > View "Drag files" (#534): which row presses lift in each view, and every other drag it leaves alone.
use super::mounted_tests::{centre, dragging, drain, frame, open as open_rows, open_with, Root};
use super::vf3_spring_cases::{hit, hit_in, mount};
use super::vf3_tests::open;
use crate::{list::bench, list::columns::Column, state::Shell, window::startup::View};
use gpui::{
    point, px, ExternalPaths, FileDropEvent, InputEvent, Modifiers, MouseButton, Pixels, Point,
    TestAppContext, VisualTestContext, WindowHandle,
};

pub(super) const PLAIN: Modifiers = Modifiers {
    control: false,
    alt: false,
    shift: false,
    platform: false,
    function: false,
};
const CTRL: Modifiers = Modifiers {
    control: true,
    ..PLAIN
};
const SHIFT: Modifiers = Modifiers {
    shift: true,
    ..PLAIN
};
const BOTH: Modifiers = Modifiers {
    shift: true,
    ..CTRL
};
const ALT: Modifiers = Modifiers { alt: true, ..PLAIN };
pub(super) const GUARDED: [&str; 2] = ["modifier", "disabled"];

fn stored(mode: &str) -> String {
    format!(r#"{{"fileDragMode":"{mode}"}}"#)
}

fn store(cx: &mut TestAppContext, handle: WindowHandle<Shell>, mode: &str) {
    handle
        .update(cx, |shell, _, _| {
            shell.launch.settings.data = flea::jsondoc::parse(&stored(mode)).unwrap();
        })
        .unwrap();
}

pub(super) fn press(vcx: &mut VisualTestContext, at: Point<Pixels>, keys: Modifiers) {
    vcx.simulate_mouse_move(at, None, keys);
    vcx.simulate_mouse_down(at, MouseButton::Left, keys);
}

pub(super) fn travel(vcx: &mut VisualTestContext, to: Point<Pixels>, keys: Modifiers) {
    vcx.simulate_mouse_move(to, Some(MouseButton::Left), keys);
    vcx.run_until_parked();
}

pub(super) fn release(vcx: &mut VisualTestContext, at: Point<Pixels>, keys: Modifiers) {
    vcx.simulate_mouse_up(at, MouseButton::Left, keys);
    vcx.run_until_parked();
}

/// Whether a press on `from` that travels with these keys holds a drag, and whether that drag lifted rows.
fn lifts(
    vcx: &mut VisualTestContext,
    handle: WindowHandle<Shell>,
    from: Point<Pixels>,
    keys: Modifiers,
) -> (bool, bool) {
    press(vcx, from, keys);
    let to = from + point(px(20.), px(0.));
    travel(vcx, to, keys);
    let held = handle
        .update(vcx, |shell, window, cx| {
            let held = (
                cx.has_active_drag(),
                shell.file_drag_lift(window, cx).is_some(),
            );
            shell.escape_file_drag(window, cx);
            held
        })
        .unwrap();
    release(vcx, to, keys);
    held
}

#[test]
fn each_mode_lifts_with_its_own_keys_in_every_view_and_pane() {
    for view in [View::List, View::Columns, View::Grid, View::Dual] {
        for (mode, expected) in [
            ("normal", [true; 4]),
            ("modifier", [false, true, true, true]),
            ("disabled", [false; 4]),
        ] {
            let root = Root::new("guard-views");
            let mut cx = bench::real_cx();
            let (handle, _lines) = open(&mut cx, root.src());
            let _right = mount(&mut cx, handle, &root.src(), view, &stored(mode));
            let sides = if view == View::Dual { 2 } else { 1 };
            for side in 0..sides {
                for (row, name) in [(1, "file"), (0, "folder")] {
                    let from = hit_in(&mut cx, handle, side, row);
                    let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
                    for (keys, lifted) in [PLAIN, CTRL, SHIFT, BOTH].into_iter().zip(expected) {
                        assert_eq!(
                            lifts(&mut vcx, handle, from, keys),
                            (lifted, lifted),
                            "{view:?} pane {side}, {name} row, {mode}, {keys:?}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn alt_alone_is_no_key_the_modifier_mode_takes() {
    let root = Root::new("guard-alt");
    let mut cx = bench::real_cx();
    let (handle, _lines) = open_rows(&mut cx, root.src());
    store(&mut cx, handle, "modifier");
    frame(&mut cx, handle);
    let file = centre(&mut cx, handle, 1);
    let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
    assert_eq!(lifts(&mut vcx, handle, file, ALT), (false, false));
}

#[test]
fn a_guarded_drag_onto_a_folder_moves_nothing_and_a_ctrl_drag_copies() {
    for mode in GUARDED {
        let root = Root::new("guard-drop");
        let mut cx = bench::real_cx();
        let (handle, mut lines) = open_rows(&mut cx, root.src());
        store(&mut cx, handle, mode);
        frame(&mut cx, handle);
        let file = centre(&mut cx, handle, 1);
        let folder = centre(&mut cx, handle, 0);
        let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
        let drop_with = |vcx: &mut VisualTestContext, keys| {
            press(vcx, file, keys);
            travel(vcx, file + point(px(3.), px(-4.)), keys);
            travel(vcx, folder, keys);
            release(vcx, folder, keys);
        };
        drop_with(&mut vcx, PLAIN);
        assert_eq!(
            asked(&drain(&mut lines)),
            0,
            "{mode}: a plain drag asks for nothing"
        );
        drop_with(&mut vcx, CTRL);
        if mode == "modifier" {
            let request = super::mounted_tests::transfer(&mut vcx, handle, &mut lines);
            assert!(request.contains(r#""op":"copy""#), "{request}");
        } else {
            assert_eq!(asked(&drain(&mut lines)), 0, "{mode}: nor does a Ctrl drag");
        }
    }
}

fn asked(lines: &[String]) -> usize {
    lines
        .iter()
        .filter(|line| line.contains("transfer") || line.contains("collisions"))
        .count()
}

#[test]
fn a_guarded_press_that_slips_a_few_pixels_still_selects_its_row() {
    for view in [View::List, View::Grid] {
        for mode in GUARDED {
            let root = Root::new("guard-tap");
            let mut cx = bench::real_cx();
            let (handle, _lines) = open(&mut cx, root.src());
            let _right = mount(&mut cx, handle, &root.src(), view, &stored(mode));
            // A tap on one of two selected rows leaves that row alone selected; a lift or a swallowed tap keeps both.
            handle
                .update(&mut cx, |shell, _, _| {
                    let host = shell.panes[0].as_mut().unwrap();
                    *host.selected = vec![0, 1];
                    host.input.selection.sync(&host.selected);
                })
                .unwrap();
            let folder = hit(&mut cx, handle, 0);
            let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
            press(&mut vcx, folder, PLAIN);
            let slipped = folder + point(px(5.), px(0.));
            travel(&mut vcx, slipped, PLAIN);
            release(&mut vcx, slipped, PLAIN);
            handle
                .read_with(&vcx, |shell, _| {
                    let host = shell.panes[0].as_ref().unwrap();
                    assert_eq!(*host.selected, [0], "{view:?}, {mode}");
                })
                .unwrap();
        }
    }
}

#[test]
fn a_marquee_and_the_scroll_lane_still_drag_in_every_mode() {
    for mode in GUARDED {
        let root = Root::new("guard-band");
        let mut cx = bench::real_cx();
        let (handle, _lines) = open_rows(&mut cx, root.src());
        store(&mut cx, handle, mode);
        frame(&mut cx, handle);
        let folder = centre(&mut cx, handle, 0);
        let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
        let blank = folder + point(px(0.), px(240.));
        let corner = folder + point(px(40.), px(0.));
        press(&mut vcx, blank, PLAIN);
        travel(&mut vcx, corner, PLAIN);
        release(&mut vcx, corner, PLAIN);
        handle
            .read_with(&vcx, |shell, _| {
                assert_eq!(*shell.panes[0].as_ref().unwrap().selected, [0, 1], "{mode}");
            })
            .unwrap();

        let root = Root::new("guard-lane");
        let mut cx = bench::real_cx();
        let (handle, _lines) = open_with(&mut cx, root.src(), 300);
        store(&mut cx, handle, mode);
        frame(&mut cx, handle);
        let bar = handle
            .read_with(&cx, |shell, _| {
                let frame = shell.panes[0].as_ref().unwrap().input.frame.unwrap();
                point(
                    frame.bounds.right() - px(frame.lane / 2.),
                    frame.bounds.top() + px(4.),
                )
            })
            .unwrap();
        let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
        press(&mut vcx, bar, PLAIN);
        travel(&mut vcx, bar + point(px(0.), px(80.)), PLAIN);
        release(&mut vcx, bar + point(px(0.), px(80.)), PLAIN);
        handle
            .read_with(&vcx, |shell, _| {
                assert!(
                    shell.panes[0].as_ref().unwrap().pane.scroll_y > 0.,
                    "{mode}"
                );
            })
            .unwrap();
    }
}

#[test]
fn a_column_edge_and_the_dual_divider_still_drag_in_every_mode() {
    for mode in GUARDED {
        let root = Root::new("guard-edge");
        let mut cx = bench::real_cx();
        let (handle, _lines) = open(&mut cx, root.src());
        let _right = mount(&mut cx, handle, &root.src(), View::List, &stored(mode));
        let edge = handle
            .read_with(&cx, |shell, _| {
                let list = shell.panes[0].as_ref().unwrap().list.borrow();
                let drawn = &list.header.drawn;
                let cell = drawn.layout.cell(Column::Size).unwrap();
                point(drawn.bounds.left() + px(cell.x), drawn.bounds.center().y)
            })
            .unwrap();
        let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
        press(&mut vcx, edge, PLAIN);
        travel(&mut vcx, edge - point(px(40.), px(0.)), PLAIN);
        release(&mut vcx, edge - point(px(40.), px(0.)), PLAIN);
        frame(&mut vcx, handle);
        handle
            .read_with(&vcx, |shell, _| {
                let list = shell.panes[0].as_ref().unwrap().list.borrow();
                assert!(list.view.stored.get(Column::Size).is_some(), "{mode}");
            })
            .unwrap();

        let _right = mount(&mut cx, handle, &root.src(), View::Dual, &stored(mode));
        let (divider, before) = handle
            .update(&mut cx, |shell, window, _| {
                let geometry = shell.geometry(window);
                let left = &geometry.panes[0];
                let at = point(
                    px(geometry.rail.width + left.width + 2.),
                    px(left.y + left.height / 2.),
                );
                (at, left.width)
            })
            .unwrap();
        let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
        press(&mut vcx, divider, PLAIN);
        // The divider travels over both listings' rows with the button held.
        travel(&mut vcx, divider - point(px(60.), px(0.)), PLAIN);
        release(&mut vcx, divider - point(px(60.), px(0.)), PLAIN);
        let after = handle
            .update(&mut vcx, |shell, window, _| {
                shell.geometry(window).panes[0].width
            })
            .unwrap();
        assert!(before - after > 40., "{mode}: {before} became {after}");
    }
}

#[test]
fn another_apps_files_still_enter_in_every_mode() {
    for mode in GUARDED {
        let root = Root::new("guard-drop-in");
        let mut cx = bench::real_cx();
        let (handle, _lines) = open(&mut cx, root.src());
        let _right = mount(&mut cx, handle, &root.src(), View::List, &stored(mode));
        let folder = hit(&mut cx, handle, 0);
        let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
        vcx.update(|window, cx| {
            window.dispatch_event(
                FileDropEvent::Entered {
                    position: folder,
                    paths: ExternalPaths(["/elsewhere/c.txt".into()].into_iter().collect()),
                }
                .to_platform_input(),
                cx,
            );
        });
        vcx.run_until_parked();
        assert!(dragging(&mut vcx), "{mode}: a drop in is still offered");
        handle
            .read_with(&vcx, |shell, _| {
                let host = shell.panes[0].as_ref().unwrap();
                assert_eq!(
                    super::join::pane_spot(host, folder, &[]),
                    format!("{}/alpha", root.src()),
                    "{mode}: and still aims at the folder under it"
                );
            })
            .unwrap();
    }
}

#[gpui::test]
fn a_tab_still_drags_in_every_mode(cx: &mut TestAppContext) {
    for mode in GUARDED {
        let (backend, _requests) = crate::backend::Backend::test_channel();
        let (shell, mut cx) =
            cx.add_window_view(|_, cx| crate::state::tests::shell_with(backend, cx));
        cx.update(|window, cx| {
            shell.update(cx, |shell, cx| {
                shell.launch.settings.data = flea::jsondoc::parse(&stored(mode)).unwrap();
                shell.tab_action("tabNew", window, cx);
            })
        });
        cx.run_until_parked_with_frame();
        let tab = shell.read_with(&cx, |shell, _| {
            assert_eq!(shell.strip.tabs[0].count(), 2);
            shell.strip.bounds.get().unwrap().origin
                + point(
                    px(crate::tabs::bar::PAD_X + shell.strip.bar.tab_width(2) / 2.),
                    px(13.),
                )
        });
        press(&mut cx, tab, PLAIN);
        travel(&mut cx, tab + point(px(6.), px(0.)), PLAIN);
        shell.read_with(&cx, |shell, cx| {
            assert!(cx.has_active_drag(), "{mode}: the tab is held");
            assert!(shell.strip.bar.drag_from.is_some(), "{mode}");
        });
        release(&mut cx, tab, PLAIN);
    }
}
