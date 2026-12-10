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
