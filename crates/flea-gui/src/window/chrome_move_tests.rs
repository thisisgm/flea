//! Chrome gestures run through a mounted Root; only the unsupported test compositor handoff is observed.
use crate::{
    backend::Backend,
    path::chrome::{CLOSE, FULLSCREEN, MAXIMIZE, MINIMIZE},
    state::{tests::shell_with, Shell},
    window::{
        root::Root,
        startup::View,
        window_controls::tests::{requested, CLIENT},
    },
};
use gpui::{
    point, px, size, App, AppContext, Context, Decorations, Global, Modifiers, MouseButton,
    MouseDownEvent, Pixels, Point, TestAppContext, VisualTestContext, Window, WindowHandle,
};
use std::cell::Cell;

#[derive(Default)]
struct Moves(Cell<usize>);
impl Global for Moves {}

pub(super) fn record(cx: &App) {
    if let Some(moves) = cx.try_global::<Moves>() {
        moves.0.set(moves.0.get() + 1);
    }
}

type Handle = WindowHandle<Root>;

fn open(cx: &mut TestAppContext) -> Handle {
    cx.update(|cx| cx.set_global(Moves::default()));
    let (backend, _) = Backend::test_channel();
    let handle = cx.open_window(size(px(1100.), px(700.)), |window, cx| Root {
        shell: cx.new(|cx| {
            let mut shell = shell_with(backend, cx);
            shell.panes[0].as_mut().unwrap().backend = None;
            shell.view = View::List;
            window.focus(&shell.focus, cx);
            shell
        }),
    });
    frame(cx, handle);
    handle
}

fn edit<R>(
    cx: &mut TestAppContext,
    handle: Handle,
    change: impl FnOnce(&mut Shell, &mut Window, &mut Context<Shell>) -> R,
) -> R {
    handle
        .update(cx, |root, window, cx| {
            root.shell.update(cx, |shell, cx| change(shell, window, cx))
        })
        .unwrap()
}

fn frame(cx: &mut TestAppContext, handle: Handle) {
    cx.update_window(handle.into(), |_, window, cx| {
        window.refresh();
        window.draw(cx);
    })
    .unwrap();
}

fn count(vcx: &mut VisualTestContext) -> usize {
    vcx.update(|_, cx| cx.global::<Moves>().0.get())
}

fn travel(vcx: &mut VisualTestContext, at: Point<Pixels>, dx: f32, dy: f32) {
    let end = at + point(px(dx), px(dy));
    vcx.simulate_mouse_move(at, None, Modifiers::default());
    vcx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    vcx.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::default());
    vcx.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
}

/// A point on the chrome row, level with its buttons, away from every control.
fn chrome_at(cx: &mut TestAppContext, handle: Handle) -> Point<Pixels> {
    point(px(500.), control(cx, handle, 0).y)
}

fn control(cx: &mut TestAppContext, handle: Handle, index: usize) -> Point<Pixels> {
    edit(cx, handle, |shell, _, cx| {
        shell
            .chrome
            .view
            .as_ref()
            .unwrap()
            .read(cx)
            .frame
            .borrow()
            .controls[index]
            .bounds
            .unwrap()
            .center()
    })
}

#[test]
fn pb_drag4_chrome_starts_one_system_move_after_four_pixels() {
    let mut cx = crate::list::bench::real_cx();
    let handle = open(&mut cx);
    let at = chrome_at(&mut cx, handle);
    let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
    travel(&mut vcx, at, 4., 0.);
    assert_eq!(count(&mut vcx), 0, "a click stays a click at the threshold");
    // One click on the address ground opens the editor; closing it leaves the chrome movable again.
    assert!(edit(&mut cx, handle, |shell, _, cx| {
        let chrome = shell.chrome.view.as_ref().unwrap().read(cx);
        chrome.path.read(cx).editing()
    }));
    vcx.simulate_keystrokes("escape");
    frame(&mut cx, handle);
    vcx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    for dx in [5., 8., 100.] {
        vcx.simulate_mouse_move(
            at + point(px(dx), px(0.)),
            Some(MouseButton::Left),
            Modifiers::default(),
        );
    }
    assert_eq!(count(&mut vcx), 1, "one compositor request per gesture");
    vcx.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
    assert!(!edit(&mut cx, handle, |shell, _, cx| {
        let chrome = shell.chrome.view.as_ref().unwrap().read(cx);
        chrome.path.read(cx).editing()
    }));
    travel(&mut vcx, at, 0., 5.);
    assert_eq!(count(&mut vcx), 2, "vertical travel also moves the window");
}

#[test]
fn pb_drag4_inert_address_waits_for_release_and_discards_a_drag() {
    let mut cx = crate::list::bench::real_cx();
    let handle = open(&mut cx);
    let at = chrome_at(&mut cx, handle);
    let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
    vcx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    assert!(
        !edit(&mut cx, handle, |shell, _, cx| {
            let chrome = shell.chrome.view.as_ref().unwrap().read(cx);
            chrome.path.read(cx).editing()
        }),
        "a press alone must not open the editor"
    );
    vcx.simulate_mouse_move(
        at + point(px(5.), px(0.)),
        Some(MouseButton::Left),
        Modifiers::default(),
    );
    // Returning inside the threshold must not revive the tap the move took.
    vcx.simulate_mouse_move(at, Some(MouseButton::Left), Modifiers::default());
    vcx.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
    assert_eq!(count(&mut vcx), 1);
    assert!(!edit(&mut cx, handle, |shell, _, cx| {
        let chrome = shell.chrome.view.as_ref().unwrap().read(cx);
        chrome.path.read(cx).editing()
    }));
    travel(&mut vcx, at, 3., 3.);
    assert_eq!(
        count(&mut vcx),
        1,
        "a tap stays inside four pixels on both axes"
    );
    assert!(edit(&mut cx, handle, |shell, _, cx| {
        let chrome = shell.chrome.view.as_ref().unwrap().read(cx);
        chrome.path.read(cx).editing()
    }));
}

#[test]
fn pb_drag4_button_click_survives_slop_but_move_cancels_its_action() {
    let mut cx = crate::list::bench::real_cx();
    let handle = open(&mut cx);
    let grid = control(&mut cx, handle, 7);
    let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
    travel(&mut vcx, grid, 5., 0.);
    assert_eq!(count(&mut vcx), 1);
    assert_eq!(edit(&mut cx, handle, |shell, _, _| shell.view), View::List);
    travel(&mut vcx, grid, 3., 0.);
    assert_eq!(count(&mut vcx), 1);
    assert_eq!(edit(&mut cx, handle, |shell, _, _| shell.view), View::Grid);
}

#[test]
fn pb_drag4_path_editor_and_covered_chrome_disable_system_move() {
    let mut cx = crate::list::bench::real_cx();
    let handle = open(&mut cx);
    let at = chrome_at(&mut cx, handle);
    let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
    vcx.simulate_keystrokes("ctrl-l");
    assert!(edit(&mut cx, handle, |shell, _, cx| {
        let chrome = shell.chrome.view.as_ref().unwrap().read(cx);
        chrome.path.read(cx).editing()
    }));
    travel(&mut vcx, at, 40., 0.);
    assert_eq!(count(&mut vcx), 0, "the editor selects text");
    vcx.simulate_keystrokes("escape");
    frame(&mut cx, handle);
    travel(&mut vcx, at, 40., 0.);
    assert_eq!(
        count(&mut vcx),
        1,
        "a closed editor leaves the chrome movable"
    );
    let settings = control(&mut cx, handle, 9);
    vcx.simulate_mouse_down(settings, MouseButton::Left, Modifiers::default());
    vcx.simulate_mouse_up(settings, MouseButton::Left, Modifiers::default());
    vcx.run_until_parked();
    assert!(edit(&mut cx, handle, |shell, _, cx| shell
        .card_holds_keyboard(cx)));
    travel(&mut vcx, at, 40., 0.);
    assert_eq!(count(&mut vcx), 1, "covered chrome cannot move the window");
}

#[test]
fn pb_drag4_only_a_left_press_starting_on_chrome_can_move() {
    let mut cx = crate::list::bench::real_cx();
    let handle = open(&mut cx);
    let chrome = chrome_at(&mut cx, handle);
    let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
    vcx.simulate_mouse_down(chrome, MouseButton::Right, Modifiers::default());
    vcx.simulate_mouse_move(
        chrome + point(px(40.), px(0.)),
        Some(MouseButton::Right),
        Modifiers::default(),
    );
    vcx.simulate_mouse_up(chrome, MouseButton::Right, Modifiers::default());
    travel(&mut vcx, point(px(500.), px(100.)), 40., -88.);
    assert_eq!(
        count(&mut vcx),
        0,
        "entering chrome with a held press is not a title drag"
    );
    travel(&mut vcx, chrome, 5., 0.);
    assert_eq!(count(&mut vcx), 1, "a new eligible press still works");
}

#[test]
fn jobs_browse_chrome_click_and_move_respect_the_card_frame() {
    let mut cx = crate::list::bench::real_cx();
    let handle = open(&mut cx);
    let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
    vcx.simulate_resize(size(px(1100.), px(96.)));
    edit(&mut cx, handle, |shell, window, cx| {
        shell.receive(
            0,
            crate::backend::Event::Operations(
                r#"{"t":"jobs","jobs":[{"id":13,"kind":"copy","head":"Copying a.bin","state":"running"},{"id":14,"kind":"copy","head":"Copying b.bin","state":"waiting"}]}"#.into(),
            ),
            window,
            cx,
        );
    });
    vcx.advance_clock(std::time::Duration::from_millis(150));
    vcx.run_until_parked_with_frame();
    frame(&mut cx, handle);
    let grid = control(&mut cx, handle, 7);
    let beside = chrome_at(&mut cx, handle);
    let jobs = vcx.debug_bounds("op1-jobs").unwrap();
    assert!(jobs.contains(&grid) && !jobs.contains(&beside));
    travel(&mut vcx, grid, 0., 0.);
    assert_eq!(edit(&mut cx, handle, |shell, _, _| shell.view), View::List);
    travel(&mut vcx, grid, 5., 0.);
    assert_eq!(count(&mut vcx), 0, "card presses cannot move the window");
    travel(&mut vcx, beside, 5., 0.);
    assert_eq!(count(&mut vcx), 1, "exposed chrome can move the window");

    vcx.simulate_resize(size(px(1100.), px(700.)));
    frame(&mut cx, handle);
    let grid = control(&mut cx, handle, 7);
    assert!(!vcx.debug_bounds("op1-jobs").unwrap().contains(&grid));
    travel(&mut vcx, grid, 0., 0.);
    assert_eq!(edit(&mut cx, handle, |shell, _, _| shell.view), View::Grid);
}

/// The same window framing itself on a floating desktop, with its own buttons drawn.
fn framed(cx: &mut TestAppContext) -> Handle {
    let handle = open(cx);
    edit(cx, handle, |shell, _, _| {
        shell.chrome.window_controls.desktop =
            Some(crate::window::window_controls::Desktop::Floating);
    });
    cx.platform()
        .window(handle.into())
        .unwrap()
        .simulate_decorations_change(CLIENT);
    cx.run_until_parked();
    frame(cx, handle);
    handle
}

fn editing(cx: &mut TestAppContext, handle: Handle) -> bool {
    edit(cx, handle, |shell, _, cx| {
        let chrome = shell.chrome.view.as_ref().unwrap().read(cx);
        chrome.path.read(cx).editing()
    })
}

fn double_click(vcx: &mut VisualTestContext, at: Point<Pixels>) {
    for click_count in [1, 2] {
        vcx.simulate_event(MouseDownEvent {
            button: MouseButton::Left,
            position: at,
            modifiers: Modifiers::default(),
            click_count,
            first_mouse: false,
        });
        vcx.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
    }
}

#[test]
fn a_window_button_is_never_a_handle_and_the_ground_beside_it_still_is() {
    let mut cx = crate::list::bench::real_cx();
    let handle = framed(&mut cx);
    let at = chrome_at(&mut cx, handle);
    let buttons =
        [MINIMIZE, MAXIMIZE, FULLSCREEN, CLOSE].map(|index| control(&mut cx, handle, index));
    let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
    requested(&mut vcx);
    for button in buttons {
        travel(&mut vcx, button, -60., 40.);
    }
    assert_eq!(
        count(&mut vcx),
        0,
        "a press on a button never moves the window"
    );
    assert!(
        requested(&mut vcx).is_empty(),
        "a press dragged off a button does nothing"
    );
    travel(&mut vcx, at, 40., 0.);
    assert_eq!(count(&mut vcx), 1);
}

#[test]
fn a_double_click_on_the_header_ground_maximizes_only_beside_the_buttons() {
    let mut cx = crate::list::bench::real_cx();
    let handle = framed(&mut cx);
    let (at, grid) = (chrome_at(&mut cx, handle), control(&mut cx, handle, 7));
    let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
    requested(&mut vcx);
    double_click(&mut vcx, at);
    assert_eq!(requested(&mut vcx), ["toggleMaximize"]);
    assert!(
        !editing(&mut cx, handle),
        "the first click's editor is taken back"
    );
    assert_eq!(count(&mut vcx), 0);
    double_click(&mut vcx, grid);
    assert!(
        requested(&mut vcx).is_empty(),
        "a control keeps its own clicks"
    );
    // Under a desktop titlebar the header behaves as it always has.
    cx.platform()
        .window(handle.into())
        .unwrap()
        .simulate_decorations_change(Decorations::Server);
    cx.run_until_parked();
    frame(&mut cx, handle);
    double_click(&mut vcx, at);
    assert!(requested(&mut vcx).is_empty());
    assert!(editing(&mut cx, handle));
}

#[path = "chrome_move_click_tests.rs"]
mod clicks;
