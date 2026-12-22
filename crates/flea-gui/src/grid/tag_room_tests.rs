//! A first tag that lands under a view nobody moved leaves the rows on screen, a wheel glide and a touchpad tail where they are.
use super::super::{
    geometry::{Density, Metrics},
    join_tests::frame,
    layout::Layout,
    wrap_tests::configured,
    Glide, GridView, Shown,
};
use crate::{
    input::scroll::{out_cubic, RETURN_MS},
    pane::Held,
    state::Shell,
};
use flea::protocol::RowFacts;
use gpui::{point, px, ScrollDelta, ScrollEvent, TestAppContext, TouchPhase, WindowHandle};
use std::{rc::Rc, time::Duration};

const TOTAL: usize = 12_000;
/// Each density, whether its plate must grow to hold a dot, and the review's four scrolls on a 908 by 560 view.
const DENSITIES: [(&str, bool, [f32; 2]); 4] = [
    ("tight", true, [12109., 13209.]),
    ("compact", true, [13509., 13909.]),
    ("normal", false, [14909., 14909.]),
    ("comfortable", false, [16309., 16309.]),
];

fn hold(cx: &mut TestAppContext, handle: WindowHandle<Shell>, tagged: bool) {
    handle
        .update(cx, |shell, _, cx| {
            let pane = &mut shell.panes[0].as_mut().unwrap().pane;
            let row = |at: usize| RowFacts {
                name: format!("file-{at}.txt"),
                tags: (tagged && at == 0).then(|| vec!["Red".into()]),
                ..Default::default()
            };
            pane.held = Rc::new(Held {
                listing: pane.held.listing,
                total: TOTAL,
                start: 0,
                rows: (0..1800).map(row).collect(),
            });
            cx.notify();
        })
        .unwrap();
}

fn opened(cx: &mut TestAppContext, density: &str) -> WindowHandle<Shell> {
    let (handle, _) = configured(cx, &format!(r#"{{"density":"{density}"}}"#));
    hold(cx, handle, false);
    frame(cx, handle);
    handle
}

/// The view, its layout and the scroll the last frame painted.
fn seen(cx: &mut TestAppContext, handle: WindowHandle<Shell>) -> (GridView, Layout, f32) {
    handle
        .update(cx, |shell, _, _| {
            let grid = shell.panes[0].as_ref().unwrap().grid.as_ref().unwrap();
            let painted = grid.state.borrow().scroll;
            let layout = grid.view.layout(Shown::All(TOTAL));
            (grid.view.clone(), layout, painted)
        })
        .unwrap()
}

/// Puts the cursor on a tile and lets the view follow it, then scrolls away as the bar does, cursor left behind.
fn park(cx: &mut TestAppContext, handle: WindowHandle<Shell>, cursor: usize, scroll: f32) {
    handle
        .update(cx, |shell, _, _| {
            shell.panes[0].as_mut().unwrap().pane.cursor = cursor;
        })
        .unwrap();
    frame(cx, handle);
    handle
        .update(cx, |shell, _, _| {
            let host = shell.panes[0].as_mut().unwrap();
            let view = &mut host.grid.as_mut().unwrap().view;
            (view.scroll, view.glide) = (scroll, None);
        })
        .unwrap();
    frame(cx, handle);
    assert_eq!(
        seen(cx, handle).2,
        scroll,
        "the view rests where it was put"
    );
}

fn wheel(
    cx: &mut TestAppContext,
    handle: WindowHandle<Shell>,
    delta: ScrollDelta,
    phase: TouchPhase,
) {
    handle
        .update(cx, |shell, window, cx| {
            let grid = shell.panes[0].as_ref().unwrap().grid.as_ref().unwrap();
            let event = ScrollEvent {
                position: grid.state.borrow().bounds.center(),
                delta,
                touch_phase: phase,
                ..Default::default()
            };
            shell.wheel(&event, window, cx);
        })
        .unwrap();
}

/// Where a scroll lands once every tile has its new height: the same first row, as far past its top.
fn kept(before: &Layout, after: &Layout, scroll: f32) -> f32 {
    let row = before.drawn(scroll).start / before.columns;
    after.row_top(row) + (scroll - before.row_top(row))
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.05
}

#[gpui::test]
fn a_first_tag_never_moves_the_rows_on_screen(cx: &mut TestAppContext) {
    for (density, grows, _) in DENSITIES {
        for (case, at) in ["top", "bottom", "outside"].into_iter().enumerate() {
            let handle = opened(cx, density);
            let before = seen(cx, handle).1;
            let scroll = before.row_top(100) + 100.;
            let drawn = before.drawn(scroll);
            let cursor = [drawn.start, drawn.end - 1, 0][case];
            park(cx, handle, cursor, scroll);
            let cell = before.cell(scroll, cursor);
            assert!(
                cell.y < 0. || cell.bottom() > before.height,
                "{density}: {at}"
            );
            hold(cx, handle, true);
            frame(cx, handle);
            let (view, after, painted) = seen(cx, handle);
            assert_eq!(after.cell_height > before.cell_height, grows, "{density}");
            assert_eq!(painted, after.row_top(100) + 100., "{density}: cursor {at}");
            assert_eq!(view.scroll, painted, "{density}: cursor {at}");
        }
    }
}

#[gpui::test]
fn a_first_tag_keeps_a_wheel_glide_on_its_curve(cx: &mut TestAppContext) {
    let step = Duration::from_millis((RETURN_MS / 4.) as u64);
    let left = |steps: f64| 1. - out_cubic(steps * step.as_secs_f64() * 1000. / RETURN_MS) as f32;
    // Down from the middle, up from it, and up to the very top.
    for ((density, grows, _), (from, lines)) in DENSITIES
        .iter()
        .flat_map(|density| [(5000., -3.), (5000., 3.), (250., 3.)].map(|case| (*density, case)))
    {
        let handle = opened(cx, density);
        park(cx, handle, 0, from);
        wheel(
            cx,
            handle,
            ScrollDelta::Lines(point(0., lines)),
            TouchPhase::Moved,
        );
        cx.executor().advance_clock(step);
        frame(cx, handle);
        let (was, before, drawn) = seen(cx, handle);
        assert!(was.glide.is_some() && drawn != from && drawn != was.scroll);
        hold(cx, handle, true);
        frame(cx, handle);
        let (now, after, at) = seen(cx, handle);
        assert!(now.tag_mark > 0., "{density}: the tag arrived");
        if !grows {
            assert_eq!((now.scroll, now.glide, at), (was.scroll, was.glide, drawn));
        }
        // What was left to move is still left, and the top is still the top.
        let to = if was.scroll == 0. {
            0.
        } else {
            kept(&before, &after, drawn) + was.scroll - drawn
        };
        assert!(
            near(now.scroll, to),
            "{density} {from}: ends at {}",
            now.scroll
        );
        assert!(
            near(at, kept(&before, &after, drawn)),
            "{density} {from}: {at}"
        );
        // The next frame is as far along the curve as it would have been with no tag.
        cx.executor().advance_clock(step);
        frame(cx, handle);
        let next = seen(cx, handle).2;
        let expected = to - (to - at) * left(2.) / left(1.);
        assert!(
            (next - expected).abs() < 0.5,
            "{density} {from}: {next} for {expected}"
        );
        cx.executor().advance_clock(step * 4);
        frame(cx, handle);
        assert_eq!(seen(cx, handle).2, now.scroll, "{density} {from}: lands");
    }
}

#[gpui::test]
fn a_first_tag_leaves_a_touchpad_tail_running(cx: &mut TestAppContext) {
    for (density, _, _) in DENSITIES {
        let handle = opened(cx, density);
        park(cx, handle, 0, 5000.);
        let touch = |cx: &mut TestAppContext, phase, y| {
            wheel(cx, handle, ScrollDelta::Pixels(point(px(0.), px(y))), phase);
        };
        touch(cx, TouchPhase::Started, 0.);
        for _ in 0..4 {
            cx.executor().advance_clock(Duration::from_millis(8));
            touch(cx, TouchPhase::Moved, -8.);
        }
        touch(cx, TouchPhase::Ended, 0.);
        let (_, before, lifted) = {
            frame(cx, handle);
            seen(cx, handle)
        };
        hold(cx, handle, true);
        frame(cx, handle);
        let (_, after, at) = seen(cx, handle);
        assert!(near(at, kept(&before, &after, lifted)), "{density}: {at}");
        cx.executor().advance_clock(Duration::from_millis(16));
        frame(cx, handle);
        assert!(seen(cx, handle).2 > at, "{density}: the tail coasts on");
    }
}

#[test]
fn the_tag_room_keeps_the_top_row_and_its_offset_at_the_reviewed_size() {
    let shown = Shown::All(TOTAL);
    for (density, grows, [old, new]) in DENSITIES {
        let mut view = GridView::new(Metrics::board(), (908., 560.));
        view.density = Density::named(density);
        let before = view.layout(shown);
        assert_eq!((before.columns, before.row_top(100) + 100.), (6, old));
        // A glide a hair from its end keeps a finite start.
        let start = std::time::Instant::now();
        let glide = Glide {
            from: old - 288.,
            to: old,
            start,
            at: old - 0.001,
        };
        (view.scroll, view.glide) = (old, Some(glide));
        view.set_tag_mark(shown, 8.);
        assert_eq!(view.scroll, new, "{density}");
        let after = view.glide.unwrap();
        assert_eq!(after == glide, !grows, "{density}");
        assert!(near(after.at, new) && after.to == new && after.from.is_finite());
        // The very end stays inside the new extent, and a view at the top stays there.
        for scroll in [before.max_scroll(), 0.] {
            view = GridView {
                tag_mark: 0.,
                glide: None,
                scroll,
                ..view
            };
            view.set_tag_mark(shown, 8.);
            let after = view.layout(shown);
            assert!(
                near(view.scroll, kept(&before, &after, scroll)),
                "{density}"
            );
            assert_eq!(view.scroll, after.clamp(view.scroll), "{density}");
        }
    }
}
