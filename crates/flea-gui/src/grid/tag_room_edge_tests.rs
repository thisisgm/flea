//! The first tag at the edges of its arithmetic: a glide about to land across a row boundary, and rows past a million pixels down.
use super::super::{
    geometry::{Density, Metrics, ThumbSize},
    FocusSnapshot, GridView, Shown,
};
use std::time::{Duration, Instant};

fn board(density: &str) -> GridView {
    let mut view = GridView::new(Metrics::board(), (908., 560.));
    view.density = Density::named(density);
    view
}

/// A 288 px notch from `from`, stepped to 170 of its 180 ms, and the clock it runs on.
fn late(density: &str, from: f32, notch: f32) -> (GridView, impl Fn(u64) -> Instant) {
    let start = Instant::now();
    let clock = move |ms| start + Duration::from_millis(ms);
    let mut view = board(density);
    view.scroll = from;
    let shown = Shown::All(12_000);
    assert!(view.wheel_by(shown, &FocusSnapshot::default(), notch, Some(start)));
    assert!(view.step_glide(clock(170)));
    (view, clock)
}

#[test]
fn a_first_tag_late_in_a_glide_across_a_row_top_adds_no_motion() {
    let shown = Shown::All(12_000);
    // Down to the very top of row 100, and up to a hair above it.
    for (density, top) in [("tight", 12_009.), ("compact", 13_409.)] {
        for (from, notch) in [(top - 288., 288.), (top + 287.97, -288.)] {
            let (mut plain, clock) = late(density, from, notch);
            let was = plain.drawn_scroll();
            let row = |view: &GridView, at| view.layout(shown).drawn(at).start / 6;
            assert_ne!(row(&plain, was), row(&plain, plain.scroll), "{density}");
            let mut tagged = plain.clone();
            tagged.set_tag_mark(shown, 8.);
            let at = tagged.drawn_scroll();
            assert_eq!(row(&tagged, at), row(&plain, was), "{density} {notch}");
            // The frame that brings the tag steps the glide again with no time gone by.
            for ms in [170, 175, 179] {
                assert!(plain.step_glide(clock(ms)) && tagged.step_glide(clock(ms)));
                let (moved, expected) = (tagged.drawn_scroll() - at, plain.drawn_scroll() - was);
                assert!(
                    (moved - expected).abs() < 0.01,
                    "{density} {notch}: {moved} px for {expected} at {ms} ms"
                );
            }
            assert!(!tagged.step_glide(clock(180)));
            let rest = tagged.drawn_scroll() - at - (plain.scroll - was);
            assert!(rest.abs() < 0.01, "{density} {notch}: lands {rest} px off");
        }
    }
}

#[test]
fn a_first_tag_late_in_a_glide_to_either_end_stays_smooth_and_in_bounds() {
    let shown = Shown::All(12_000);
    for density in ["tight", "compact"] {
        let end = board(density).layout(shown).max_scroll();
        for (from, notch) in [(288., -288.), (end - 288., 288.)] {
            let (mut view, clock) = late(density, from, notch);
            let left = (view.scroll - view.drawn_scroll()).abs();
            view.set_tag_mark(shown, 8.);
            let at = view.drawn_scroll();
            assert!(view.step_glide(clock(170)));
            assert!((view.drawn_scroll() - at).abs() < 0.01, "{density} {notch}");
            assert!(!view.step_glide(clock(180)));
            let to = view.drawn_scroll();
            assert!(
                (to - at).abs() < left + 0.01,
                "{density} {notch}: {at} {to}"
            );
            assert_eq!(to, view.layout(shown).clamp(to), "{density} {notch}");
            assert!(notch > 0. || to == 0., "{density}: the top is reached");
        }
        // A notch to the top from rows down still ends there when the tag lands early.
        let mut view = board(density);
        let start = Instant::now();
        view.scroll = 280.;
        view.wheel_by(shown, &FocusSnapshot::default(), -288., Some(start));
        view.step_glide(start + Duration::from_millis(20));
        view.set_tag_mark(shown, 8.);
        let at = view.drawn_scroll();
        assert!(view.layout(shown).drawn(at).start > 0, "{density}");
        view.step_glide(start + Duration::from_millis(20));
        assert!((view.drawn_scroll() - at).abs() < 0.01, "{density}");
        assert_eq!(view.scroll, 0., "{density}");
    }
}

#[test]
fn a_first_tag_keeps_the_exact_row_deep_in_a_large_folder() {
    let shown = Shown::All(100_000);
    let mut view = board("tight");
    view.thumb = ThumbSize::named("largest");
    view.scroll = 8_243_361.;
    let before = view.layout(shown);
    assert_eq!((before.thumb, before.columns), (256., 3));
    assert_eq!(
        (before.cell_height, before.row_top(26_421)),
        (312., view.scroll)
    );
    view.set_tag_mark(shown, 8.);
    let after = view.layout(shown);
    assert_eq!((after.cell_height, view.scroll), (323., 8_533_992.));
    let first = after.drawn(view.scroll).start;
    assert_eq!((first, after.cell(view.scroll, first).y), (79_263, 0.));
}
