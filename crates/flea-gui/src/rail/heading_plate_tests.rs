//! The plate a heading paints under the keyboard or the pointer, and the ink that stands on it.
use super::*;
use crate::g2::rail_places::producer::{
    disclosure::audit_tests::{draw, four, open},
    Producer,
};
use crate::palette::color;
use flea::theme::ratio;
use gpui::{Entity, Modifiers, Quad, TestAppContext, VisualTestContext};

const NETWORK: usize = 2;

thread_local! {
    /// The inks drawn since the last look: each heading's mark, then its title.
    static INKS: RefCell<Vec<gpui::Hsla>> = const { RefCell::new(Vec::new()) };
}

pub(in super::super) fn inked(ink: gpui::Hsla) {
    INKS.with_borrow_mut(|inks| inks.push(ink));
}

fn focus(producer: &Entity<Producer>, at: usize, cx: &mut VisualTestContext) {
    producer.update(cx, |p, _| {
        let mut model = p.model.borrow_mut();
        (model.focused, model.pointer_focus) = (true, false);
        (model.cursor, model.heading_cursor) = (None, Some(at));
    });
    INKS.take();
    draw(cx, 0);
}

fn header(producer: &Entity<Producer>, at: usize, cx: &mut VisualTestContext) -> LaidHeader {
    producer.read_with(cx, |p, _| p.laid.borrow().headers[at].clone())
}

fn middle(header: &LaidHeader) -> f32 {
    header.rect.y + header.top_padding + header.text_height / 2.
}

/// A painted quad in logical pixels: left, top, right and bottom.
fn edges(quad: &Quad, scale: f32) -> [f32; 4] {
    let (at, size) = (quad.bounds.origin, quad.bounds.size);
    [
        at.x.0,
        at.y.0,
        at.x.0 + size.width.0,
        at.y.0 + size.height.0,
    ]
    .map(|edge| edge / scale)
}

fn quads(cx: &mut VisualTestContext) -> Vec<([f32; 4], gpui::Hsla)> {
    cx.update(|window, _| {
        let scale = window.scale_factor();
        let solid = |quad: Quad| Some((edges(&quad, scale), quad.background.as_solid()?));
        window
            .painted_quads()
            .into_iter()
            .filter_map(solid)
            .collect()
    })
}

/// The one wide, low quad behind the heading's text.
fn plate(header: &LaidHeader, cx: &mut VisualTestContext) -> ([f32; 4], gpui::Hsla) {
    let at = middle(header);
    let mut found = quads(cx);
    found.retain(|([left, top, right, bottom], _)| {
        right - left > 100. && bottom - top < 60. && *top < at && at < *bottom
    });
    assert_eq!(found.len(), 1, "{}: {found:?}", header.text);
    found[0]
}

#[gpui::test]
fn a_focused_heading_is_readable_on_its_plate_in_every_theme(cx: &mut TestAppContext) {
    let (producer, mut cx) = open(four([3, 2, 1, 2]), 700., 14, cx);
    cx.update(|window, _| window.activate_window());
    let mut faint = Vec::new();
    for (name, theme) in ink_tests::mount_themes() {
        cx.update(|_, cx| cx.set_global(theme));
        focus(&producer, NETWORK, &mut cx);
        let inks = INKS.take();
        // The harness may draw more than once: four marks and four titles each time.
        assert!(!inks.is_empty() && inks.len().is_multiple_of(8), "{name}");
        let inks = &inks[inks.len() - 8..];
        for quiet in [0, 1, 3] {
            assert_eq!(inks[2 * quiet..][..2], [theme.muted; 2], "{name}: at rest");
        }
        let network = header(&producer, NETWORK, &mut cx);
        let (_, wash) = plate(&network, &mut cx);
        let ground = color(wash).over(color(theme.surface)).quantized();
        let add = network.add.unwrap();
        let plus = quads(&mut cx)
            .into_iter()
            .find(|([left, top, right, _], _)| {
                right - left > 4. && *left >= add.x && *top >= add.y && *right <= add.x + add.width
            });
        let [mark, title] = [inks[2 * NETWORK], inks[2 * NETWORK + 1]];
        let (_, plus) = plus.expect("the plus is painted");
        assert_eq!((mark, plus), (title, title), "{name}: one ink");
        for (part, ink, least) in [
            ("mark", mark, 3.),
            ("title", title, 4.5),
            ("plus", plus, 3.),
        ] {
            let contrast = ratio(color(ink), ground);
            println!("{name}: {part} {contrast:.2}");
            if contrast < least {
                faint.push(format!("{name}: {part} {contrast:.2} of {least}"));
            }
        }
    }
    assert!(faint.is_empty(), "{faint:#?}");
}

/// Every heading's plate under the keyboard, or the pointer, in one window: the heading, its plate and the divider.
fn plates(
    (base, height): (u32, f32),
    (mirrored, hovered): (bool, bool),
    cx: &mut TestAppContext,
) -> Vec<(LaidHeader, [f32; 4], [f32; 4])> {
    let (producer, mut cx) = open(four([3, 2, 1, 2]), height, base, cx);
    cx.update(|window, cx| {
        window.activate_window();
        window.set_layout_mirrored(mirrored);
        cx.set_global(crate::list::hover_wash::HoverWash(true));
    });
    let mut measured = Vec::new();
    for at in 0..4 {
        focus(&producer, at, &mut cx);
        let header = header(&producer, at, &mut cx);
        if hovered {
            producer.update(&mut cx, |p, _| p.model.borrow_mut().focused = false);
            let across = cx.update(|window, _| window.viewport_size().width);
            let left = px(header.rect.x + 2.);
            let x = if mirrored { across - left } else { left };
            cx.simulate_mouse_move(point(x, px(middle(&header))), None, Modifiers::none());
            draw(&mut cx, 0);
        }
        let mut tall = quads(&mut cx);
        tall.retain(|([left, top, right, bottom], _)| {
            bottom - top >= height - 1. && right - left < 2.
        });
        assert_eq!(tall.len(), 1, "one divider: {tall:?}");
        let (plate, _) = plate(&header, &mut cx);
        measured.push((header, plate, tall[0].0));
    }
    measured
}

#[gpui::test]
fn every_heading_stands_at_the_middle_of_plates_of_one_height(cx: &mut TestAppContext) {
    // The last height leaves large headings less than a row.
    for size in [(12, 700.), (14, 700.), (20, 700.), (20, 500.)] {
        for hovered in [false, true] {
            let mut heights = Vec::new();
            for (at, (header, [_, top, _, bottom], _)) in
                plates(size, (false, hovered), cx).into_iter().enumerate()
            {
                let (above, below) = (middle(&header) - top, bottom - middle(&header));
                let name = format!("{size:?}, hovered {hovered}: {}", header.text);
                assert!((above - below).abs() <= 0.5, "{name}: {above} over {below}");
                let end = header.rect.y + header.rect.height;
                assert!(bottom <= end && (at == 0 || top >= header.rect.y), "{name}");
                heights.push(bottom - top);
            }
            let even = heights.iter().all(|h| (h - heights[1]).abs() <= 0.5);
            assert!(even, "{size:?}, hovered {hovered}: {heights:?}");
        }
    }
}

fn ends_at_the_divider(hovered: bool, cx: &mut TestAppContext) {
    for mirrored in [false, true] {
        for (header, [left, _, right, _], [divider, _, end, _]) in
            plates((14, 700.), (mirrored, hovered), cx)
        {
            // NETWORK has its own test, with the plus.
            if header.section == NETWORK {
                continue;
            }
            let plate = if mirrored {
                end - left
            } else {
                right - divider
            };
            assert_eq!(plate, 0., "{}, mirrored {mirrored}", header.text);
        }
    }
}

#[gpui::test]
fn a_focused_heading_plate_ends_at_the_divider(cx: &mut TestAppContext) {
    ends_at_the_divider(false, cx);
}

#[gpui::test]
fn a_hovered_heading_plate_ends_at_the_divider(cx: &mut TestAppContext) {
    ends_at_the_divider(true, cx);
}

#[gpui::test]
fn the_network_plate_is_as_wide_as_the_others(cx: &mut TestAppContext) {
    for (mirrored, hovered) in [(false, false), (true, false), (false, true), (true, true)] {
        let plates = plates((14, 700.), (mirrored, hovered), cx);
        let sides = |at: usize| {
            let [left, _, right, _] = plates[at].1;
            (left, right)
        };
        for other in [0, 1, 3] {
            assert_eq!(
                sides(NETWORK),
                sides(other),
                "mirrored {mirrored}, hovered {hovered}"
            );
        }
    }
}

#[gpui::test]
fn the_plus_keeps_its_own_press_box_on_the_network_plate(cx: &mut TestAppContext) {
    let (producer, mut cx) = open(four([3, 2, 1, 2]), 700., 14, cx);
    cx.update(|window, _| window.activate_window());
    focus(&producer, NETWORK, &mut cx);
    let network = header(&producer, NETWORK, &mut cx);
    let press = add_hit(network.add.unwrap());
    let ([left, top, right, bottom], _) = plate(&network, &mut cx);
    assert!(left <= press.x && press.x + press.width <= right);
    assert!(top <= press.y && press.y + press.height <= bottom);
    assert!(network.hit.x + network.hit.width <= press.x, "two targets");
    let count = producer.read_with(&cx, |p, _| p.count());
    let at = box_of(press).center();
    cx.simulate_mouse_down(at, gpui::MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(at, gpui::MouseButton::Left, Modifiers::none());
    producer.read_with(&cx, |p, _| {
        assert_eq!((p.model.borrow().add_presses, p.count()), (1, count));
    });
    cx.simulate_mouse_down(
        point(px(press.x - 2.), at.y),
        gpui::MouseButton::Left,
        Modifiers::none(),
    );
    producer.read_with(&cx, |p, _| {
        assert_eq!((p.model.borrow().add_presses, p.count()), (1, count - 1));
    });
}
