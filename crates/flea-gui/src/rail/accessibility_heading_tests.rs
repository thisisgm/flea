//! Section headings as assistive technology reads them: state, focus, order and the work one frame takes.
use super::*;
use crate::g2::rail_places::producer::disclosure::LOOKS;
use flea::ui_logic_rail_places::{
    order::{Heading, RailSection},
    rail::RailEntry,
};
use gpui::{div, prelude::*, Entity, TestAppContext, VisualTestContext};
use std::{cell::Cell, sync::Arc};

struct Rail(Entity<Producer>);

impl Render for Rail {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().w(px(194.)).h(px(300.)).child(self.0.clone())
    }
}

fn plugin(at: usize, rows: usize) -> RailSection {
    let row = |row| RailEntry {
        group: Group::Plugin,
        kind: Kind::PluginRow,
        label: format!("Row {at} {row}"),
        path: format!("/{at}/{row}"),
        ..Default::default()
    };
    RailSection {
        heading: Heading::Plugin(format!("Plugin {at}")),
        rows: (0..rows).map(row).collect(),
    }
}

fn open(
    sections: Vec<RailSection>,
    cx: &mut TestAppContext,
) -> (Entity<Producer>, VisualTestContext) {
    let (rail, mut cx) = cx.add_window_view(|_, cx| {
        Rail(cx.new(|cx| {
            let catalog = Arc::new(crate::test_catalogs::english());
            Producer::from_sections(catalog, sections, "/bin/false".into(), cx)
        }))
    });
    draw(&mut cx);
    let producer = rail.read_with(&cx, |rail, _| rail.0.clone());
    (producer, cx)
}

fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
    });
}

fn read(producer: &Entity<Producer>, cx: &mut VisualTestContext) -> Vec<Control> {
    producer.read_with(cx, |view, _| {
        controls(&view.laid.borrow(), &view.model.borrow(), view)
    })
}

#[gpui::test]
fn a_heading_announces_its_fold_and_its_focus(cx: &mut TestAppContext) {
    let (producer, mut cx) = open(vec![plugin(0, 2), plugin(1, 1)], cx);
    producer.update(&mut cx, |p, cx| {
        p.model.borrow_mut().focused = true;
        p.set_cursor(2, cx);
        assert!(p.heading_key("left", cx));
    });
    draw(&mut cx);
    let state = |cx: &mut VisualTestContext| -> Vec<_> {
        let headings = read(&producer, cx)
            .into_iter()
            .filter(|control| matches!(control.target, Target::Heading(..)));
        headings
            .map(|control| (control.node.is_expanded(), control.focused))
            .collect()
    };
    assert_eq!(state(&mut cx), [(Some(true), false), (Some(true), true)]);
    producer.update(&mut cx, |p, cx| assert!(p.heading_key("enter", cx)));
    draw(&mut cx);
    assert_eq!(state(&mut cx), [(Some(true), false), (Some(false), true)]);
    producer.update(&mut cx, |p, cx| assert!(p.heading_key("up", cx)));
    draw(&mut cx);
    assert_eq!(state(&mut cx), [(Some(true), true), (Some(false), false)]);
    producer.update(&mut cx, |p, _| p.model.borrow_mut().pointer_focus = true);
    assert_eq!(state(&mut cx), [(Some(true), false), (Some(false), false)]);
    let read = read(&producer, &mut cx);
    let labels: Vec<_> = read.iter().map(|c| c.node.label().unwrap()).collect();
    assert_eq!(labels, ["PLUGIN 0", "Row 0 0", "Row 0 1", "PLUGIN 1"]);
}

#[gpui::test]
fn headings_outside_the_viewport_expose_no_control(cx: &mut TestAppContext) {
    let (producer, mut cx) = open((0..60).map(|at| plugin(at, 1)).collect(), cx);
    for control in read(&producer, &mut cx) {
        let bounds = control.bounds;
        assert!(
            bounds.bottom() > px(0.) && bounds.top() < px(300.),
            "{:?} at {bounds:?}",
            control.node.label()
        );
    }
}

fn looks(count: usize, cx: &mut TestAppContext) -> usize {
    let (producer, mut cx) = open((0..count).map(|at| plugin(at, 1)).collect(), cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    producer.update(&mut cx, |p, cx| {
        for index in 0..count - 1 {
            p.toggle_heading(index, cx);
        }
        p.model.borrow_mut().scroll = f32::MAX;
    });
    draw(&mut cx);
    LOOKS.with(|looks| looks.set(0));
    assert!(!read(&producer, &mut cx).is_empty());
    LOOKS.with(Cell::get)
}

#[gpui::test]
fn twice_the_headings_is_at_most_twice_the_accessibility_work(cx: &mut TestAppContext) {
    let (single, double) = (looks(40, cx), looks(80, cx));
    assert!(single > 0);
    assert!(double <= 2 * single, "{single} looks became {double}");
}
