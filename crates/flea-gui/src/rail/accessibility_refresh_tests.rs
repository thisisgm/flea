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
    height: f32,
    cx: &mut TestAppContext,
) -> (Entity<Producer>, VisualTestContext) {
    let (producer, mut cx) = open(sections, height, 14, cx);
    producer.update(&mut cx, |p, cx| {
        p.model.borrow_mut().focused = true;
        p.set_cursor(p.count() - 1, cx);
        assert!(p.heading_key("left", cx));
    });
    draw(&mut cx, 0);
    cx.run_until_parked_with_frame();
    draw(&mut cx, 200);
    cx.run_until_parked_with_frame();
    assert!(!producer.read_with(&cx, |p, _| p.model.borrow().reveal_cursor));
    shows_devices(&producer, "before", &mut cx);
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
            top >= 0. && bottom <= laid.height,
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
    let (producer, mut cx) = held(before, HEIGHT, cx);
    let mut renamed = after.clone();
    renamed[0].rows[0].label = "Renamed".into();
    // Two refreshes in one update share the next frame.
    producer.update(&mut cx, |p, cx| {
        p.replace_sections(after, cx);
        p.replace_sections(renamed, cx);
    });
    draw(&mut cx, 0);
    shows_devices(&producer, "after the refresh", &mut cx);
    producer.update(&mut cx, |p, cx| assert!(p.heading_key("enter", cx)));
    draw(&mut cx, 200);
    shows_devices(&producer, "after Enter", &mut cx);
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
        let (producer, mut cx) = held(four([3, 2, 32, 2]), HEIGHT, cx);
        assert!(scroll(&producer, &mut cx) > 0.);
        cx.update(|window, cx| {
            window.dispatch_event(wheel(5000.).to_platform_input(), cx);
            assert_eq!(producer.read(cx).model.borrow().scroll, 0.);
            if frame_between {
                window.draw(cx);
            }
            producer.update(cx, |p, cx| p.replace_sections(four([3, 2, 40, 2]), cx));
        });
        draw(&mut cx, 0);
        assert_eq!(
            scroll(&producer, &mut cx),
            0.,
            "frame between: {frame_between}"
        );
        assert!(!shown(&producer, &mut cx));
    }
}

#[gpui::test]
fn a_refresh_that_moves_nothing_leaves_a_heading_cut_by_the_wheel(cx: &mut TestAppContext) {
    let (producer, mut cx) = held(four([3, 2, 32, 2]), HEIGHT, cx);
    let bottom = producer.read_with(&cx, |p, _| {
        let hit = p.laid.borrow().headers[DEVICES].hit;
        hit.y + hit.height
    });
    cx.simulate_event(wheel(HEIGHT - bottom + 10.));
    draw(&mut cx, 0);
    let before = scroll(&producer, &mut cx);
    assert!(shown(&producer, &mut cx));
    let mut resized = four([3, 2, 32, 2]);
    resized[DEVICES].rows[0].size = Some(12_000_000_000);
    refresh(&producer, resized, &mut cx);
    draw(&mut cx, 0);
    assert_eq!(scroll(&producer, &mut cx), before);
    refresh(&producer, four([3, 2, 33, 2]), &mut cx);
    draw(&mut cx, 0);
    shows_devices(&producer, "once it moves", &mut cx);
}

#[gpui::test]
fn a_refresh_and_a_wheel_turn_share_a_frame_in_either_order(cx: &mut TestAppContext) {
    let rows = [3, 2, 32, 2];
    for wheel_first in [false, true] {
        // Give the settled fixture the 533 px scroll the one-pixel turn starts from.
        let (producer, mut cx) = held(four(rows), 728., cx);
        assert_eq!(scroll(&producer, &mut cx), 533.);
        let cursor = |p: &Producer| p.laid.borrow().cursor_y.unwrap();
        let before = producer.read_with(&cx, |p, _| cursor(p));
        cx.update(|window, cx| {
            let turn = wheel(1.).to_platform_input();
            if wheel_first {
                window.dispatch_event(turn, cx);
                producer.update(cx, |p, cx| p.replace_sections(relabelled(rows, 9), cx));
            } else {
                producer.update(cx, |p, cx| p.replace_sections(relabelled(rows, 9), cx));
                window.dispatch_event(turn, cx);
            }
            let p = producer.read(cx);
            assert_eq!(p.model.borrow().scroll, 532., "wheel first: {wheel_first}");
            assert_eq!(cursor(p), before + 1.);
        });
        draw(&mut cx, 0);
        assert_eq!(
            scroll(&producer, &mut cx),
            532.,
            "wheel first: {wheel_first}"
        );
        shows_devices(&producer, "after both", &mut cx);
    }
}

/// The same rows with a new name on the first drive.
fn relabelled(rows: [usize; 4], label: usize) -> Vec<RailSection> {
    let mut sections = four(rows);
    sections[DEVICES].rows[0].label = format!("Drive {label}");
    sections
}

/// DEVICES holds the keyboard while the pointer opens FAVORITES above it; no frame is drawn after the click.
fn unfolding(reduced: bool, cx: &mut TestAppContext) -> (Entity<Producer>, VisualTestContext) {
    let (producer, mut cx) = open(four([3, 32, 1, 2]), HEIGHT, 14, cx);
    cx.update(|_, cx| cx.set_reduce_motion(reduced));
    producer.update(&mut cx, |p, cx| {
        p.model.borrow_mut().focused = true;
        p.toggle_heading(FAVORITES, cx);
        p.set_cursor(p.count() - 1, cx);
        assert!(p.heading_key("left", cx));
    });
    draw(&mut cx, 0);
    draw(&mut cx, 200);
    shows_devices(&producer, "before", &mut cx);
    let favorites = producer.read_with(&cx, |p, _| {
        box_of(p.laid.borrow().headers[FAVORITES].hit).center()
    });
    cx.simulate_mouse_down(favorites, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(favorites, MouseButton::Left, Modifiers::none());
    (producer, cx)
}

#[gpui::test]
fn a_pointer_fold_above_stays_where_it_was_pressed(cx: &mut TestAppContext) {
    for reduced in [false, true] {
        let (producer, mut cx) = unfolding(reduced, cx);
        draw(&mut cx, 0);
        draw(&mut cx, 200);
        assert_eq!(scroll(&producer, &mut cx), 0., "reduced motion: {reduced}");
        assert!(!shown(&producer, &mut cx));
    }
}

/// The window paints a refresh at once, so the clock moves first: the fold and the refresh share one frame.
fn refresh_after(
    ms: u64,
    producer: &Entity<Producer>,
    sections: Vec<RailSection>,
    cx: &mut VisualTestContext,
) {
    cx.advance_clock(std::time::Duration::from_millis(ms));
    refresh(producer, sections, cx);
    draw(cx, 0);
}

#[gpui::test]
fn a_refresh_during_a_pointer_fold_leaves_the_pressed_heading_in_place(cx: &mut TestAppContext) {
    // One refresh as DEVICES leaves the viewport, then one in each frame, the last included.
    for frames in [
        vec![(32, false), (16, true), (200, false)],
        vec![(8, true); 25],
    ] {
        let (producer, mut cx) = unfolding(false, cx);
        let pressed = |cx: &mut VisualTestContext| {
            producer.read_with(cx, |p, _| p.laid.borrow().headers[FAVORITES].hit.y)
        };
        draw(&mut cx, 0);
        let start = pressed(&mut cx);
        let mut time = 0;
        for (frame, (ms, refreshed)) in frames.into_iter().enumerate() {
            time += ms;
            if refreshed {
                let sections = relabelled([3, 32, 1, 2], frame);
                refresh_after(ms, &producer, sections, &mut cx);
            } else {
                draw(&mut cx, ms);
            }
            let at = (scroll(&producer, &mut cx), pressed(&mut cx));
            assert_eq!(at, (0., start), "at {time} ms");
        }
        assert!(!shown(&producer, &mut cx));
    }
}

#[gpui::test]
fn the_keyboard_still_scrolls_during_a_pointer_fold(cx: &mut TestAppContext) {
    let (producer, mut cx) = unfolding(false, cx);
    draw(&mut cx, 0);
    draw(&mut cx, 32);
    producer.update(&mut cx, |p, cx| {
        assert!(p.heading_key("up", cx));
        assert!(p.heading_key("down", cx));
    });
    refresh_after(16, &producer, relabelled([3, 32, 1, 2], 9), &mut cx);
    shows_devices(&producer, "in motion", &mut cx);
    draw(&mut cx, 200);
    shows_devices(&producer, "at rest", &mut cx);
    refresh(&producer, four([3, 32, 9, 2]), &mut cx);
    draw(&mut cx, 0);
    shows_devices(&producer, "after a later refresh", &mut cx);
}

#[gpui::test]
fn a_cursor_that_changes_place_during_a_pointer_fold_scrolls_nothing(cx: &mut TestAppContext) {
    for on_row in [true, false] {
        let (producer, mut cx) = unfolding(false, cx);
        let mut moved = four([3, 32, 2, 2]);
        if on_row {
            producer.update(&mut cx, |p, cx| p.set_cursor(p.count() - 1, cx));
        } else {
            moved.remove(DEVICES);
        }
        draw(&mut cx, 0);
        draw(&mut cx, 32);
        refresh_after(16, &producer, moved, &mut cx);
        for ms in [0, 200] {
            draw(&mut cx, ms);
            assert_eq!(scroll(&producer, &mut cx), 0., "on a row: {on_row}");
        }
    }
}
