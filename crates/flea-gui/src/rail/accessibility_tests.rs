use super::*;
use crate::g2::rail_places::producer::Event;
use flea::ui_logic_rail_places::{
    order::{Heading, RailSection},
    rail::RailEntry,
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
fn rail_accessibility_exposes_visible_places_and_click_uses_their_identity(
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
    let target = producer.read_with(cx, |view, _| {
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
        current.target.clone()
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
    });
}
