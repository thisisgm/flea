use super::*;
use crate::path::{crumbs::Alias, rank, view::Inputs};
use gpui::{AppContext, TestAppContext};
use std::{cell::RefCell, rc::Rc, sync::Arc};

#[gpui::test]
fn path_accessibility_exposes_fitted_crumbs_and_click_opens_the_named_ancestor(
    cx: &mut TestAppContext,
) {
    let (view, events, _subscription) = logged_path(cx);
    view.update(cx, |path, cx| {
        path.inputs = Inputs {
            dual: true,
            paths: ["/other".into(), "/alpha/bravo/charlie/delta/leaf".into()],
            ..Default::default()
        };
        let place = Place::Pane(1);
        let element = CrumbElement::new(view.clone(), place);
        assert!(element.id().is_some());
        assert_eq!(element.a11y_role(), Some(Role::Navigation));
        assert_eq!(CrumbElement::chrome_space(view.clone()).a11y_role(), None);
        assert!(path.strips[2].fit(path.inputs.paths[1].as_ref(), "", None, 16));
        let count = path.strips[2].crumbs().len();
        path.strips[2].place(vec![24.; count]);
        let bounds = Bounds::new(point(px(10.), px(25.)), size(px(200.), px(27.)));
        let children = controls(path, place, bounds, 4.);
        let labels: Vec<_> = children
            .iter()
            .map(|child| child.node.label().unwrap())
            .collect();
        assert_eq!(labels, ["/", "delta", "leaf"]);
        assert!(children
            .iter()
            .all(|child| child.node.role() == Role::Button));
        assert_eq!(children[1].bounds.left(), px(62.));
        assert_eq!(children[2].node.aria_current(), Some(AriaCurrent::Location));
        assert!(!children[2].node.supports_action(Action::Click));
        assert!(children[1].node.supports_action(Action::Click));
        let target = children[1].click.as_ref().unwrap();
        target.press(path, cx);
        path.inputs.paths[1] = "/moved".into();
        target.press(path, cx);
        path.inputs.paths[1] = target.from.clone();
        path.fit(2, 40);
        assert_ne!(path.strips[2].revision(), target.revision);
        target.press(path, cx);
    });
    cx.run_until_parked();
    assert_eq!(
        *events.borrow(),
        [
            Out::Focus(1),
            Out::Open {
                side: 1,
                path: "/alpha/bravo/charlie/delta".into()
            }
        ],
    );
}

#[gpui::test]
fn path_accessibility_uses_drawn_labels_and_refuses_stale_chrome_actions(cx: &mut TestAppContext) {
    let (view, events, _subscription) = logged_path(cx);
    view.update(cx, |path, cx| {
        path.inputs.home = "/home/test".into();
        path.inputs.paths[0] = "/home/test/folder".into();
        let bounds = Bounds::new(point(px(0.), px(0.)), size(px(200.), px(27.)));
        let place = Place::Chrome;
        let children = |path: &mut PathView| {
            path.fit(0, 40);
            let count = path.strips[0].crumbs().len();
            path.strips[0].place(vec![24.; count]);
            controls(path, place, bounds, 0.)
        };
        let home = children(path);
        assert_eq!(home[0].node.label(), Some("~"));

        path.inputs.aliases = vec![Alias {
            path: "/home/test".into(),
            label: "Work/Share/".into(),
            ..Alias::default()
        }];
        let alias = children(path);
        assert_eq!(alias[0].node.label(), Some("Work/Share/"));
        let target = alias[0].click.as_ref().unwrap();

        path.inputs.blocked = true;
        let blocked = children(path);
        assert!(blocked.iter().all(|child| {
            child.node.is_disabled()
                && !child.node.supports_action(Action::Click)
                && child.click.is_none()
        }));
        target.press(path, cx);
        path.inputs.blocked = false;
        path.inputs.dual = true;
        target.press(path, cx);
        path.inputs.dual = false;
        path.entry.editing = true;
        target.press(path, cx);
        path.entry.editing = false;
        path.inputs.side = 1;
        target.press(path, cx);
        path.inputs.side = 0;
        target.press(path, cx);

        path.inputs.address_path = true;
        let address = children(path);
        assert_eq!(address.len(), 1);
        assert_eq!(address[0].node.label(), Some("/home/test/folder"));
        assert!(address[0].click.is_none());
    });
    cx.run_until_parked();
    assert_eq!(
        *events.borrow(),
        [Out::Open {
            side: 0,
            path: "/home/test".into(),
        }],
    );
}

type Events = Rc<RefCell<Vec<Out>>>;

fn logged_path(cx: &mut TestAppContext) -> (gpui::Entity<PathView>, Events, gpui::Subscription) {
    let view = cx.new(|cx| {
        PathView::new(
            Arc::new(crate::test_catalogs::english()),
            Box::new(rank::Jump::default()),
            cx,
        )
    });
    let events = Rc::new(RefCell::new(Vec::new()));
    let log = events.clone();
    let subscription = cx.update(|cx| {
        cx.subscribe(&view, move |_, out: &Out, _| {
            log.borrow_mut().push(out.clone())
        })
    });
    (view, events, subscription)
}

#[gpui::test]
fn mirrored_crumbs_match_painted_line_positions_in_wide_bar(cx: &mut TestAppContext) {
    use gpui::{canvas, div, prelude::*, size, Render};
    use std::cell::Cell;

    struct MirroredBar {
        view: gpui::Entity<PathView>,
        checked: Rc<Cell<bool>>,
    }

    impl Render for MirroredBar {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let view = self.view.clone();
            let checked = self.checked.clone();
            div()
                .size_full()
                .child(
                    div()
                        .ml(px(100.))
                        .w(px(800.))
                        .h(px(32.))
                        .child(CrumbElement::new(view.clone(), Place::Chrome)),
                )
                .child(
                    canvas(
                        move |_, window, cx| {
                            if !window.is_a11y_active() || window.viewport_size().width != px(1000.)
                            {
                                return;
                            }
                            let bar = Bounds::new(point(px(100.), px(0.)), size(px(800.), px(32.)));
                            let element = CrumbElement::new(view.clone(), Place::Chrome);
                            view.update(cx, |path, _| {
                                path.inputs.paths[0] = "/a/b".into();
                                path.fit(0, 40);
                                path.strips[0].place([20., 30., 40.]);
                            });
                            let scale = f64::from(window.scale_factor());
                            let vw = f32::from(window.viewport_size().width);
                            for trail in [0.0f32, 50.0f32] {
                                let frame = element.accessible_frame(bar, 0., trail, window, cx);
                                assert_eq!(frame.children.len(), 3);
                                let line = element.line_bounds(bar, 0., 90., trail);
                                let delta = f32::from(
                                    window.pixel_snap(px(vw) - line.right() - line.left()),
                                );
                                for child in &frame.children {
                                    let rect = frame
                                        .viewport
                                        .clipped_device_bounds(child.bounds)
                                        .expect("visible crumb rect");
                                    let expected_left = f64::from(
                                        (f32::from(child.bounds.left()) + delta) * scale as f32,
                                    );
                                    let expected_right = f64::from(
                                        (f32::from(child.bounds.right()) + delta) * scale as f32,
                                    );
                                    assert_eq!(rect.x0, expected_left);
                                    assert_eq!(rect.x1, expected_right);
                                    // Must be anchored on the leading (right) side of the mirrored bar, not left.
                                    assert!(rect.x0 >= 700. * scale);
                                }
                            }
                            checked.set(true);
                        },
                        |_, (), _, _| {},
                    )
                    .size_full(),
                )
        }
    }

    let (view, _, _sub) = logged_path(cx);
    let checked = Rc::new(Cell::new(false));
    let (_, cx) = cx.add_window_view(|window, _| {
        window.set_layout_mirrored(true);
        MirroredBar {
            view,
            checked: checked.clone(),
        }
    });
    cx.simulate_resize(size(px(1000.), px(120.)));
    cx.simulate_accessibility_activation();
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
    assert!(checked.get(), "mirrored crumb bounds check must run");
}
