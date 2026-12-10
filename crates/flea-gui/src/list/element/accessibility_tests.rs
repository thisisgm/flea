use super::*;
use crate::{
    list::{Metrics, Typeface},
    window::dispatch::test_shell::{land, open_root},
};
use flea::protocol::RowFacts;
use gpui::{canvas, div, prelude::*, TestAppContext};

struct Listing {
    held: Rc<Held>,
    state: Rc<RefCell<ListState>>,
    rows: RowStates,
    scroll: f32,
    accessible: Rc<RefCell<Vec<Row>>>,
}

impl Listing {
    fn element(&self) -> ListElement {
        ListElement::with_states(
            self.held.clone(),
            self.scroll,
            self.rows.clone(),
            self.state.clone(),
        )
    }
}

impl Render for Listing {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let mut element = self.element();
        element.accessible_path = Some("/files".into());
        let recorded = self.accessible.clone();
        div().size_full().child(
            canvas(
                move |bounds, window, cx| {
                    let (_, accessible) = element.prepaint(None, None, bounds, &mut (), window, cx);
                    *recorded.borrow_mut() = accessible.rows;
                },
                |_, (), _, _| {},
            )
            .size_full(),
        )
    }
}

#[gpui::test]
fn list_accessibility_exposes_only_drawn_rows_of_a_large_listing(cx: &mut TestAppContext) {
    let index = 50_000;
    let total = 100_000;
    let face = Typeface::omarchy_default();
    let row = Metrics::for_typeface(&face).row;
    let state = Rc::new(RefCell::new(ListState::new(face)));
    let (listing, cx) = cx.add_window_view(|_, _| Listing {
        held: Rc::new(Held {
            listing: 1,
            total,
            start: 0,
            rows: (0..total)
                .map(|index| RowFacts {
                    name: format!("file-{index}.txt"),
                    ..RowFacts::default()
                })
                .collect(),
        }),
        state: state.clone(),
        rows: RowStates {
            selected: Some(Rc::from([index + 1])),
            ..RowStates::cursor_only(1, index)
        },
        scroll: row * index as f32 + row / 2.,
        accessible: Rc::default(),
    });
    cx.simulate_resize(size(px(600.), px(row * 3.)));
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
    listing.read_with(cx, |listing, _| {
        let element = listing.element();
        assert!(element.id().is_some());
        assert_eq!(element.a11y_role(), Some(Role::List));
        let mut root = Node::new(Role::List);
        element.write_a11y_info(&mut root);
        assert!(root.is_multiselectable());

        let rows = listing.accessible.borrow();
        let children: Vec<_> = rows.iter().map(|row| &row.node).collect();
        assert_eq!(children.len(), 4);
        assert_eq!(children[0].label(), Some("file-50000.txt"));
        assert_eq!(children[0].role(), Role::ListItem);
        assert_eq!(children[0].aria_current(), Some(AriaCurrent::True));
        assert_eq!(children[0].is_selected(), Some(false));
        assert_eq!(children[1].label(), Some("file-50001.txt"));
        assert_eq!(children[1].is_selected(), Some(true));
        assert_eq!(children[1].aria_current(), None);
        assert!(children
            .iter()
            .all(|node| node.supports_action(Action::Click)));
    });
}

#[gpui::test]
fn list_accessibility_open_checks_filtered_position_and_stale_targets(cx: &mut TestAppContext) {
    let (shell, cx) = open_root(cx, "default");
    land(
        &shell,
        cx,
        "/files",
        vec![
            RowFacts {
                name: "a.txt".into(),
                ..Default::default()
            },
            RowFacts {
                name: "child".into(),
                dir: true,
                ..Default::default()
            },
        ],
        1,
    );
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let host = shell.panes[0].as_mut().unwrap();
            host.filter.shown = Some(Rc::from([1]));
            let mut target = RowTarget {
                listing: host.pane.held.listing,
                index: 1,
                position: 0,
                name: "replacement".into(),
            };
            shell.list_a11y_open(0, &target, window, cx);
            assert_eq!(shell.panes[0].as_ref().unwrap().pane.place(), "/files");
            target.name = "child".into();
            target.listing += 1;
            shell.list_a11y_open(0, &target, window, cx);
            assert_eq!(shell.panes[0].as_ref().unwrap().pane.place(), "/files");
            target.listing -= 1;
            target.position = 1;
            shell.list_a11y_open(0, &target, window, cx);
            assert_eq!(shell.panes[0].as_ref().unwrap().pane.place(), "/files");
            target.position = 0;
            shell.list_a11y_open(0, &target, window, cx);
            assert_eq!(
                shell.panes[0].as_ref().unwrap().pane.place(),
                "/files/child"
            );
        })
    });
}
