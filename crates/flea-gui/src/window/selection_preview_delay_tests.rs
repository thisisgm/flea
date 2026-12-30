//! The preview column's waiting mark and caption hold back until the wait has lasted `delay::SHOW_AFTER_MS`.
use super::*;
use crate::{feedback::delay::SHOW_AFTER_MS, list::Typeface};
use gpui::{TestAppContext, VisualTestContext};
use std::time::Duration;

fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
    });
    cx.run_until_parked();
}

#[gpui::test]
fn the_waiting_mark_draws_at_the_delay_and_never_before(cx: &mut TestAppContext) {
    let (preview, mut cx) = cx.add_window_view(|_, cx| {
        let mut view = SelectionPreview::new(
            Port::default(),
            Arc::new(crate::test_catalogs::english()),
            Typeface::omarchy_default(),
            cx,
        );
        view.width = 280.;
        view.height = 600.;
        view.visible = true;
        view
    });
    draw(&mut cx);
    let began = cx.update(|_, cx| preview.read(cx).now(cx));
    let held = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            let view = preview.read(cx);
            (
                view.loading_mark.shown(),
                view.loading_mark.counters.frames.get(),
            )
        })
    };
    assert_eq!(
        held(&mut cx),
        (false, 0),
        "nothing draws as the wait starts"
    );
    assert!(cx.debug_bounds("column-preview-loading-mark").is_none());
    // The one wake the wait owes is its own due time, never a frame loop.
    let due = cx.update(|_, cx| preview.read(cx).timer.as_ref().map(|(at, _)| *at));
    assert_eq!(due, Some(began + SHOW_AFTER_MS));
    cx.advance_clock(Duration::from_millis(SHOW_AFTER_MS - 1));
    draw(&mut cx);
    assert_eq!(
        held(&mut cx),
        (false, 0),
        "one millisecond before the delay"
    );
    assert!(cx.debug_bounds("column-preview-waiting").is_none());
    let notified = std::rc::Rc::new(std::cell::Cell::new(0));
    let _watch = cx.update(|_, cx| {
        let notified = notified.clone();
        cx.observe(&preview, move |_, _| notified.set(notified.get() + 1))
    });
    cx.advance_clock(Duration::from_millis(1));
    cx.run_until_parked();
    assert!(
        cx.update(|_, cx| preview.read(cx).timer.is_none()),
        "the due wake fired once"
    );
    assert!(notified.get() > 0, "the due wake itself repaints the view");
    draw(&mut cx);
    assert!(held(&mut cx).0, "the wait past the delay shows the mark");
    assert!(cx.debug_bounds("column-preview-loading-mark").is_some());
    assert!(cx.debug_bounds("column-preview-waiting").is_some());
}
