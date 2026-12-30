use super::*;
use crate::path::{suggestions::Unranked, view::PathView};
use crate::window::startup::View;
use gpui::{accesskit::Node, Element, TestAppContext};
use std::{cell::RefCell, rc::Rc, sync::Arc};

#[test]
fn the_preview_button_draws_its_state_and_keeps_its_control_name() {
    assert_eq!(GLYPHS[PREVIEW], "eye");
    let inputs = |preview| Inputs {
        view: View::List,
        preview,
        sidebar: None,
        live: true,
        shaded: false,
        back: true,
        up: true,
        filter: true,
        sort: true,
        covered: false,
        corner: 0.,
        window: None,
    };
    assert_eq!(drawn_glyph(PREVIEW, &inputs(None)), "preview-off");
    assert_eq!(drawn_glyph(PREVIEW, &inputs(Some(false))), "preview-off");
    assert_eq!(drawn_glyph(PREVIEW, &inputs(Some(true))), "preview-on");
    for index in (0..GLYPHS.len()).filter(|&index| index != PREVIEW) {
        assert_eq!(drawn_glyph(index, &inputs(Some(true))), GLYPHS[index]);
    }
}

#[gpui::test]
fn toolbar_accessibility_uses_the_visible_mode_and_rechecks_saved_actions(cx: &mut TestAppContext) {
    let catalog = Arc::new(crate::test_catalogs::english());
    let path = cx.new(|cx| PathView::new(catalog, Box::new(Unranked), cx));
    let chrome = cx.new(|cx| {
        ChromeView::new(
            path,
            super::super::Inputs {
                view: View::Grid,
                preview: None,
                sidebar: None,
                live: true,
                shaded: false,
                back: false,
                up: true,
                filter: true,
                sort: true,
                covered: false,
                corner: 0.,
                window: None,
            },
            cx,
        )
    });
    let events = Rc::new(RefCell::new(Vec::new()));
    let seen = events.clone();
    let _subscription = chrome.update(cx, |_, cx| {
        cx.subscribe_self(move |_, action: &&'static str, _| seen.borrow_mut().push(*action))
    });
    chrome.update(cx, |view, cx| {
        let sizes = Sizes::at(&crate::list::Typeface::omarchy_default());
        for (index, label, selected) in [
            (1, "Parent folder", None),
            (3, "Filter", None),
            (5, "List view", Some(false)),
            (7, "Grid view", Some(true)),
            (10, "Copy folder path", None),
        ] {
            let control = view.button(
                sizes,
                index,
                true,
                gpui::Hsla::default(),
                gpui::Hsla::default(),
                cx,
            );
            let mut node = Node::new(control.a11y_role().unwrap());
            control.write_a11y_info(&mut node);
            assert_eq!(node.role(), gpui::Role::Button);
            assert_eq!(node.label(), Some(label));
            assert_eq!(node.is_selected(), selected);
            assert!(node.supports_action(Action::Click));
        }
        for (_, active) in MODES {
            view.inputs.view = active;
            for (index, mode) in MODES {
                let ink = gpui::Hsla::default();
                let control = view.button(sizes, index, true, ink, ink, cx);
                let mut node = Node::new(control.a11y_role().unwrap());
                control.write_a11y_info(&mut node);
                assert_eq!(
                    node.is_selected(),
                    Some(mode == active),
                    "{active:?} / {mode:?}"
                );
            }
        }
        view.inputs.view = View::Grid;
        view.activate_button(5, cx);
        view.inputs.up = false;
        view.activate_button(1, cx);
        view.inputs.view = View::Dual;
        view.activate_button(3, cx);
        view.activate_button(10, cx);
        view.inputs.live = false;
        view.activate_button(7, cx);
        (view.inputs.live, view.inputs.shaded) = (true, true);
        view.activate_button(7, cx);
    });
    cx.run_until_parked();
    assert_eq!(*events.borrow(), ["viewList"]);
}

#[gpui::test]
fn sidebar_toggle_announces_the_hidden_rail_and_refuses_stale_activation(cx: &mut TestAppContext) {
    let catalog = Arc::new(crate::test_catalogs::english());
    let path = cx.new(|cx| PathView::new(catalog, Box::new(Unranked), cx));
    let chrome = cx.new(|cx| {
        let inputs = super::super::Inputs {
            view: View::List,
            preview: None,
            sidebar: Some(false),
            live: true,
            shaded: false,
            back: false,
            up: true,
            filter: true,
            sort: true,
            covered: false,
            corner: 0.,
            window: None,
        };
        ChromeView::new(path, inputs, cx)
    });
    let events = Rc::new(RefCell::new(Vec::new()));
    let seen = events.clone();
    let _subscription = chrome.update(cx, |_, cx| {
        cx.subscribe_self(move |_, action: &&'static str, _| seen.borrow_mut().push(*action))
    });
    chrome.update(cx, |view, cx| {
        let sizes = Sizes::at(&crate::list::Typeface::omarchy_default());
        let control = view.button(
            sizes,
            SIDEBAR,
            true,
            gpui::Hsla::default(),
            gpui::Hsla::default(),
            cx,
        );
        let mut node = Node::new(control.a11y_role().unwrap());
        control.write_a11y_info(&mut node);
        assert_eq!(node.role(), gpui::Role::Button);
        assert_eq!(node.label(), Some("Sidebar"));
        assert_eq!(node.is_selected(), Some(false));
        assert!(node.supports_action(Action::Click));
        view.activate_button(SIDEBAR, cx);
        view.inputs.sidebar = None;
        view.activate_button(SIDEBAR, cx);
    });
    cx.run_until_parked();
    assert_eq!(*events.borrow(), ["sidebar"]);
}

#[test]
fn sidebar_toggle_keeps_the_address_reserve_in_a_narrow_toolbar() {
    let face = crate::list::Typeface::omarchy_default();
    // At 440 px the Grid toolbar can reserve the full address even with the extra slot.
    let width = gpui::px(440.);
    let reserve = super::super::MIN_ADDRESS_CAPTIONS * f32::from(face.caption);
    for (sidebar, buttons, dividers, gaps) in [(false, 11., 3., 14.), (true, 12., 4., 16.)] {
        let sizes = Sizes::toolbar(&face, width, sidebar, super::super::Extra::default());
        let used = buttons * sizes.slot + dividers + gaps * sizes.gap + 2. * sizes.pad;
        assert!(
            f32::from(width) - used >= reserve,
            "sidebar {sidebar}: {used} px of controls leave less than {reserve} px"
        );
    }
}

fn painted(
    cx: &mut TestAppContext,
    view: View,
) -> (gpui::Entity<ChromeView>, gpui::VisualTestContext) {
    let catalog = Arc::new(crate::test_catalogs::english());
    let path = cx.new(|cx| PathView::new(catalog, Box::new(Unranked), cx));
    let inputs = super::super::Inputs {
        view,
        preview: Some(true),
        sidebar: None,
        live: true,
        shaded: false,
        back: true,
        up: true,
        filter: true,
        sort: true,
        covered: false,
        corner: 0.,
        window: None,
    };
    cx.add_window_view(|_, cx| ChromeView::new(path, inputs, cx))
}

/// The interaction fills by control. At rest a view slot contains only its glyph.
fn plates(
    chrome: &gpui::Entity<ChromeView>,
    cx: &mut gpui::VisualTestContext,
) -> Vec<(usize, gpui::Hsla)> {
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
        let ring = Sizes::at(&crate::list::Typeface::for_window(window, cx)).ring;
        let scale = window.scale_factor();
        let frame = chrome.read(cx).frame.clone();
        let frame = frame.borrow();
        let quads = window.painted_quads();
        let sized = |side: f32| (side / scale - ring).abs() < 0.6;
        let mut fills = Vec::new();
        for (index, control) in frame.controls.iter().enumerate() {
            let Some(slot) = control.bounds else { continue };
            for quad in &quads {
                let centre = quad.bounds.center();
                let centre = gpui::point(px(centre.x.0 / scale), px(centre.y.0 / scale));
                if !slot.contains(&centre) {
                    continue;
                }
                if MODES.iter().any(|(mode_index, _)| *mode_index == index) {
                    // A quad contained by the slot is control paint, even if it is a tiny dot.
                    if !(control.hovered || control.pressed || control.focused) {
                        let bounds = quad.bounds;
                        assert!(
                            bounds.left().0 < f32::from(slot.left()) * scale
                                || bounds.right().0 > f32::from(slot.right()) * scale
                                || bounds.top().0 < f32::from(slot.top()) * scale
                                || bounds.bottom().0 > f32::from(slot.bottom()) * scale,
                            "view button {index} painted a quad at rest: {bounds:?}"
                        );
                    }
                    assert!(
                        quad.border_color.a == 0. || quad.border_widths == gpui::Edges::default(),
                        "view button {index} painted a border"
                    );
                }
                if sized(quad.bounds.size.width.0)
                    && sized(quad.bounds.size.height.0)
                    && let Some(fill) = quad.background.as_solid()
                {
                    fills.push((index, fill));
                }
            }
        }
        fills
    })
}

#[gpui::test]
fn view_buttons_only_draw_borderless_interaction_plates(cx: &mut TestAppContext) {
    let theme = crate::palette::Theme::default();
    let colors = crate::controls::Colors::for_theme(theme, theme.background, theme.foreground);
    let [_, hover, press, _] = colors.secondary;
    let [focus, ..] = colors.secondary_focus;
    let modifiers = gpui::Modifiers::none();
    let outside = gpui::point(px(600.), px(80.));
    for (index, view) in MODES {
        let (chrome, mut cx) = painted(cx, view);
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        cx.simulate_resize(gpui::size(px(1200.), px(40.)));
        assert_eq!(plates(&chrome, &mut cx), [], "{view:?} at rest");
        let inactive = MODES.iter().find(|(_, mode)| *mode != view).unwrap().0;
        for target in [index, inactive] {
            let centre = chrome.read_with(&cx, |chrome, _| {
                chrome.frame.borrow().controls[target]
                    .bounds
                    .unwrap()
                    .center()
            });
            cx.simulate_mouse_move(centre, None, modifiers);
            assert_eq!(
                plates(&chrome, &mut cx),
                [(target, hover)],
                "{view:?} hovered"
            );
            cx.simulate_mouse_down(centre, MouseButton::Left, modifiers);
            assert_eq!(
                plates(&chrome, &mut cx),
                [(target, press)],
                "{view:?} pressed"
            );
            cx.simulate_mouse_move(outside, MouseButton::Left, modifiers);
            cx.simulate_mouse_up(outside, MouseButton::Left, modifiers);
            assert_eq!(plates(&chrome, &mut cx), [], "{view:?} after pointer exit");

            cx.update(|window, cx| {
                let handle = chrome.read(cx).focus[target].clone();
                window.focus(&handle, cx);
            });
            assert_eq!(
                plates(&chrome, &mut cx),
                [(target, focus)],
                "{view:?} focused"
            );
            cx.update(|window, cx| window.blur(cx));
            assert_eq!(plates(&chrome, &mut cx), [], "{view:?} after blur");
        }
        cx.update(|window, _| window.remove_window());
    }
}

#[path = "view_ink_tests.rs"]
mod view_ink_tests;

#[gpui::test]
fn search_stays_in_the_toolbar_of_every_view(cx: &mut TestAppContext) {
    for (_, view) in MODES {
        let (chrome, mut cx) = painted(cx, view);
        cx.simulate_resize(gpui::size(px(1200.), px(40.)));
        let events = Rc::new(RefCell::new(Vec::new()));
        let seen = events.clone();
        let _subscription = cx.update(|_, cx| {
            cx.subscribe(&chrome, move |_, action: &&'static str, _| {
                seen.borrow_mut().push(*action)
            })
        });
        plates(&chrome, &mut cx);
        let (search, filter) = chrome.read_with(&cx, |chrome, _| {
            let frame = chrome.frame.borrow();
            let search = frame.controls[2];
            assert!(search.visible && search.enabled, "{view:?}");
            (search.bounds.unwrap(), frame.controls[3])
        });
        assert_eq!(filter.visible, view == View::Grid, "{view:?}");
        if let Some(filter) = filter.bounds.filter(|_| filter.visible) {
            assert!(search.right() <= filter.left(), "Search leads Filter");
        }
        cx.simulate_click(search.center(), gpui::Modifiers::none());
        assert_eq!(*events.borrow(), ["search"], "{view:?}");
        cx.update(|window, _| window.remove_window());
    }
}

#[gpui::test]
fn a_narrow_grid_toolbar_gives_search_up_before_the_path(cx: &mut TestAppContext) {
    let (chrome, mut cx) = painted(cx, View::Grid);
    let mut shown = Vec::new();
    for width in (350..=900).step_by(10) {
        cx.simulate_resize(gpui::size(px(width as f32), px(40.)));
        plates(&chrome, &mut cx);
        let (search, path, caption) = cx.update(|window, cx| {
            let caption = f32::from(crate::list::Typeface::for_window(window, cx).caption);
            let controls = chrome.read(cx).frame.borrow().controls;
            let next = if controls[2].visible { 2 } else { 3 };
            let path = controls[next].bounds.unwrap().left() - controls[1].bounds.unwrap().right();
            (controls[2].visible, f32::from(path), caption)
        });
        if search {
            assert!(
                path >= super::super::SEARCH_ADDRESS_CAPTIONS * caption,
                "{width}: {path}"
            );
        }
        shown.push(search);
    }
    assert!(!shown[0] && *shown.last().unwrap());
    assert!(shown.is_sorted(), "Search appears once as the window grows");
    // Without the Preview toggle, Search fits at narrower widths while keeping the same path reserve.
    let first_with_preview = shown.iter().position(|&v| v).unwrap();
    chrome.update(&mut cx, |chrome, _| chrome.inputs.preview = None);
    let mut without_preview = Vec::new();
    for width in (350..=900).step_by(10) {
        cx.simulate_resize(gpui::size(px(width as f32), px(40.)));
        plates(&chrome, &mut cx);
        let (search, path, caption) = cx.update(|window, cx| {
            let caption = f32::from(crate::list::Typeface::for_window(window, cx).caption);
            let controls = chrome.read(cx).frame.borrow().controls;
            let next = if controls[2].visible { 2 } else { 3 };
            let path = controls[next].bounds.unwrap().left() - controls[1].bounds.unwrap().right();
            (controls[2].visible, f32::from(path), caption)
        });
        if search {
            assert!(
                path >= super::super::SEARCH_ADDRESS_CAPTIONS * caption,
                "no-preview {width}: {path}"
            );
        }
        without_preview.push(search);
    }
    let first_without_preview = without_preview.iter().position(|&v| v).unwrap();
    assert!(
        first_without_preview < first_with_preview,
        "absent Preview lets Search appear earlier: {first_without_preview} vs {first_with_preview}"
    );
}
