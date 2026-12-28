//! Round 26 controls: a short Grid run lands where the fewest tiles are loading, counting every loaded stretch in view.
use super::r23::r23_missing_held;
use super::r24::r24_assert_whole;
use super::r25::{r25_refused_once, Case, Scroll};
use gpui::TestAppContext;

// The focus run is ranks 294 to 314; ranks 280 to 292 are loaded across a one-file gap.
fn r26_stretch_above(cx: &mut TestAppContext, late: bool) {
    let case = Case {
        from: "list",
        thumb: "medium",
        close: &[
            0..280,
            938..951,
            280..281,
            951..972,
            281..322,
            972..1000,
            937..938,
        ],
        cursor: 952,
        scroll: Scroll::Cursor,
        held: 937..1000,
    };
    r25_refused_once(cx, &case, late, |f, frame, when| {
        assert!(frame.contains(&952), "{when}: {frame:?}");
        assert_eq!(r23_missing_held(f, frame), [280], "{when}");
        r24_assert_whole(f, 952, when);
    });
}

#[gpui::test]
fn r26_focus_run_keeps_the_loaded_stretch_above_it(cx: &mut TestAppContext) {
    r26_stretch_above(cx, false);
}

#[gpui::test]
fn r26_focus_run_keeps_the_loaded_stretch_above_it_after_a_draw(cx: &mut TestAppContext) {
    r26_stretch_above(cx, true);
}

// Ranks 286 to 314 and 316 to 320 are loaded, so the bottom row of a view from rank 287 holds five more tiles.
fn r26_stretch_below(cx: &mut TestAppContext, cursor: usize, scroll: Scroll, late: bool) {
    let case = Case {
        from: "list",
        thumb: "medium",
        close: &[
            0..286,
            943..972,
            286..287,
            938..943,
            287..322,
            972..1000,
            937..938,
        ],
        cursor,
        scroll,
        held: 937..1000,
    };
    r25_refused_once(cx, &case, late, |f, frame, when| {
        assert_eq!(r23_missing_held(f, frame), [286, 287], "{when}");
        assert!(frame.contains(&952), "{when}: {frame:?}");
        r24_assert_whole(f, 952, when);
    });
}

#[gpui::test]
fn r26_focus_run_keeps_the_loaded_stretch_below_it(cx: &mut TestAppContext) {
    r26_stretch_below(cx, 952, Scroll::Cursor, false);
}

#[gpui::test]
fn r26_focus_run_keeps_the_loaded_stretch_below_it_after_a_draw(cx: &mut TestAppContext) {
    r26_stretch_below(cx, 952, Scroll::Cursor, true);
}

// File 0 has the focus and is not loaded, so the fallback picks among the loaded runs.
#[gpui::test]
fn r26_fallback_run_keeps_the_loaded_stretch_below_it(cx: &mut TestAppContext) {
    r26_stretch_below(cx, 0, Scroll::Unmoved, false);
}

#[gpui::test]
fn r26_fallback_run_keeps_the_loaded_stretch_below_it_after_a_draw(cx: &mut TestAppContext) {
    r26_stretch_below(cx, 0, Scroll::Unmoved, true);
}
