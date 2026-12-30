//! The header's double click: what the pointer does between its two clicks, and where each one lands.
use super::*;
use gpui::MouseUpEvent;

fn click(vcx: &mut VisualTestContext, at: Point<Pixels>, click_count: usize) {
    vcx.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position: at,
        modifiers: Modifiers::default(),
        click_count,
        first_mouse: false,
    });
    vcx.simulate_event(MouseUpEvent {
        button: MouseButton::Left,
        position: at,
        modifiers: Modifiers::default(),
        click_count,
    });
    vcx.run_until_parked();
}

#[test]
fn a_double_click_survives_the_pointer_moving_between_its_clicks() {
    for moves in [&[][..], &[0.], &[1.], &[0., 1., 0.], &[3.]] {
        let mut cx = crate::list::bench::real_cx();
        let handle = framed(&mut cx);
        let at = chrome_at(&mut cx, handle);
        let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
        requested(&mut vcx);
        vcx.simulate_mouse_move(at, None, Modifiers::default());
        click(&mut vcx, at, 1);
        let mut end = at;
        for dx in moves {
            end = at + point(px(*dx), px(0.));
            vcx.simulate_mouse_move(end, None, Modifiers::default());
        }
        click(&mut vcx, end, 2);
        assert_eq!(requested(&mut vcx), ["toggleMaximize"], "moves {moves:?}");
        assert!(!editing(&mut cx, handle), "moves {moves:?}");
        assert_eq!(count(&mut vcx), 0, "a double click never drags the window");
    }
}

#[test]
fn both_clicks_of_the_double_click_must_land_on_the_ground() {
    let mut cx = crate::list::bench::real_cx();
    let handle = framed(&mut cx);
    let ground = chrome_at(&mut cx, handle);
    let list = control(&mut cx, handle, 5);
    let close = control(&mut cx, handle, MINIMIZE);
    let crumb = edit(&mut cx, handle, |shell, _, cx| {
        let chrome = shell.chrome.view.as_ref().unwrap().read(cx);
        let path = chrome.path.read(cx);
        let back = chrome.frame.borrow().controls[1].bounds.unwrap();
        let from = f32::from(back.right()) as usize;
        let at = |x: usize| point(px(x as f32), ground.y);
        let crumb = (from..from + 80).map(at).find(|at| !path.ground_at(*at));
        crumb.expect("the path draws a crumb")
    });
    let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
    for (first, second) in [
        (list, ground),
        (crumb, ground),
        (ground, list),
        (ground, crumb),
    ] {
        requested(&mut vcx);
        vcx.simulate_mouse_move(first, None, Modifiers::default());
        click(&mut vcx, first, 1);
        vcx.simulate_mouse_move(second, None, Modifiers::default());
        click(&mut vcx, second, 2);
        assert!(requested(&mut vcx).is_empty(), "{first:?} then {second:?}");
        vcx.simulate_keystrokes("escape");
        frame(&mut cx, handle);
    }
    // A button takes its own click; the ground after it starts over.
    click(&mut vcx, close, 1);
    assert_eq!(requested(&mut vcx), ["minimizeWindow"]);
    click(&mut vcx, ground, 2);
    assert!(requested(&mut vcx).is_empty());
}

#[test]
fn a_window_corner_press_never_moves_the_window_and_the_header_above_a_card_does() {
    let mut cx = crate::list::bench::real_cx();
    let handle = framed(&mut cx);
    let at = chrome_at(&mut cx, handle);
    let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
    travel(&mut vcx, point(px(1099.5), px(0.)), -40., 40.);
    assert_eq!(count(&mut vcx), 0, "the corner is Close");
    vcx.simulate_keystrokes("ctrl-,");
    vcx.run_until_parked();
    frame(&mut cx, handle);
    assert!(edit(&mut cx, handle, |shell, _, _| shell.settings.opened));
    travel(&mut vcx, at, 40., 0.);
    assert_eq!(count(&mut vcx), 1, "the title bar still moves the window");
    assert!(edit(&mut cx, handle, |shell, _, _| shell.settings.opened));
}

#[gpui::test]
fn header_double_click_requires_a_visible_fitted_button(cx: &mut TestAppContext) {
    use crate::window::{
        dispatch::test_shell::land,
        window_controls::tests::{buttons, controls, decorate, draw, mounted},
    };

    for (mode, width, visible) in [("auto", 400., 0), ("never", 400., 0), ("auto", 440., 1)] {
        let display = format!(r#""windowControls":"{mode}","textSize":{{"mode":20}}"#);
        let (shell, mut cx) = mounted(cx, &display, "list");
        land(&shell, &mut cx, "/files", Vec::new(), 1);
        cx.simulate_resize(size(px(width), px(720.)));
        decorate(&mut cx, CLIENT);
        draw(&mut cx);
        assert_eq!(buttons(&shell, &mut cx).len(), visible, "{mode} at {width}");
        // At 440 px the Sidebar target starts at x=1. Its trailing gap is bare header.
        let at = point(px(if visible == 0 { 1. } else { 26. }), px(15.));
        let slots = controls(&shell, &mut cx);
        assert!(
            slots.iter().all(|(_, bounds)| !bounds.contains(&at)),
            "{mode} at {width}: {at:?} meets {slots:?}"
        );
        cx.simulate_mouse_move(at, None, Modifiers::default());
        click(&mut cx, at, 1);
        click(&mut cx, at, 2);
        let expected: Vec<_> = (visible > 0)
            .then_some("toggleMaximize")
            .into_iter()
            .collect();
        assert_eq!(requested(&mut cx), expected, "{mode} at {width}");
        shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
    }
}
