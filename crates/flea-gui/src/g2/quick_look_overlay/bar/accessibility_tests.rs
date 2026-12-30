use super::*;
use crate::g2::quick_look_overlay::{Body, Control, Event, Subject};
use flea::ui_logic_preview_core::{kinds::State, rect::Shape};
use gpui::{accesskit::Node, div, px, Element, InteractiveElement, TestAppContext};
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

#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires a native window and an enabled private AT-SPI session"]
fn quick_look_accessibility_rendered_bar_advertises_only_supported_clicks() {
    use flea::jsondoc::{self, Json};
    use gpui::{AnyWindowHandle, AppContext, WindowOptions};
    use std::time::{Duration, Instant};

    let tree = Rc::new(RefCell::new(None));
    let captured = tree.clone();
    gpui_platform::application().run(move |cx| {
        let opening = cx.open_window(
            WindowOptions {
                focus: false,
                ..Default::default()
            },
            |_, cx| {
                cx.new(|cx| {
                    let mut look = QuickLook::new(Arc::new(crate::test_catalogs::english()));
                    look.open(subject("first"), true, cx);
                    look
                })
            },
        );
        cx.spawn(async move |cx| {
            let window = AnyWindowHandle::from(opening.await.expect("native Quick Look window"));
            let deadline = Instant::now() + Duration::from_secs(5);
            while Instant::now() < deadline {
                if let Ok(Some(tree)) = window.update(cx, |_, window, cx| {
                    window.refresh();
                    window.draw(cx);
                    window.debug_a11y_tree_json()
                }) {
                    *captured.borrow_mut() = Some(tree);
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(10))
                    .await;
            }
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
    let tree = tree.borrow();
    let tree = tree.as_deref().expect("AT-SPI did not activate AccessKit");

    // Sample tree entry: {"nodes":{"a":{"aria":{"label":"Close","on_action":["Click"],"role":"Button"}}}}
    let tree = jsondoc::parse(tree).expect("AccessKit tree JSON");
    let nodes = tree
        .get("nodes")
        .and_then(Json::as_object)
        .expect("AccessKit nodes");
    for (label, clickable) in [("Close", true), ("Expand", true), ("Zoom in", false)] {
        let aria = nodes
            .iter()
            .filter_map(|(_, node)| node.get("aria"))
            .find(|aria| aria.get("label").and_then(Json::as_str) == Some(label))
            .unwrap_or_else(|| panic!("missing rendered {label} button"));
        assert_eq!(aria.get("role").and_then(Json::as_str), Some("Button"));
        let advertises_click =
            aria.get("on_action")
                .and_then(Json::as_array)
                .is_some_and(|actions| {
                    actions
                        .iter()
                        .any(|action| action.as_str() == Some("Click"))
                });
        assert_eq!(advertises_click, clickable, "rendered {label} Click");
    }
}

#[gpui::test]
fn quick_look_accessibility_advertises_and_executes_only_supported_clicks(cx: &mut TestAppContext) {
    let (look, mut cx) =
        cx.add_window_view(|_, _| QuickLook::new(Arc::new(crate::test_catalogs::english())));
    let events = Rc::new(RefCell::new(Vec::new()));
    let _subscription = look.update(&mut cx, |look, cx| {
        look.open(subject("first"), true, cx);
        let observed = events.clone();
        cx.subscribe_self(move |_, event: &Event, _| observed.borrow_mut().push(*event))
    });
    look.update(&mut cx, |look, cx| {
        let generation = look.chrome_generation;
        for (hit, label, clickable) in [
            (Hit::Control(0), "Maximize", true),
            (Hit::Control(1), "Zoom in", false),
            (Hit::OpenWith, "Open with", false),
            (Hit::Close, "Close", true),
        ] {
            let control = accessible_control(
                div().id("test"),
                Some(hit),
                label.into(),
                false,
                None,
                look,
                cx,
            );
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
    let (look, mut cx) =
        cx.add_window_view(|_, _| QuickLook::new(Arc::new(crate::test_catalogs::english())));
    look.update(&mut cx, |look, cx| {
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

#[gpui::test]
fn compact_hit_floor_quick_look_close(cx: &mut TestAppContext) {
    let (look, mut cx) =
        cx.add_window_view(|_, _| QuickLook::new(Arc::new(crate::test_catalogs::english())));
    cx.simulate_resize(gpui::size(px(1000.), px(800.)));
    for body in [9, 10, 12] {
        cx.update(|window, cx| {
            cx.set_global(crate::list::Typeface::omarchy_default().at_base(body));
            look.update(cx, |look, cx| look.open(subject("document"), true, cx));
            window.refresh();
            window.draw(cx);
        });
        assert_eq!(look.read_with(&cx, |view, _| view.scale.body), body as f32);
        let bar = cx.debug_bounds("pv1-bar").unwrap();
        let target = cx.debug_bounds("pv1-close").unwrap().intersect(&bar);
        let floor = px(crate::controls::HIT_MIN);
        assert!(
            target.size.width >= floor && target.size.height >= floor,
            "{body}: {target:?}"
        );
    }
}
