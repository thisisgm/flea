//! The window's buttons take their own width: nothing in the header overlaps them at any size.
use super::*;
use crate::path::{suggestions::Unranked, view::PathView};
use crate::window::{startup::View, window_controls::Buttons};
use gpui::{accesskit::Node, AppContext, Element, TestAppContext};
use std::sync::Arc;

fn face(base: u32) -> Typeface {
    Typeface::omarchy_default().at_base(base)
}

#[test]
fn a_narrow_window_keeps_close_and_then_gives_the_toolbar_everything() {
    for base in [12, 14, 20] {
        let (face, all) = (face(base), Layout::default());
        let mut last = usize::MAX;
        for window in (200..=900).rev() {
            let fitted = fit_window_buttons(all, &face, px(window as f32), true);
            let count = fitted.trailing.iter().flatten().count();
            assert!([4, 1, 0].contains(&count), "text {base}, {window}: {count}");
            assert!(
                count <= last,
                "text {base}, {window}: a narrower window never gains one"
            );
            assert!(count == 0 || fitted.holds(CLOSE), "text {base}, {window}");
            last = count;
        }
        assert_eq!(last, 0, "text {base}");
    }
    // The narrowest supported window at the largest text keeps all four beside the whole toolbar.
    for sidebar in [false, true] {
        let fitted = fit_window_buttons(Layout::default(), &face(20), px(560.), sidebar);
        assert_eq!(fitted, Layout::default(), "sidebar {sidebar}");
    }
}

#[gpui::test]
fn each_button_is_announced_by_what_its_next_press_does(cx: &mut TestAppContext) {
    let catalog = Arc::new(crate::test_catalogs::english());
    let path = cx.new(|cx| PathView::new(catalog, Box::new(Unranked), cx));
    for (maximized, fullscreen, names) in [
        (
            false,
            false,
            [
                "Minimize window",
                "Maximize window",
                "Enter fullscreen",
                "Close window",
            ],
        ),
        (
            true,
            false,
            [
                "Minimize window",
                "Restore window",
                "Enter fullscreen",
                "Close window",
            ],
        ),
        (
            false,
            true,
            [
                "Minimize window",
                "Maximize window",
                "Exit fullscreen",
                "Close window",
            ],
        ),
    ] {
        let layout = Layout::default();
        let inputs = Inputs {
            view: View::List,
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
            window: Some(Buttons {
                layout,
                maximized,
                fullscreen,
            }),
        };
        let chrome = cx.new(|cx| ChromeView::new(path.clone(), inputs, cx));
        chrome.update(cx, |view, cx| {
            let ink = gpui::Hsla::default();
            for (index, name) in (MINIMIZE..=CLOSE).zip(names) {
                let control = view.button(Sizes::at(&face(14)), index, true, ink, ink, cx);
                let mut node = Node::new(control.a11y_role().unwrap());
                control.write_a11y_info(&mut node);
                assert_eq!(node.role(), gpui::Role::Button);
                assert_eq!(node.label(), Some(name));
                assert!(node.supports_action(gpui::accesskit::Action::Click));
            }
        });
    }
}
