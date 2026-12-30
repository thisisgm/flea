//! Pointer interruption and reduced-motion contracts through the live chrome handlers.
use crate::path::{
    chrome::{ChromeView, Control, Inputs},
    suggestions::Unranked,
    view::PathView,
};
use gpui::{
    point, px, AppContext, Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext,
};
use std::{cell::RefCell, rc::Rc, time::Duration};

pub(super) fn open(cx: &mut TestAppContext) -> (Entity<ChromeView>, VisualTestContext) {
    let (chrome, cx) = cx.add_window_view(|_, cx| {
        let path = cx.new(|cx| PathView::new(Default::default(), Box::new(Unranked), cx));
        ChromeView::new(
            path,
            Inputs {
                view: super::startup::View::List,
                preview: None,
                sidebar: None,
                back: false,
                up: true,
                filter: true,
                sort: true,
                covered: false,
                live: true,
                shaded: false,
                corner: 0.,
                window: None,
            },
            cx,
        )
    });
    cx.simulate_resize(gpui::size(px(1100.), px(30.)));
    cx.run_until_parked_with_frame();
    (chrome, cx)
}

pub(super) fn control(chrome: &Entity<ChromeView>, cx: &VisualTestContext) -> Control {
    chrome.read_with(cx, |view, _| view.frame.borrow().controls[2])
}

pub(super) fn down(cx: &mut VisualTestContext, at: gpui::Point<gpui::Pixels>) {
    cx.simulate_event(gpui::MouseDownEvent {
        position: at,
        button: MouseButton::Left,
        click_count: 1,
        modifiers: Modifiers::none(),
        first_mouse: false,
    });
    cx.run_until_parked_with_frame();
}

#[test]
fn review_u07_press_and_release_snap_the_pressed_state() {
    let mut control = Control::default();
    control.set_pressed(true);
    assert!(control.pressed);
    control.set_pressed(false);
    assert!(!control.pressed);
}

#[gpui::test]
fn u07_drag_off_back_and_outside_release_cannot_reactivate_a_canceled_tap(cx: &mut TestAppContext) {
    let (chrome, mut cx) = open(cx);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let _events = cx.update(|_, cx| {
        let seen = seen.clone();
        cx.subscribe(&chrome, move |_, action: &&'static str, _| {
            seen.borrow_mut().push(*action)
        })
    });
    let at = control(&chrome, &cx).bounds.unwrap().center();
    let outside = point(px(2.), px(26.));
    cx.simulate_mouse_move(at, None, Modifiers::none());
    down(&mut cx, at);
    assert!(control(&chrome, &cx).pressed);
    cx.simulate_mouse_move(outside, Some(MouseButton::Left), Modifiers::none());
    cx.run_until_parked();
    let off = control(&chrome, &cx);
    assert!(!off.pointer_down && !off.pressed && !off.hovered);
    cx.simulate_mouse_move(at, Some(MouseButton::Left), Modifiers::none());
    cx.run_until_parked_with_frame();
    let back = control(&chrome, &cx);
    assert!(!back.pointer_down && !back.pressed && back.hovered);
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    cx.run_until_parked_with_frame();
    assert!(seen.borrow().is_empty());
    down(&mut cx, at);
    let up = chrome.read_with(&cx, |view, _| {
        view.frame.borrow().controls[1].bounds.unwrap().center()
    });
    cx.simulate_mouse_move(up, Some(MouseButton::Left), Modifiers::none());
    cx.run_until_parked_with_frame();
    assert!(!chrome.read_with(&cx, |view, _| view.frame.borrow().controls[1].pressed));
    cx.simulate_mouse_up(up, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert!(!control(&chrome, &cx).pointer_down);
    cx.simulate_mouse_move(at, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert!(!control(&chrome, &cx).pressed);
    assert!(
        seen.borrow().is_empty(),
        "no activation after an outside release or a foreign press"
    );
}

#[gpui::test]
fn u07_disabling_or_hiding_a_held_control_retires_the_gesture(cx: &mut TestAppContext) {
    let (chrome, mut cx) = open(cx);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let _events = cx.update(|_, cx| {
        let seen = seen.clone();
        cx.subscribe(&chrome, move |_, action: &&'static str, _| {
            seen.borrow_mut().push(*action)
        })
    });
    let at = control(&chrome, &cx).bounds.unwrap().center();
    cx.simulate_mouse_move(at, None, Modifiers::none());
    down(&mut cx, at);
    cx.advance_clock(Duration::from_millis(20));
    chrome.update(&mut cx, |view, cx| {
        view.inputs.live = false;
        cx.notify();
    });
    cx.run_until_parked_with_frame();
    let disabled = control(&chrome, &cx);
    assert!(!disabled.hovered && !disabled.pressed && !disabled.pointer_down);
    chrome.update(&mut cx, |view, cx| {
        view.inputs.live = true;
        cx.notify();
    });
    cx.run_until_parked_with_frame();
    assert!(control(&chrome, &cx).hovered);
    assert!(!control(&chrome, &cx).pressed);
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert!(seen.borrow().is_empty());
    down(&mut cx, at);
    // A narrow Grid toolbar gives Search up to the path.
    let wide = cx.update(|window, _| window.viewport_size());
    cx.simulate_resize(gpui::size(px(350.), wide.height));
    chrome.update(&mut cx, |view, cx| {
        view.inputs.view = super::startup::View::Grid;
        cx.notify();
    });
    cx.run_until_parked_with_frame();
    let hidden = control(&chrome, &cx);
    assert!(!hidden.visible && !hidden.hovered && !hidden.pressed && !hidden.pointer_down);
    cx.simulate_resize(wide);
    chrome.update(&mut cx, |view, cx| {
        view.inputs.view = super::startup::View::List;
        cx.notify();
    });
    cx.run_until_parked_with_frame();
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert!(seen.borrow().is_empty());
}

#[gpui::test]
fn u07_live_press_release_and_repress_paint_on_frame_one(cx: &mut TestAppContext) {
    for reduced in [false, true] {
        cx.update(|cx| cx.set_reduce_motion(reduced));
        let (chrome, mut cx) = open(cx);
        let rest = control(&chrome, &cx).mark_drawn.unwrap();
        let at = control(&chrome, &cx).bounds.unwrap().center();
        cx.simulate_mouse_move(at, None, Modifiers::none());
        for _ in 0..2 {
            down(&mut cx, at);
            assert_eq!(control(&chrome, &cx).mark_drawn, Some(rest));
            cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
            cx.run_until_parked();
            assert_eq!(control(&chrome, &cx).mark_drawn, Some(rest));
        }
    }
}

#[gpui::test]
fn review_u07_hover_clears_when_chrome_stops_taking_input(cx: &mut TestAppContext) {
    use crate::path::{
        chrome::{ChromeView, Inputs},
        suggestions::Unranked,
        view::PathView,
    };
    use gpui::AppContext;
    let (chrome, mut cx) = cx.add_window_view(|_, cx| {
        let path = cx.new(|cx| PathView::new(Default::default(), Box::new(Unranked), cx));
        ChromeView::new(
            path,
            Inputs {
                view: super::startup::View::List,
                preview: None,
                sidebar: None,
                back: false,
                up: true,
                filter: true,
                sort: true,
                covered: false,
                live: true,
                shaded: false,
                corner: 0.,
                window: None,
            },
            cx,
        )
    });
    cx.simulate_resize(gpui::size(px(1100.), px(30.)));
    cx.run_until_parked_with_frame();
    let at = chrome.read_with(&cx, |view, _| {
        view.frame.borrow().controls[2].bounds.unwrap().center()
    });
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.run_until_parked_with_frame();
    assert!(chrome.read_with(&cx, |view, _| view.frame.borrow().controls[2].hovered));
    chrome.update(&mut cx, |view, cx| {
        view.inputs.live = false;
        cx.notify();
    });
    cx.run_until_parked_with_frame();
    assert!(
        !chrome.read_with(&cx, |view, _| view.frame.borrow().controls[2].hovered),
        "inputLive=false must retire an existing hover without another pointer move"
    );
}

#[gpui::test]
fn toolbar_reduced_motion_paints_distinct_hover_and_press_inside_the_slot(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let (chrome, mut cx) = open(cx);
    let slot = control(&chrome, &cx).bounds.unwrap();
    let at = slot.center();
    let theme = crate::palette::Theme::default();
    let [_, hover, press, _] =
        crate::controls::Colors::for_theme(theme, theme.background, theme.foreground).secondary;
    assert_ne!(hover, press);
    let fills = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx);
            let bounds = slot.scale(window.scale_factor());
            window
                .painted_quads()
                .iter()
                .filter_map(|quad| {
                    let ink = quad.background.as_solid()?;
                    // At some sizes the ring occupies the full slot width.
                    (quad.bounds.left() >= bounds.left()
                        && quad.bounds.right() <= bounds.right()
                        && quad.bounds.top() >= bounds.top()
                        && quad.bounds.bottom() <= bounds.bottom()
                        && (ink == hover || ink == press))
                        .then_some(ink)
                })
                .collect::<Vec<_>>()
        })
    };
    assert!(fills(&mut cx).is_empty());
    cx.simulate_mouse_move(at, None, Modifiers::none());
    assert_eq!(fills(&mut cx), [hover]);
    down(&mut cx, at);
    assert_eq!(fills(&mut cx), [press]);
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    assert_eq!(fills(&mut cx), [hover]);
    chrome.update(&mut cx, |view, cx| {
        view.inputs.live = false;
        cx.notify();
    });
    assert!(fills(&mut cx).is_empty());
}
