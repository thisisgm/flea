use super::*;
use crate::path::{rank, view::Inputs};
use gpui::{AppContext, TestAppContext};
use std::{cell::RefCell, rc::Rc, sync::Arc};

#[gpui::test]
fn path_accessibility_exposes_fitted_crumbs_and_click_opens_the_named_ancestor(
    cx: &mut TestAppContext,
) {
    let view = cx.new(|cx| {
        PathView::new(
            Arc::new(crate::test_catalogs::english()),
            Box::new(rank::Jump::default()),
            cx,
        )
    });
    let events = Rc::new(RefCell::new(Vec::new()));
    let log = events.clone();
    let _subscription = cx.update(|cx| {
        cx.subscribe(&view, move |_, out: &Out, _| {
            log.borrow_mut().push(out.clone())
        })
    });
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
