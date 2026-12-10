use super::*;
use crate::g2::quick_look_overlay::{Body, Control, Event, Subject};
use flea::ui_logic_preview_core::{kinds::State, rect::Shape};
use gpui::{accesskit::Node, div, Element, InteractiveElement, TestAppContext};
use std::{cell::RefCell, rc::Rc, sync::Arc};

fn subject(name: &str) -> Subject {
    Subject {
        name: name.into(),
        hidden: false,
        icon: "text-plain".into(),
        mode: 0o100644,
        state: State::Error,
        shape: Shape::unknown(State::Error),
        body: Body::CannotShow {
            sentence: "Cannot show preview".into(),
            error: true,
            controls: vec![
                Control {
                    glyph: Glyph::Maximize,
                    enabled: true,
                },
                Control {
                    glyph: Glyph::Plus,
                    enabled: true,
                },
            ],
        },
    }
}

#[gpui::test]
fn quick_look_accessibility_advertises_and_executes_only_supported_clicks(cx: &mut TestAppContext) {
    let (look, cx) =
        cx.add_window_view(|_, _| QuickLook::new(Arc::new(crate::test_catalogs::english())));
    let events = Rc::new(RefCell::new(Vec::new()));
    let _subscription = look.update(cx, |look, cx| {
        look.open(subject("first"), true, cx);
        let observed = events.clone();
        cx.subscribe_self(move |_, event: &Event, _| observed.borrow_mut().push(*event))
    });
    look.update(cx, |look, cx| {
        let generation = look.chrome_generation;
        for (hit, label, clickable) in [
            (Hit::Control(0), "Maximize", true),
            (Hit::Control(1), "Zoom in", false),
            (Hit::OpenWith, "Open with", false),
            (Hit::Close, "Close", true),
        ] {
            let control =
                accessible_control(div().id("test"), Some(hit), label.into(), false, look, cx);
            let mut node = Node::new(control.a11y_role().expect("named chrome button"));
            control.write_a11y_info(&mut node);
            assert_eq!(node.label(), Some(label));
            assert_eq!(node.supports_action(Action::Click), clickable, "{label}");
        }

        assert!(!look.expanded);
        look.activate_accessible_chrome(generation, Hit::Control(1), "Zoom in", cx);
        look.activate_accessible_chrome(generation, Hit::OpenWith, "Open with", cx);
        assert!(!look.expanded);
        assert!(look.subject().is_some());
        look.activate_accessible_chrome(generation, Hit::Control(0), "Maximize", cx);
        assert!(look.expanded);
        look.activate_accessible_chrome(generation, Hit::Close, "Close", cx);
        assert!(look.subject().is_none());
        look.activate_accessible_chrome(generation, Hit::Close, "Close", cx);
        assert!(look.subject().is_none());
    });
    cx.run_until_parked();
    assert_eq!(*events.borrow(), [Event::Closed]);
}

#[gpui::test]
fn quick_look_accessibility_refuses_a_saved_click_after_subject_replacement(
    cx: &mut TestAppContext,
) {
    let (look, cx) =
        cx.add_window_view(|_, _| QuickLook::new(Arc::new(crate::test_catalogs::english())));
    look.update(cx, |look, cx| {
        look.open(subject("first"), true, cx);
        let saved = look.chrome_generation;
        look.open(subject("replacement"), true, cx);
        let current = look.chrome_generation;
        assert_ne!(saved, current);
        assert!(look.is_revealed());
        look.activate_accessible_chrome(saved, Hit::Close, "Close", cx);
        assert_eq!(look.subject().unwrap().name, "replacement");
        look.activate_accessible_chrome(current, Hit::Close, "Close", cx);
        assert!(look.subject().is_none());
    });
}
