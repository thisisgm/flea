use super::*;
use crate::g2::rail_places::producer::Event;
use flea::ui_logic_rail_places::{
    order::{Heading, RailSection},
    rail::{FavouriteError, RailEntry, RecordError},
};
use gpui::{div, prelude::*, Entity, TestAppContext};
use std::sync::Arc;

struct Rail(Entity<Producer>);

impl Render for Rail {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().w(px(194.)).h(px(60.)).child(self.0.clone())
    }
}

#[gpui::test]
fn rail_accessibility_exposes_visible_places_and_refuses_stale_or_invalid_targets(
    cx: &mut TestAppContext,
) {
    let sections = vec![RailSection {
        heading: Heading::None,
        rows: vec![
            RailEntry {
                label: "Home".into(),
                path: "/home/test".into(),
                ..Default::default()
            },
            RailEntry {
                group: Group::Favourite,
                kind: Kind::Favourite,
                label: "Bookmark".into(),
                path: "/files/bookmarked".into(),
                error: Some(FavouriteError::Record(RecordError::InvalidRecord)),
                ..Default::default()
            },
            RailEntry {
                group: Group::Device,
                kind: Kind::Volume,
                label: "Drive".into(),
                device: "/dev/test".into(),
                ..Default::default()
            },
        ],
    }];
    let (rail, cx) = cx.add_window_view(|_, cx| {
        Rail(cx.new(|cx| {
            Producer::from_sections(
                Arc::new(crate::test_catalogs::english()),
                sections,
                "/bin/false".into(),
                cx,
            )
        }))
    });
    let producer = rail.read_with(cx, |rail, _| rail.0.clone());
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
    let (target, invalid) = producer.read_with(cx, |view, _| {
        let element = RailElement::new(
            view.model.clone(),
            view.laid.clone(),
            Typeface::omarchy_default(),
            producer.clone(),
        );
        assert!(element.id().is_some());
        assert_eq!(element.a11y_role(), Some(Role::Navigation));
        let laid = view.laid.borrow();
        let mut model = view.model.borrow_mut();
        let home = laid
            .rows
            .iter()
            .find(|row| view.entry_at(row.index).unwrap().kind == Kind::Home)
            .unwrap();
        model.lit = Some(home.index);
        model.cursor = Some(home.index);
        model.focused = true;
        let controls = controls(&laid, &model, view);
        assert_eq!(controls.len(), laid.rows.len());
        assert!(controls.len() < view.count());
        let current = controls
            .iter()
            .find(|control| control.target.index == home.index)
            .unwrap();
        assert_eq!(current.node.role(), Role::Button);
        assert_eq!(current.node.label(), Some("Home"));
        assert_eq!(current.node.aria_current(), Some(AriaCurrent::Location));
        assert_eq!(current.node.is_selected(), Some(true));
        assert!(current.node.supports_action(Action::Click));
        assert!(current.focused);
        let invalid = controls
            .iter()
            .find(|control| {
                view.entry_at(control.target.index)
                    .unwrap()
                    .invalid_record()
            })
            .unwrap();
        assert!(invalid.node.is_disabled());
        assert!(!invalid.node.supports_action(Action::Click));
        (current.target.clone(), invalid.target.clone())
    });
    producer.update(cx, |view, cx| {
        let path = view.entry_at(target.index).unwrap().path.clone();
        target.press(view, cx);
        let requests = view.drain_events();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].event, Event::Open(path));
        let replaced = Target {
            identity: Identity::Place(Group::Home, Kind::Home, "/wrong".into()),
            ..target
        };
        replaced.press(view, cx);
        assert!(view.drain_events().is_empty());

        view.model.borrow_mut().renaming = Some(replaced.index);
        invalid.press(view, cx);
        assert!(view.drain_events().is_empty());
        assert_eq!(view.model.borrow().renaming, Some(replaced.index));
    });
}

#[gpui::test]
fn rail_accessibility_entry_lookup_crosses_sections(cx: &mut TestAppContext) {
    let section = |labels: &[&str]| RailSection {
        heading: Heading::None,
        rows: labels
            .iter()
            .map(|label| RailEntry {
                label: (*label).into(),
                ..RailEntry::default()
            })
            .collect(),
    };
    let catalog = Arc::new(crate::test_catalogs::english());
    let producer =
        cx.new(|cx| Producer::from_sections(catalog.clone(), vec![], "/bin/false".into(), cx));
    producer.read_with(cx, |view, _| assert!(view.entry_at(0).is_none()));
    let producer = cx.new(|cx| {
        Producer::from_sections(
            catalog,
            vec![section(&["one", "two"]), section(&[]), section(&["three"])],
            "/bin/false".into(),
            cx,
        )
    });
    producer.read_with(cx, |view, _| {
        let entries = view.entries();
        assert_eq!(entries.len(), 3);
        for (index, entry) in entries.iter().enumerate() {
            assert_eq!(view.entry_at(index), Some(entry));
        }
        assert!(view.entry_at(entries.len()).is_none());
    });
}

#[path = "accessibility_shell_tests.rs"]
mod shell;
