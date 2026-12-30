//! Folds under refresh, unplugging, large text and the cursor keys.
use super::*;
use crate::list::Typeface;
use flea::ui_logic_rail_places::{order::Heading, rail::Group};
use gpui::{point, px, Entity, Modifiers, TestAppContext, VisualTestContext};
use std::{cell::Cell, rc::Rc, time::Duration};

pub(crate) const FAVORITES: usize = 1;
const NETWORK: usize = 2;
pub(crate) const DEVICES: usize = 3;

struct Rail(Entity<Producer>, f32);

impl Render for Rail {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().w(px(260.)).h(px(self.1)).child(self.0.clone())
    }
}

fn section(heading: Heading, group: Group, rows: usize) -> RailSection {
    let row = |at| RailEntry {
        group,
        label: format!("{group:?} {at}"),
        path: format!("/{group:?}/{at}"),
        ..Default::default()
    };
    RailSection {
        heading,
        rows: (0..rows).map(row).collect(),
    }
}

pub(crate) fn four(rows: [usize; 4]) -> Vec<RailSection> {
    let [places, favorites, network, devices] = rows;
    vec![
        section(Heading::Key("places.heading.places"), Group::Home, places),
        section(
            Heading::Key("places.heading.favorites"),
            Group::Favourite,
            favorites,
        ),
        section(
            Heading::Key("places.heading.network"),
            Group::Network,
            network,
        ),
        section(
            Heading::Key("settings.places.devices"),
            Group::Device,
            devices,
        ),
    ]
}

pub(crate) fn open(
    sections: Vec<RailSection>,
    height: f32,
    base: u32,
    cx: &mut TestAppContext,
) -> (Entity<Producer>, VisualTestContext) {
    let (rail, mut cx) = cx.add_window_view(|_, cx| {
        let producer = cx.new(|cx| {
            let catalog = Arc::new(crate::test_catalogs::english());
            let mut producer = Producer::from_sections(catalog, sections, "/bin/false".into(), cx);
            producer.typeface = Typeface::omarchy_default().at_base(base);
            producer
        });
        Rail(producer, height)
    });
    let producer = rail.read_with(&cx, |rail, _| rail.0.clone());
    cx.update(|_, cx| cx.set_reduce_motion(false));
    draw(&mut cx, 0);
    (producer, cx)
}

pub(crate) fn draw(cx: &mut VisualTestContext, ms: u64) {
    cx.advance_clock(Duration::from_millis(ms));
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
    });
}

fn held(producer: &Producer) -> Option<usize> {
    producer.model.borrow().heading_cursor
}

fn headings(producer: &Entity<Producer>, cx: &mut VisualTestContext) -> Vec<f32> {
    producer.read_with(cx, |producer, _| {
        let laid = producer.laid.borrow();
        let text = laid.headers.iter().map(|h| h.rect.y + h.top_padding);
        text.collect()
    })
}

fn last_share_leaves(folded: bool, cx: &mut TestAppContext) {
    let (producer, mut cx) = open(four([3, 2, 1, 0]), 700., 14, cx);
    producer.update(&mut cx, |p, cx| {
        p.set_cursor(5, cx);
        assert!(p.heading_key("left", cx));
        assert_eq!(held(p), Some(NETWORK));
        if folded {
            assert!(p.heading_key("enter", cx));
        }
        p.replace_sections(four([3, 2, 0, 0]), cx);
        assert!(!p.expandable(NETWORK), "an empty NETWORK cannot unfold");
        assert_eq!(
            held(p),
            Some(FAVORITES),
            "no focus on a heading that cannot show it"
        );
    });
    draw(&mut cx, 200);
    let plus = producer.read_with(&cx, |p, _| {
        let laid = p.laid.borrow();
        let add = laid.headers[NETWORK].add.unwrap();
        point(px(add.x + add.width / 2.), px(add.y + add.height / 2.))
    });
    cx.simulate_mouse_down(plus, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(plus, MouseButton::Left, Modifiers::none());
    producer.update(&mut cx, |p, cx| {
        assert_eq!(p.model.borrow().add_presses, 1);
        p.replace_sections(four([3, 2, 2, 0]), cx);
        assert!(p.expandable(NETWORK));
        assert_eq!(p.count(), if folded { 5 } else { 7 });
        assert_eq!(p.all_entries().count(), 7);
    });
}

#[gpui::test]
fn the_last_share_leaves_an_open_network_heading(cx: &mut TestAppContext) {
    last_share_leaves(false, cx);
}

#[gpui::test]
fn the_last_share_leaves_a_folded_network_heading(cx: &mut TestAppContext) {
    last_share_leaves(true, cx);
}

#[gpui::test]
fn a_folded_section_that_empties_draws_its_heading_again(cx: &mut TestAppContext) {
    let (producer, mut cx) = open(four([3, 2, 1, 0]), 700., 14, cx);
    producer.update(&mut cx, |p, cx| p.toggle_heading(NETWORK, cx));
    let drawn = Rc::new(Cell::new(0));
    let seen = drawn.clone();
    cx.update(|_, cx| {
        cx.observe(&producer, move |_, _| seen.set(seen.get() + 1))
            .detach()
    });
    producer.update(&mut cx, |p, cx| p.replace_sections(four([3, 2, 1, 0]), cx));
    assert_eq!(drawn.get(), 0, "an equal refresh draws nothing");
    producer.update(&mut cx, |p, cx| p.replace_sections(four([3, 2, 0, 0]), cx));
    assert_eq!(drawn.get(), 1, "the disclosure mark has to leave");
}

#[gpui::test]
fn the_keyboard_survives_the_last_drive_with_every_section_folded(cx: &mut TestAppContext) {
    let (producer, mut cx) = open(four([3, 2, 1, 2]), 700., 14, cx);
    let three = || four([3, 2, 1, 0])[..3].to_vec();
    producer.update(&mut cx, |p, cx| {
        for index in 0..4 {
            p.toggle_heading(index, cx);
        }
        for _ in 0..3 {
            assert!(p.heading_key("down", cx));
        }
        assert_eq!((held(p), p.count()), (Some(DEVICES), 0));
        p.replace_sections(three(), cx);
        assert_eq!(
            held(p),
            Some(NETWORK),
            "the nearest heading takes the cursor"
        );
        // A row cursor past the drawn rows holds nothing, so each key has to find a heading.
        for (key, action) in [("down", "cursorDown"), ("up", "cursorUp"), ("left", "")] {
            p.model.borrow_mut().heading_cursor = None;
            p.model.borrow_mut().cursor = Some(6);
            if !p.heading_key(key, cx) {
                p.key_action(action, cx);
            }
            let at = held(p).unwrap_or_else(|| panic!("{key} reaches a heading"));
            assert!(p.expandable(at) && p.cursor().is_none(), "{key}");
        }
    });
}

#[gpui::test]
fn left_from_a_lone_recent_row_reaches_the_folded_heading_below(cx: &mut TestAppContext) {
    let mut sections = four([0, 3, 0, 0]);
    sections.truncate(2);
    sections[0] = section(Heading::None, Group::Home, 1);
    let (producer, mut cx) = open(sections, 700., 14, cx);
    producer.update(&mut cx, |p, cx| {
        p.toggle_heading(FAVORITES, cx);
        p.set_cursor(0, cx);
        assert!(p.heading_key("left", cx), "Left has a heading to reach");
        assert_eq!((held(p), p.cursor()), (Some(FAVORITES), None));
        assert!(p.heading_key("right", cx));
        assert_eq!((held(p), p.cursor()), (None, Some(1)));
    });
}

#[gpui::test]
fn a_refresh_moves_the_heading_cursor_with_its_heading(cx: &mut TestAppContext) {
    let (producer, mut cx) = open(four([3, 2, 1, 2]), 700., 14, cx);
    producer.update(&mut cx, |p, cx| {
        p.set_cursor(6, cx);
        assert!(p.heading_key("left", cx));
        assert_eq!(held(p), Some(DEVICES));
        let mut fewer = four([3, 2, 1, 2]);
        fewer.remove(FAVORITES);
        p.replace_sections(fewer, cx);
        assert_eq!(held(p), Some(DEVICES - 1));
        p.replace_sections(four([3, 2, 1, 2]), cx);
        assert_eq!(held(p), Some(DEVICES));
    });
}

#[gpui::test]
fn an_unrelated_refresh_keeps_the_hovered_row(cx: &mut TestAppContext) {
    let (producer, mut cx) = open(four([3, 2, 1, 2]), 700., 14, cx);
    producer.update(&mut cx, |p, cx| {
        p.model.borrow_mut().hovered = Some(1);
        let mut resized = four([3, 2, 1, 2]);
        resized[DEVICES].rows[0].size = Some(12_000_000_000);
        p.replace_sections(resized, cx);
        assert_eq!(
            p.model.borrow().hovered,
            Some(1),
            "nothing above the pointer moved"
        );
        p.model.borrow_mut().hovered = Some(6);
        p.replace_sections(four([4, 1, 1, 2]), cx);
        assert_eq!(p.model.borrow().hovered, None, "the rows above moved");
    });
}

fn remembered(producer: &Producer) -> usize {
    producer.folded.choice.len()
}

#[gpui::test]
fn folded_titles_of_departed_plugins_stay_bounded(cx: &mut TestAppContext) {
    let (producer, mut cx) = open(four([3, 2, 1, 2]), 700., 14, cx);
    producer.update(&mut cx, |p, cx| {
        p.toggle_heading(DEVICES, cx);
        for title in 0..200 {
            let mut sections = four([3, 2, 1, 2]);
            sections.push(section(
                Heading::Plugin(format!("Plugin {title}")),
                Group::Plugin,
                1,
            ));
            p.replace_sections(sections, cx);
            p.toggle_heading(4, cx);
        }
        p.replace_sections(four([3, 2, 1, 2]), cx);
        assert!(remembered(p) <= 4 + 32, "{} titles kept", remembered(p));
        assert!(p.sections[DEVICES].rows.is_empty(), "DEVICES stays folded");
    });
}

#[gpui::test]
fn a_fold_at_large_text_moves_no_heading_on_its_first_frame(cx: &mut TestAppContext) {
    for rows in [[8, 0, 0, 2], [6, 3, 4, 4]] {
        for height in [500., 700.] {
            let sections: Vec<_> = four(rows)
                .into_iter()
                .filter(|section| !section.rows.is_empty())
                .collect();
            for index in 0..sections.len() {
                let name = format!("{rows:?} at {height}, section {index}");
                let (producer, mut cx) = open(sections.clone(), height, 20, cx);
                let toggle = |cx: &mut VisualTestContext| {
                    producer.update(cx, |p, cx| p.toggle_heading(index, cx));
                    draw(cx, 0);
                    headings(&producer, cx)
                };
                let opened = headings(&producer, &mut cx);
                assert_eq!(toggle(&mut cx), opened, "{name}: closing");
                draw(&mut cx, 60);
                let middle = headings(&producer, &mut cx);
                assert_eq!(toggle(&mut cx), middle, "{name}: reversed to open");
                draw(&mut cx, 40);
                let middle = headings(&producer, &mut cx);
                assert_eq!(toggle(&mut cx), middle, "{name}: reversed to close");
                draw(&mut cx, 180);
                let closed = headings(&producer, &mut cx);
                draw(&mut cx, 500);
                assert_eq!(headings(&producer, &mut cx), closed, "{name}: at rest");
                assert_eq!(toggle(&mut cx), closed, "{name}: opening");
                assert_eq!(toggle(&mut cx), closed, "{name}: undone in one instant");
                toggle(&mut cx);
                draw(&mut cx, 180);
                assert_eq!(headings(&producer, &mut cx), opened, "{name}: settled");
            }
        }
    }
}

fn paint_looks(count: usize, cx: &mut TestAppContext) -> usize {
    let plugin = |at| section(Heading::Plugin(format!("Plugin {at}")), Group::Plugin, 1);
    let (producer, mut cx) = open((0..count).map(plugin).collect(), 500., 14, cx);
    producer.update(&mut cx, |p, cx| {
        for index in 0..count {
            p.toggle_heading(index, cx);
        }
    });
    draw(&mut cx, 200);
    LOOKS.with(|looks| looks.set(0));
    draw(&mut cx, 0);
    LOOKS.with(Cell::get)
}

#[gpui::test]
fn painting_skips_every_heading_outside_the_viewport(cx: &mut TestAppContext) {
    let (single, double) = (paint_looks(40, cx), paint_looks(80, cx));
    assert!(single > 0);
    assert_eq!(
        double, single,
        "headings below the viewport are not looked at"
    );
}
