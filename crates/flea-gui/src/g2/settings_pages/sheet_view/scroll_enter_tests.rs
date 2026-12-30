use super::super::palette_layout_tests::{mounted, palette, test_app};
use super::super::Request;
use crate::g2::settings_pages::scroll_tests::{draw, send};
use flea::ui_logic_settings_pages::sheet::Decision;
use gpui::{point, px, KeyDownEvent, Keystroke, ScrollDelta, TouchPhase};
use std::{cell::Cell, rc::Rc};

fn assert_wheel_enter_reveals(base: u32, height: f32, delta: f32, key: &'static str, visible: f32) {
    let mut app = test_app();
    let (view, mut cx) = mounted(&mut app, palette(), 560., height, base);
    let closed = Rc::new(Cell::new(false));
    let _subscription = cx.update(|_, cx| {
        let closed = Rc::clone(&closed);
        cx.subscribe(&view, move |_, request, _| {
            if *request == Request::Close {
                closed.set(true);
            }
        })
    });
    let action = if delta > 0. {
        cx.simulate_keystrokes("pagedown down");
        draw(&mut cx);
        "focusPrevious"
    } else {
        "goHome"
    };
    let (body, cursor) = view.read_with(&cx, |view, _| {
        let cursor = view.sheet.cursor;
        let row = &view.sheet.ranked[cursor];
        assert_eq!(row.action, action);
        assert!(!row.disabled);
        (view.probe.bounds("body").unwrap(), cursor)
    });
    send(
        &mut cx,
        body.center(),
        ScrollDelta::Pixels(point(px(0.), px(delta))),
        TouchPhase::Moved,
    );
    draw(&mut cx);
    view.read_with(&cx, |view, _| {
        let row = view.probe.bounds("palette-selected").unwrap();
        assert_eq!(
            row.bottom().min(body.bottom()) - row.top().max(body.top()),
            px(visible)
        );
    });

    cx.simulate_keystrokes(key);
    draw(&mut cx);
    view.read_with(&cx, |view, _| {
        assert_eq!(view.sheet.decided, None, "first {key} must only reveal");
        assert_eq!(view.sheet.cursor, cursor);
        let row = view.probe.bounds("palette-selected").expect("revealed row");
        assert!(row.top() >= body.top() && row.bottom() <= body.bottom());
    });
    assert!(!closed.get());

    cx.simulate_event(KeyDownEvent {
        keystroke: Keystroke::parse(key).unwrap(),
        is_held: true,
        prefer_character_input: false,
    });
    assert!(!closed.get());
    view.read_with(&cx, |view, _| assert_eq!(view.sheet.decided, None));

    cx.simulate_keystrokes(key);
    assert!(closed.get());
    view.read_with(&cx, |view, _| {
        assert_eq!(
            view.sheet.decided,
            Some(Decision::Action {
                action: action.into(),
            })
        );
    });
}

#[test]
fn wheel_enter_reveals_top_caption_at_base_14() {
    assert_wheel_enter_reveals(14, 720., -102., "enter", 11.);
}

#[test]
fn wheel_enter_reveals_top_caption_at_base_20() {
    assert_wheel_enter_reveals(20, 510., -108., "enter", 9.);
}

#[test]
fn wheel_enter_reveals_bottom_caption_at_base_20() {
    assert_wheel_enter_reveals(20, 510., 28.8, "enter", 9.);
}

#[test]
fn wheel_enter_with_shift_reveals_hidden_caption() {
    assert_wheel_enter_reveals(14, 720., 36., "shift-enter", 2.);
}

#[test]
fn wheel_enter_with_alt_reveals_hidden_caption() {
    assert_wheel_enter_reveals(14, 720., 36., "alt-enter", 2.);
}
