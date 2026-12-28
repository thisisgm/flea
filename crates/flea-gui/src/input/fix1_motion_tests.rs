//! Mounted regression cases sharing the parent fixture.
use super::*;

#[gpui::test]
fn fix1_motion_without_a_hover_change_notifies_nothing(cx: &mut TestAppContext) {
    let (shell, cx) = mounted(cx);
    let frame = shell.read_with(cx, |shell, _| {
        shell.panes[0].as_ref().unwrap().input.frame.unwrap()
    });
    let notified = Rc::new(std::cell::Cell::new(0usize));
    let seen = notified.clone();
    let _subscription = cx.update(|_, cx| cx.observe(&shell, move |_, _| seen.set(seen.get() + 1)));
    let row = |x: f32| {
        point(
            frame.bounds.left() + px(x),
            frame.bounds.top() + px(frame.row * 2.5),
        )
    };
    cx.simulate_mouse_move(row(40.), None, Modifiers::none());
    cx.run_until_parked();
    let first = notified.get();
    assert!(first > 0, "entering a row changes its hover");
    for x in [50., 60., 70., 80., 90.] {
        cx.simulate_mouse_move(row(x), None, Modifiers::none());
    }
    cx.run_until_parked();
    assert_eq!(
        notified.get(),
        first,
        "five moves inside one row notified {}",
        notified.get() - first
    );
    let chrome = point(frame.bounds.left() + px(40.), px(5.));
    cx.simulate_mouse_move(chrome, None, Modifiers::none());
    cx.run_until_parked();
    let left = notified.get();
    for x in [50., 60., 70., 80.] {
        cx.simulate_mouse_move(point(px(x), px(5.)), None, Modifiers::none());
    }
    cx.run_until_parked();
    assert_eq!(
        notified.get(),
        left,
        "motion over the chrome notified the shell"
    );
}

// r1-5: SelectionBand.qml:122-128 steps the edge scroll per presented frame by frame time, at any refresh rate.
#[gpui::test]
fn fix1_band_edge_scroll_steps_per_presented_frame_by_measured_time(cx: &mut TestAppContext) {
    let (shell, cx) = mounted(cx);
    let frame = shell.read_with(cx, |shell, _| {
        shell.panes[0].as_ref().unwrap().input.frame.unwrap()
    });
    cx.update(|_, cx| {
        shell.update(cx, |shell, cx| {
            let host = shell.panes[0].as_mut().unwrap();
            host.input.band = Some(crate::input::Band {
                start: frame.bounds.origin,
                pointer: point(
                    frame.bounds.left() + px(60.),
                    frame.bounds.bottom() + px(40.),
                ),
                anchor: (60., 10.),
                end: (60., 10.),
                before: Vec::new(),
                before_lone: false,
                cursor: 0,
                active: true,
                modifiers: gpui::Modifiers::none(),
                direction: 1.,
                last: None,
                cells: None,
                basis: None,
            });
            cx.notify();
        })
    });
    cx.run_until_parked();
    for _ in 0..3 {
        cx.executor().advance_clock(Duration::from_millis(8));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
    }
    let scroll = shell.read_with(cx, |shell, _| {
        shell.panes[0].as_ref().unwrap().pane.scroll_y
    });
    let wanted = crate::input::EDGE_RATE * 0.024;
    assert!(
        (scroll - wanted).abs() < 0.5,
        "scrolled {scroll}px in three 8ms frames, wanted {wanted}"
    );
}

// The scrollbar hides as soon as its hold ends.
#[gpui::test]
fn fix1_scrollbar_hides_on_the_first_frame_after_the_hold(cx: &mut TestAppContext) {
    let (shell, cx) = mounted(cx);
    let frame = shell.read_with(cx, |shell, _| {
        shell.panes[0].as_ref().unwrap().input.frame.unwrap()
    });
    let at = point(
        frame.bounds.left() + px(60.),
        frame.bounds.top() + px(frame.row * 2.5),
    );
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Lines(gpui::point(0., -1.)),
        ..Default::default()
    });
    cx.run_until_parked();
    let draw = |cx: &mut gpui::VisualTestContext| {
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        })
    };
    cx.update(|_, cx| cx.set_reduce_motion(false));
    let glide = Duration::from_millis(crate::input::scroll::RETURN_MS as u64);
    cx.executor().advance_clock(glide);
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
    let remaining = shell.read_with(cx, |shell, cx| {
        let input = &shell.panes[0].as_ref().unwrap().input;
        let elapsed = cx
            .background_executor()
            .now()
            .saturating_duration_since(input.moved_at.unwrap());
        Duration::from_millis(1000).saturating_sub(elapsed)
    });
    cx.executor().advance_clock(remaining);
    cx.run_until_parked();
    draw(cx);
    shell.read_with(cx, |shell, cx| {
        let input = &shell.panes[0].as_ref().unwrap().input;
        let now = cx.background_executor().now();
        assert_eq!(input.opacity(now, false), 0.);
        assert!(!input.animating(now, false));
    });
}

// A long listing keeps a thin thumb at rest, as Grid does, so its depth and place stay visible.
#[gpui::test]
fn a_resting_list_keeps_a_thin_thumb_that_use_widens(cx: &mut TestAppContext) {
    let (shell, cx) = mounted(cx);
    let thumb = |cx: &mut gpui::VisualTestContext| {
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
            let shell = shell.read(cx);
            let input = &shell.panes[0].as_ref().unwrap().input;
            let drawn = input.drawn.unwrap();
            assert!(drawn.visible, "the fixture overflows");
            let scale = window.scale_factor();
            let near = |a: f32, b: gpui::Pixels| (a / scale - f32::from(b)).abs() < 0.6;
            let ink = window.painted_quads().iter().find_map(|quad| {
                let same = near(quad.bounds.origin.x.0, drawn.knob.left())
                    && near(quad.bounds.size.width.0, drawn.knob.size.width)
                    && near(quad.bounds.size.height.0, drawn.knob.size.height);
                quad.background.as_solid().filter(|_| same)
            });
            let theme = cx.try_global::<crate::palette::Theme>().copied();
            let rest = theme.unwrap_or_default().metadata;
            (drawn.knob.size.width, ink.map(|ink| ink == rest))
        })
    };
    assert_eq!(thumb(cx), (px(2.), Some(true)), "at rest");
    let at = shell.read_with(cx, |shell, _| {
        let frame = shell.panes[0].as_ref().unwrap().input.frame.unwrap();
        frame.bounds.center()
    });
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Lines(gpui::point(0., -1.)),
        ..Default::default()
    });
    cx.run_until_parked();
    assert_eq!(thumb(cx), (px(6.), Some(false)), "in use");
}

// r1-8: the list frame starts where the composition puts the pane's rows.
#[gpui::test]
fn fix1_list_frame_follows_the_composition_rows(cx: &mut TestAppContext) {
    let (shell, cx) = mounted(cx);
    let (frame, rows) = cx.update(|window, cx| {
        shell.update(cx, |shell, _| {
            let frame = shell.panes[0].as_ref().unwrap().input.frame.unwrap();
            let rows = shell
                .geometry(window)
                .rows(0, false, shell.slots.strip_height_for(0));
            (frame, rows)
        })
    });
    assert_eq!(f32::from(frame.bounds.origin.x), rows.x);
    assert_eq!(f32::from(frame.bounds.origin.y), rows.y);
}
