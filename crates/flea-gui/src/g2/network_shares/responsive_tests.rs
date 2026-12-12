//! Real modal focus, pointer targets and the painted clip at the large-text breakpoint.
use super::super::{
    dialog::Focus,
    input_tests::{catalog, palette},
    view::NetworkView,
};
use crate::list::Typeface;
use flea::ui_logic_network_shares::form::Protocol;
use gpui::{point, px, size, Modifiers, TestAppContext};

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
    for (protocol, installed) in [(Protocol::Smb, true), (Protocol::WebDav, false)] {
        let ring = card.update(cx, |view, cx| {
            view.model.form.pick(protocol);
            view.model.dropbox_installed = installed;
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
                let pinned = (hit(Focus::Cancel), hit(Focus::Connect));
                assert_eq!(*actions.get_or_insert(pinned), pinned);
                let body = d.body().unwrap();
                assert!(pinned.0.y >= body.y + body.h - 0.01);
                let rect = hit(focus);
                assert!(rect.x >= 0. && rect.x + rect.w <= bounds.w + 0.01);
                assert!(rect.y >= 0. && rect.y + rect.h <= bounds.h + 0.01);
                assert!(rect.w > 0. && rect.h > 42., "clipped {focus:?}: {rect:?}");
                if !matches!(focus, Focus::Cancel | Focus::Connect | Focus::Dropbox) {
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
                    let eye = hit(Focus::Eye);
                    assert!((eye.x + eye.w - rect.x - rect.w).abs() < 0.01);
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
