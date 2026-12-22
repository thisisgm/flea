use super::*;
use crate::path::{suggestions::Unranked, view::PathView};
use crate::window::startup::View;
use gpui::{accesskit::Node, Element, TestAppContext};
use std::{cell::RefCell, rc::Rc, sync::Arc};

#[test]
fn the_preview_button_draws_its_state_and_keeps_its_control_name() {
    assert_eq!(GLYPHS[PREVIEW], "eye");
    assert_eq!(drawn_glyph(PREVIEW, None), "preview-off");
    assert_eq!(drawn_glyph(PREVIEW, Some(false)), "preview-off");
    assert_eq!(drawn_glyph(PREVIEW, Some(true)), "preview-on");
    for index in (0..GLYPHS.len()).filter(|&index| index != PREVIEW) {
        assert_eq!(drawn_glyph(index, Some(true)), GLYPHS[index]);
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
                back: false,
                up: true,
                filter: true,
                sort: true,
                corner: 0.,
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
        view.activate_button(5, cx);
        view.inputs.up = false;
        view.activate_button(1, cx);
        view.inputs.view = View::Dual;
        view.activate_button(3, cx);
        view.activate_button(10, cx);
        view.inputs.live = false;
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
            back: false,
            up: true,
            filter: true,
            sort: true,
            corner: 0.,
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
        let sizes = Sizes::toolbar(&face, width, sidebar);
        let used = buttons * sizes.slot + dividers + gaps * sizes.gap + 2. * sizes.pad;
        assert!(
            f32::from(width) - used >= reserve,
            "sidebar {sidebar}: {used} px of controls leave less than {reserve} px"
        );
    }
}
