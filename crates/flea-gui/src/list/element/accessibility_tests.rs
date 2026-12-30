use super::*;
use crate::{
    list::{Metrics, Typeface},
    window::dispatch::test_shell::{land, open_root, open_root_with},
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
    let (listing, mut cx) = cx.add_window_view(|_, _| Listing {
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
        window.draw(cx);
    });
    listing.read_with(&cx, |listing, _| {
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
    let (shell, mut cx) = open_root(cx, "default");
    land(
        &shell,
        &mut cx,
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
            host.nav.gate.filter_typing = true;
            let held = &host.pane.held;
            let row = held.row(1).unwrap();
            let mut stale = row.clone();
            stale.size += 1;
            let stale = ListingRow::new(held.listing, 1, 0, &stale);
            let wrong_listing = ListingRow::new(held.listing + 1, 1, 0, row);
            let mut target = ListingRow::new(held.listing, 1, 0, row);
            target.name = "replacement".into();
            shell.list_a11y_open(0, &target, window, cx);
            assert_eq!(shell.panes[0].as_ref().unwrap().pane.place(), "/files");
            target.name = "child".into();
            shell.list_a11y_open(0, &stale, window, cx);
            assert_eq!(shell.panes[0].as_ref().unwrap().pane.place(), "/files");
            shell.list_a11y_open(0, &wrong_listing, window, cx);
            assert_eq!(shell.panes[0].as_ref().unwrap().pane.place(), "/files");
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

#[gpui::test]
fn list_accessibility_refuses_saved_click_during_active_drag(cx: &mut TestAppContext) {
    saved_click_while_blocked(cx, true);
}

#[gpui::test]
fn list_accessibility_refuses_saved_click_during_edit(cx: &mut TestAppContext) {
    saved_click_while_blocked(cx, false);
}

fn saved_click_while_blocked(cx: &mut TestAppContext, drag: bool) {
    let (shell, mut cx) = open_root(cx, "default");
    land(
        &shell,
        &mut cx,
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
            let held = &host.pane.held;
            let target = ListingRow::new(held.listing, 1, 1, held.row(1).unwrap());
            host.pane.cursor = 0;
            host.input.selection.only(&mut host.selected, 0);
            host.nav.gate.editing = !drag;
            if drag {
                let preview = cx.new(|_| gpui::EmptyView);
                cx.start_drag((), preview, point(px(0.), px(0.)), None);
            }
            assert_eq!(cx.has_active_drag(), drag);
            assert!(!shell.input_blocked(cx));
            shell.list_a11y_open(0, &target, window, cx);
            let host = shell.panes[0].as_mut().unwrap();
            assert_eq!(
                host.pane.place(),
                "/files",
                "blocked Click must not open the row"
            );
            assert_eq!(host.pane.cursor, 0);
            assert_eq!(host.selected, [0]);

            host.nav.gate.editing = false;
            if drag {
                assert!(cx.stop_active_drag(window));
            }
            shell.list_a11y_open(0, &target, window, cx);
            assert_eq!(
                shell.panes[0].as_ref().unwrap().pane.place(),
                "/files/child"
            );
        });
    });
}

#[gpui::test]
fn list_accessibility_click_can_focus_the_other_dual_pane(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root_with(cx, r#""view":"dual","keys":"default""#, None);
    land(
        &shell,
        &mut cx,
        "/files",
        vec![RowFacts {
            name: "child".into(),
            dir: true,
            ..Default::default()
        }],
        1,
    );
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            assert!(shell.list_header_visible(0));
            shell.focus_pane(1, cx);
            assert_eq!(shell.focus_side, 1);
            let held = &shell.panes[0].as_ref().unwrap().pane.held;
            let target = ListingRow::new(held.listing, 0, 0, held.row(0).unwrap());
            shell.list_a11y_open(0, &target, window, cx);
            assert_eq!(shell.focus_side, 0);
            assert_eq!(
                shell.panes[0].as_ref().unwrap().pane.place(),
                "/files/child"
            );
        });
    });
}

#[gpui::test]
fn list_accessibility_exposes_active_status_badge_names_in_description(cx: &mut TestAppContext) {
    use flea::ui_logic_plugin_settings::emblems::Emblem;
    let face = Typeface::omarchy_default();
    let state = Rc::new(RefCell::new(ListState::with_words(
        face,
        crate::row::format::Words::from_catalog(&crate::test_catalogs::english()),
    )));
    let (listing, mut cx) = cx.add_window_view(|_, _| Listing {
        held: Rc::new(Held {
            listing: 1,
            total: 3,
            start: 0,
            rows: vec![
                RowFacts {
                    name: "plain.txt".into(),
                    ..RowFacts::default()
                },
                RowFacts {
                    name: "synced.txt".into(),
                    emblems: [Some(Emblem::Synced), None],
                    ..RowFacts::default()
                },
                RowFacts {
                    name: "pair.txt".into(),
                    emblems: [Some(Emblem::Syncing), Some(Emblem::Shared)],
                    ..RowFacts::default()
                },
            ],
        }),
        state: state.clone(),
        rows: RowStates::cursor_only(1, 0),
        scroll: 0.,
        accessible: Rc::default(),
    });
    cx.simulate_resize(size(px(600.), px(200.)));
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
    });
    listing.read_with(&cx, |listing, _| {
        let rows = listing.accessible.borrow();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].node.description(), None);
        assert_eq!(rows[1].node.description(), Some("Synced"));
        assert_eq!(rows[2].node.description(), Some("Syncing, Shared"));
    });
}
