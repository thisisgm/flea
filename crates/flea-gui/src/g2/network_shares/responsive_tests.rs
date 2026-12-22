//! Real modal focus, pointer targets and the painted clip at the large-text breakpoint.
use super::super::{
    dialog::Focus,
    drawing::Rect,
    input_tests::{catalog, palette},
    view::NetworkView,
};
use crate::list::Typeface;
use flea::ui_logic_network_shares::form::Protocol;
use gpui::{point, px, size, Modifiers, MouseButton, ScrollDelta, ScrollEvent, TestAppContext};

fn password_and_hint(view: &NetworkView) {
    let d = view.drawn.borrow();
    let body = d.body().unwrap();
    let field = d
        .hits
        .iter()
        .find(|(f, _)| *f == Focus::Password)
        .unwrap()
        .1;
    let hint = d
        .text
        .iter()
        .find(|t| &*t.source == view.words.password_hint.as_str())
        .unwrap();
    assert!(field.h > 42. && field.y >= body.y - 0.01);
    assert!(hint.rect.y > field.y + field.h);
    assert!(hint.rect.y + hint.rect.h <= body.y + body.h + 0.01);
    assert!((hint.clip.unwrap().h - hint.rect.h).abs() < 0.01);
}

fn thumb(view: &NetworkView) -> Rect {
    let d = view.drawn.borrow();
    let body = d.body().unwrap();
    let bar = d
        .boxes
        .iter()
        .find(|b| b.rect.x >= body.x + body.w && b.rect.h > 0. && b.rect.h < body.h)
        .unwrap();
    assert!(bar.fill.a > 0.);
    assert!(bar.rect.x + bar.rect.w < d.card.unwrap().w);
    assert!(bar.rect.y >= body.y && bar.rect.y + bar.rect.h <= body.y + body.h + 0.01);
    bar.rect
}

#[gpui::test]
fn network_invalid_host_keeps_feedback_and_focused_field_visible(cx: &mut TestAppContext) {
    let (_root, catalog) = catalog();
    let (card, cx) = cx.add_window_view(|_, cx| NetworkView::new(catalog, palette(), cx));
    cx.simulate_resize(size(px(900.), px(700.)));
    cx.update(|window, cx| {
        cx.set_reduce_motion(true);
        cx.set_global(Typeface::omarchy_default().at_base(20));
        card.update(cx, |view, cx| view.open(window, cx));
    });
    cx.simulate_keystrokes("enter");
    let mut pinned = None;
    for focus in [
        Focus::Host,
        Focus::Port,
        Focus::Path,
        Focus::Domain,
        Focus::User,
        Focus::Password,
    ] {
        if focus != Focus::Host {
            cx.simulate_keystrokes("tab");
        }
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            let view = card.read(cx);
            assert_eq!(view.model.status, Some("network.invalid_form"));
            assert_eq!(view.model.focus, focus);
            let d = view.drawn.borrow();
            let hit = |key| d.hits.iter().find(|(f, _)| *f == key).unwrap().1;
            let body = d.body().unwrap();
            let field = hit(focus);
            assert!(field.h > 42. && field.y >= body.y - 0.01);
            assert!(field.y + field.h <= body.y + body.h + 0.01);
            let error = d
                .text
                .iter()
                .find(|t| t.ink == view.palette.error_on_surface)
                .unwrap();
            assert_eq!(*pinned.get_or_insert(error.rect), error.rect);
            assert!(error.rect.y > body.y + body.h);
            assert!(error.rect.y + 2. * error.rect.h < hit(Focus::Connect).y);
            assert!(error.clip.is_none());
            let knob = thumb(view);
            assert!(knob.y + knob.h < error.rect.y);
            if focus == Focus::Password {
                password_and_hint(view);
            }
        });
    }
}

#[gpui::test]
fn network_large_form_reveals_the_keyboard_ring_and_pins_actions(cx: &mut TestAppContext) {
    let (_root, catalog) = catalog();
    let (card, cx) = cx.add_window_view(|_, cx| NetworkView::new(catalog, palette(), cx));
    cx.simulate_resize(size(px(900.), px(700.)));
    cx.update(|window, cx| {
        cx.set_reduce_motion(true);
        cx.set_global(Typeface::omarchy_default().at_base(20));
        card.update(cx, |view, cx| view.open(window, cx));
    });
    for protocol in [Protocol::Smb, Protocol::WebDav] {
        let ring = card.update(cx, |view, cx| {
            view.model.form.pick(protocol);
            view.load_input();
            view.changed(cx);
            view.model.ring()
        });
        let first = ring.iter().position(|&f| f == Focus::Host).unwrap();
        let mut actions = None;
        for i in 0..=ring.len() {
            if i != 0 {
                cx.simulate_keystrokes("tab");
            }
            cx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
                let view = card.read(cx);
                assert!(view.holds_focus(window, cx));
                let focus = ring[(first + i) % ring.len()];
                assert_eq!(view.model.focus, focus);
                let d = view.drawn.borrow();
                let bounds = d.card.unwrap();
                assert!(bounds.h <= 684. && bounds.w <= 884.);
                let hit = |key| d.hits.iter().find(|(f, _)| *f == key).unwrap().1;
                let pinned = [Focus::Discover, Focus::Cancel, Focus::Connect].map(hit);
                assert_eq!(*actions.get_or_insert(pinned), pinned);
                let body = d.body().unwrap();
                assert!(pinned.iter().all(|rect| rect.y >= body.y + body.h - 0.01));
                assert!(pinned
                    .windows(2)
                    .all(|pair| pair[0].x + pair[0].w <= pair[1].x));
                let rect = hit(focus);
                assert!(rect.x >= 0. && rect.x + rect.w <= bounds.w + 0.01);
                assert!(rect.y >= 0. && rect.y + rect.h <= bounds.h + 0.01);
                let minimum = if matches!(focus, Focus::Protocol(_)) {
                    super::protocol_well_height(view.scale)
                } else {
                    42.
                };
                assert!(
                    rect.w > 0. && rect.h + 0.01 >= minimum,
                    "clipped {focus:?}: {rect:?}"
                );
                if !matches!(focus, Focus::Discover | Focus::Cancel | Focus::Connect) {
                    assert!(rect.y >= body.y - 0.01);
                    assert!(rect.y + rect.h <= body.y + body.h + 0.01);
                }
                if focus == Focus::Host {
                    for text in [&view.words.connect, &view.model.form.port] {
                        let line = d.text.iter().find(|t| &*t.source == text.as_str()).unwrap();
                        assert_eq!(line.run.line().font_size, px(20.));
                    }
                }
                if focus == Focus::Password {
                    assert!(view.scroll > 0.);
                    password_and_hint(view);
                    let eye = hit(Focus::Eye);
                    let field = d.fields.iter().find(|(key, _)| *key == focus).unwrap().1;
                    assert!((eye.x + eye.w - field.x - field.w).abs() < 0.01);
                    assert!((rect.x + rect.w - eye.x).abs() < 0.01);
                }
            });
        }
    }
    let port = cx.update(|_, cx| {
        let view = card.read(cx);
        let d = view.drawn.borrow();
        let r = d.hits.iter().find(|(f, _)| *f == Focus::Port).unwrap().1;
        point(
            px(d.origin.0 + r.x + r.w / 2.),
            px(d.origin.1 + r.y + r.h / 2.),
        )
    });
    cx.simulate_click(port, Modifiers::none());
    assert_eq!(card.read_with(cx, |v, _| v.model.focus), Focus::Port);
    cx.simulate_keystrokes("shift-tab");
    assert_eq!(card.read_with(cx, |v, _| v.model.focus), Focus::Host);
    cx.update(|window, cx| {
        cx.set_global(Typeface::omarchy_default());
        window.refresh();
        window.draw(cx).clear(cx);
        let view = card.read(cx);
        let d = view.drawn.borrow();
        assert_eq!(d.card.unwrap().w, 499.);
        assert_eq!(
            d.hits.iter().find(|(f, _)| *f == Focus::Host).unwrap().1.h,
            30.
        );
    });
}

#[gpui::test]
fn network_body_thumb_tracks_wheel_drag_and_reverse_tab(cx: &mut TestAppContext) {
    let (_root, catalog) = catalog();
    let (card, cx) = cx.add_window_view(|_, cx| NetworkView::new(catalog, palette(), cx));
    cx.simulate_resize(size(px(900.), px(700.)));
    cx.update(|window, cx| {
        cx.set_reduce_motion(true);
        cx.set_global(Typeface::omarchy_default().at_base(20));
        card.update(cx, |view, cx| {
            view.open(window, cx);
        });
        window.refresh();
        window.draw(cx).clear(cx);
    });
    let actions = |view: &NetworkView| {
        let d = view.drawn.borrow();
        [Focus::Cancel, Focus::Connect].map(|key| d.hits.iter().find(|(f, _)| *f == key).unwrap().1)
    };
    let (start, origin, body, pinned) = card.read_with(cx, |view, _| {
        let d = view.drawn.borrow();
        assert_eq!(view.model.focus, Focus::Host);
        assert_eq!(view.scroll, 0.);
        let bar = thumb(view);
        let body = d.body().unwrap();
        assert_eq!(bar.y, body.y);
        assert!(bar.h < body.h);
        (
            bar,
            point(px(d.origin.0), px(d.origin.1)),
            body,
            actions(view),
        )
    });
    cx.simulate_event(ScrollEvent {
        position: origin + point(px(body.x + body.w / 2.), px(body.y + body.h / 2.)),
        delta: ScrollDelta::Lines(point(0., -1.)),
        modifiers: Modifiers::none(),
        touch_phase: gpui::TouchPhase::Moved,
        source: gpui::ScrollSource::Pointer,
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let after = card.read_with(cx, |view, _| {
        let bar = thumb(view);
        assert!(bar.y > start.y);
        assert_eq!(actions(view), pinned);
        bar
    });
    let grab = origin + point(px(after.x + after.w / 2.), px(after.y + after.h / 2.));
    let end = origin + point(px(after.x + after.w / 2.), px(body.y + body.h - 1.));
    cx.simulate_mouse_down(grab, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
    cx.update(|window, cx| window.draw(cx).clear(cx));
    card.read_with(cx, |view, _| {
        assert_eq!(view.model.focus, Focus::Host);
        assert!(view.drawn.borrow().bar.drag.is_none());
        let bar = thumb(view);
        assert!((bar.y + bar.h - body.y - body.h).abs() < 0.01);
        password_and_hint(view);
        assert_eq!(actions(view), pinned);
    });
    let top = origin + point(px(start.x + start.w / 2.), px(body.y + 1.));
    cx.simulate_click(top, Modifiers::none());
    assert_eq!(card.read_with(cx, |view, _| view.scroll), 0.);
    cx.simulate_keystrokes("tab tab tab tab tab tab shift-tab");
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        let view = card.read(cx);
        assert_eq!(view.model.focus, Focus::Password);
        password_and_hint(view);
        assert_eq!(actions(view), pinned);
    });
    cx.simulate_resize(size(px(900.), px(1000.)));
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        let view = card.read(cx);
        let d = view.drawn.borrow();
        assert_eq!(view.scroll, 0.);
        assert!(d.bar.view.is_none());
        let body = d.body().unwrap();
        assert!(!d.boxes.iter().any(|b| b.rect.x >= body.x + body.w));
    });
}
