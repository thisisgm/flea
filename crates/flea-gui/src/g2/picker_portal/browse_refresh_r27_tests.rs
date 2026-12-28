//! Round 27 controls: a refused switch to the Grid tries every row near the focus or the run, in the bounds of the frame it draws.
use super::r23::{r23_frame, r23_list_calls, r23_missing_held};
use super::r24::{r24_assert_whole, r24_frame, r24_refusal, r24_seen, r24_wheel_retries};
use super::r25::{r25_changed, r25_refused_once, r25_relist, Case, Scroll};
use gpui::{px, size, TestAppContext};
use std::{cell::RefCell, rc::Rc};

// Loaded ranks 286 to 314, 316 to 320 and 356 to 384. The focus is file 952 at rank 295, or file 0, which is not loaded.
fn r27_case(focused: bool) -> Case<'static> {
    let (cursor, scroll) = if focused {
        (952, Scroll::Cursor)
    } else {
        (0, Scroll::Unmoved)
    };
    Case {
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
    }
}

// The window changes size in the frame the refusal lands in; `late` draws the new view once before that frame.
pub(super) fn r27_resized(
    cx: &mut TestAppContext,
    case: &Case,
    late: bool,
    (width, height): (f32, f32),
    missing: &[usize],
) {
    let to = if case.from == "grid" { "list" } else { "grid" };
    let when = format!("{to} {width}x{height} late={late}");
    let mut f = r25_changed(cx, case);
    let after = r25_relist(&mut f, case, 2);
    let reply = r24_refusal(&f, after);
    let calls = r23_list_calls(&f);
    if late {
        f.update(|picker, cx| picker.user_set_view(to, cx));
        let _ = r23_frame(&mut f);
    }
    let first = Rc::new(RefCell::new(None));
    let (seen, picker) = (first.clone(), f.picker.clone());
    f.cx.update(|window, cx| {
        picker.update(cx, |_, cx| {
            cx.observe_window_bounds(window, move |picker, window, cx| {
                if seen.borrow().is_some() {
                    return;
                }
                if !late {
                    picker.user_set_view(to, cx);
                }
                picker.listing_line(&reply, cx);
                let (seen, picker) = (seen.clone(), cx.entity());
                // The first frame is read as it is drawn, before any answer to it runs.
                window.defer(cx, move |window, cx| {
                    window.refresh();
                    window.draw(cx).clear(cx);
                    *seen.borrow_mut() = Some(r24_seen(picker.read(cx), cx));
                });
            })
            .detach();
        });
    });
    f.cx.simulate_resize(size(px(width), px(height)));
    let frame = first.take().expect("the resized frame");
    assert!(!frame.rows.is_empty(), "{when}: the resized frame draws");
    assert_eq!(r23_missing_held(&mut f, &frame.rows), missing, "{when}");
    f.cx.run_until_parked();
    let settled = r24_frame(&mut f);
    assert_eq!(settled.rows, frame.rows, "settled {when}");
    assert_eq!(settled.offset, frame.offset, "{when}: the view never moves");
    if matches!(case.scroll, Scroll::Top | Scroll::Cursor) {
        r24_assert_whole(&frame, case.cursor, &format!("first {when}"));
        r24_assert_whole(&settled, case.cursor, &format!("settled {when}"));
    }
    // The resize lists the folder again once. A second refusal keeps the rows and waits for input.
    assert_eq!(r23_list_calls(&f), calls + 1, "{when}: one list per resize");
    let after = r25_relist(&mut f, case, 3);
    let reply = r24_refusal(&f, after);
    f.update(|picker, cx| picker.listing_line(&reply, cx));
    f.cx.run_until_parked();
    assert_eq!(r23_frame(&mut f), frame.rows, "refused again {when}");
    assert_eq!(f.read(|picker| picker.listing.cursor), case.cursor);
    assert_eq!(r23_list_calls(&f), calls + 1, "a refusal never retries");
    r24_wheel_retries(&mut f);
}

#[gpui::test]
fn r27_resize_with_the_refusal_keeps_loaded_tiles(cx: &mut TestAppContext) {
    r27_resized(cx, &r27_case(false), false, (1180., 800.), &[]);
}

#[gpui::test]
fn r27_resize_with_the_refusal_keeps_loaded_tiles_after_a_draw(cx: &mut TestAppContext) {
    r27_resized(cx, &r27_case(false), true, (1180., 800.), &[]);
}

#[gpui::test]
fn r27_narrow_resize_with_the_refusal_keeps_loaded_tiles(cx: &mut TestAppContext) {
    r27_resized(cx, &r27_case(false), false, (900., 800.), &[]);
}

#[gpui::test]
fn r27_resize_with_the_refusal_keeps_the_focus_run(cx: &mut TestAppContext) {
    r27_resized(cx, &r27_case(true), false, (1180., 800.), &[286]);
}

#[gpui::test]
fn r27_resize_with_the_refusal_keeps_the_focus_run_after_a_draw(cx: &mut TestAppContext) {
    r27_resized(cx, &r27_case(true), true, (1180., 800.), &[286]);
}

// The focus run is ranks 294 to 314, with loaded ranks 287 to 292 above it and 316 to 321 below it.
fn r27_two_sided(cx: &mut TestAppContext, late: bool) {
    let case = Case {
        close: &[
            0..279,
            944..945,
            279..286,
            945..951,
            286..287,
            951..972,
            287..288,
            938..944,
            288..322,
            972..1000,
            937..938,
        ],
        ..r27_case(true)
    };
    r25_refused_once(cx, &case, late, |f, frame, when| {
        assert_eq!(r23_missing_held(f, &frame.rows), [286, 287], "{when}");
        r24_assert_whole(frame, 952, when);
    });
}

#[gpui::test]
fn r27_focus_run_keeps_the_loaded_stretches_on_both_sides(cx: &mut TestAppContext) {
    r27_two_sided(cx, false);
}

#[gpui::test]
fn r27_focus_run_keeps_the_loaded_stretches_on_both_sides_after_a_draw(cx: &mut TestAppContext) {
    r27_two_sided(cx, true);
}

// Loaded ranks 283 to 291, 294 to 313 and 315 to 322 share the view from rank 287, and none of them starts or ends at its edges.
fn r27_fallback(cx: &mut TestAppContext, late: bool) {
    let case = Case {
        close: &[
            0..283,
            938..947,
            283..285,
            947..967,
            285..286,
            967..975,
            286..322,
            975..1000,
            937..938,
        ],
        ..r27_case(false)
    };
    r25_refused_once(cx, &case, late, |f, frame, when| {
        assert_eq!(r23_missing_held(f, &frame.rows), [283, 284, 285], "{when}");
    });
}

#[gpui::test]
fn r27_fallback_view_can_start_inside_a_run(cx: &mut TestAppContext) {
    r27_fallback(cx, false);
}

#[gpui::test]
fn r27_fallback_view_can_start_inside_a_run_after_a_draw(cx: &mut TestAppContext) {
    r27_fallback(cx, true);
}
