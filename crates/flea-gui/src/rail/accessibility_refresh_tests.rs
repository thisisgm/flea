//! A refresh that moves the held heading keeps its focus ring and its active control in the viewport.
use super::*;
use crate::g2::rail_places::producer::disclosure::audit_tests::{
    draw, four, open, DEVICES, FAVORITES,
};
use flea::ui_logic_rail_places::order::RailSection;
use gpui::{Entity, InputEvent, Modifiers, MouseButton, TestAppContext, VisualTestContext};

const HEIGHT: f32 = 700.;

/// The rail holds the keyboard on DEVICES, in a frame that has settled.
fn held(
    sections: Vec<RailSection>,
    cx: &mut TestAppContext,
) -> (Entity<Producer>, &mut VisualTestContext) {
    let (producer, cx) = open(sections, HEIGHT, 14, cx);
    producer.update(cx, |p, cx| {
        p.model.borrow_mut().focused = true;
        p.set_cursor(p.count() - 1, cx);
        assert!(p.heading_key("left", cx));
    });
    draw(cx, 0);
    draw(cx, 200);
    assert!(!producer.read_with(cx, |p, _| p.model.borrow().reveal_cursor));
    shows_devices(&producer, "before", cx);
    (producer, cx)
}

fn refresh(producer: &Entity<Producer>, sections: Vec<RailSection>, cx: &mut VisualTestContext) {
    producer.update(cx, |p, cx| p.replace_sections(sections, cx));
}

fn shown(producer: &Entity<Producer>, cx: &mut VisualTestContext) -> bool {
    producer.read_with(cx, |p, _| {
        let at = p.model.borrow().heading_cursor.unwrap();
        p.laid.borrow().headers[at].visible
    })
}

fn scroll(producer: &Entity<Producer>, cx: &mut VisualTestContext) -> f32 {
    producer.read_with(cx, |p, _| p.model.borrow().scroll)
}

fn shows_devices(producer: &Entity<Producer>, when: &str, cx: &mut VisualTestContext) {
    producer.read_with(cx, |p, _| {
        let (model, laid) = (p.model.borrow(), p.laid.borrow());
        let header = &laid.headers[model.heading_cursor.unwrap()];
        let (top, bottom) = (header.hit.y, header.hit.y + header.hit.height);
        assert_eq!(header.text, "DEVICES");
        assert!(
            top >= 0. && bottom <= HEIGHT,
            "{when}: DEVICES at {top}..{bottom}"
        );
        let active: Vec<_> = controls(&laid, &model, p)
            .into_iter()
            .filter(|control| control.focused)
            .map(|control| control.node.label().unwrap().to_string())
            .collect();
        assert_eq!(active, ["DEVICES"], "{when}: the active control");
    });
}

fn follows(before: Vec<RailSection>, after: Vec<RailSection>, cx: &mut TestAppContext) {
    let (producer, cx) = held(before, cx);
    let mut renamed = after.clone();
    renamed[0].rows[0].label = "Renamed".into();
    // Two refreshes in one update share the next frame.
    producer.update(cx, |p, cx| {
        p.replace_sections(after, cx);
        p.replace_sections(renamed, cx);
    });
    draw(cx, 0);
    shows_devices(&producer, "after the refresh", cx);
    producer.update(cx, |p, cx| assert!(p.heading_key("enter", cx)));
    draw(cx, 200);
    shows_devices(&producer, "after Enter", cx);
}

#[gpui::test]
fn a_section_inserted_above_keeps_the_held_heading_in_view(cx: &mut TestAppContext) {
    let mut fewer = four([3, 2, 1, 2]);
    fewer.remove(FAVORITES);
    follows(fewer, four([3, 32, 1, 2]), cx);
}

#[gpui::test]
fn rows_added_above_keep_the_held_heading_in_view(cx: &mut TestAppContext) {
    follows(four([3, 2, 1, 2]), four([3, 2, 32, 2]), cx);
}

#[gpui::test]
fn rows_removed_above_keep_the_held_heading_in_view(cx: &mut TestAppContext) {
    follows(four([3, 2, 60, 40]), four([3, 2, 10, 40]), cx);
}

fn wheel(by: f32) -> gpui::ScrollEvent {
    gpui::ScrollEvent {
        position: point(px(100.), px(300.)),
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(by))),
        modifiers: Modifiers::none(),
        touch_phase: gpui::TouchPhase::Moved,
        source: gpui::ScrollSource::Pointer,
    }
}

#[gpui::test]
fn a_refresh_leaves_a_heading_the_wheel_scrolled_away(cx: &mut TestAppContext) {
    for frame_between in [true, false] {
        let (producer, cx) = held(four([3, 2, 32, 2]), cx);
        assert!(scroll(&producer, cx) > 0.);
        cx.update(|window, cx| {
            window.dispatch_event(wheel(5000.).to_platform_input(), cx);
            assert_eq!(producer.read(cx).model.borrow().scroll, 0.);
            if frame_between {
                window.draw(cx).clear(cx);
            }
            producer.update(cx, |p, cx| p.replace_sections(four([3, 2, 40, 2]), cx));
        });
        draw(cx, 0);
        assert_eq!(scroll(&producer, cx), 0., "frame between: {frame_between}");
        assert!(!shown(&producer, cx));
    }
}

#[gpui::test]
fn a_refresh_that_moves_nothing_leaves_a_heading_cut_by_the_wheel(cx: &mut TestAppContext) {
    let (producer, cx) = held(four([3, 2, 32, 2]), cx);
    let bottom = producer.read_with(cx, |p, _| {
        let hit = p.laid.borrow().headers[DEVICES].hit;
        hit.y + hit.height
    });
    cx.simulate_event(wheel(HEIGHT - bottom + 10.));
    draw(cx, 0);
    let before = scroll(&producer, cx);
    assert!(shown(&producer, cx));
    let mut resized = four([3, 2, 32, 2]);
    resized[DEVICES].rows[0].size = Some(12_000_000_000);
    refresh(&producer, resized, cx);
    draw(cx, 0);
    assert_eq!(scroll(&producer, cx), before);
    refresh(&producer, four([3, 2, 33, 2]), cx);
    draw(cx, 0);
    shows_devices(&producer, "once it moves", cx);
}

#[gpui::test]
fn a_pointer_fold_above_stays_where_it_was_pressed(cx: &mut TestAppContext) {
    for reduced in [false, true] {
        let (producer, cx) = open(four([3, 32, 1, 2]), HEIGHT, 14, cx);
        cx.update(|_, cx| cx.set_reduce_motion(reduced));
        producer.update(cx, |p, cx| {
            p.model.borrow_mut().focused = true;
            p.toggle_heading(FAVORITES, cx);
            p.set_cursor(p.count() - 1, cx);
            assert!(p.heading_key("left", cx));
        });
        draw(cx, 0);
        draw(cx, 200);
        shows_devices(&producer, "before", cx);
        let favorites = producer.read_with(cx, |p, _| {
            box_of(p.laid.borrow().headers[FAVORITES].hit).center()
        });
        cx.simulate_mouse_down(favorites, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_up(favorites, MouseButton::Left, Modifiers::none());
        draw(cx, 0);
        draw(cx, 200);
        assert_eq!(scroll(&producer, cx), 0., "reduced motion: {reduced}");
        assert!(!shown(&producer, cx));
    }
}
