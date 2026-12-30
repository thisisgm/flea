//! LATENCY-ATOMIC: a step during a wait keeps the waiting card, and a card that drew stays for its minimum.
use super::*;
use crate::{feedback::delay::SHOW_AFTER_MS, pane::swap::MIN_SHOW_MS};

/// The next frame's cards: the waiting one and the subject's own.
fn cards(cx: &mut VisualTestContext) -> (bool, bool) {
    draw_without_identity_reads(cx);
    let waiting = cx.debug_bounds("pv1-waiting").is_some();
    (waiting, cx.debug_bounds("pv1-card").is_some())
}

fn advance(cx: &mut VisualTestContext, ms: u64) {
    cx.advance_clock(Duration::from_millis(ms));
    cx.run_until_parked();
}

fn land(cx: &mut VisualTestContext, look: &Entity<QuickLook>) {
    look.update(cx, |look, cx| {
        look.manual_raster = false;
        look.retire_svg(cx);
    });
    await_raster(cx, look);
}

#[gpui::test]
fn a_step_during_a_wait_keeps_the_waiting_card_until_the_next_picture_is_whole(
    cx: &mut TestAppContext,
) {
    let root = Root::new();
    let paths = ["first.png", "second.png", "third.png"].map(|name| root.0.join(name));
    for path in &paths {
        image::RgbImage::new(16, 16).save(path).unwrap();
    }
    let (look, mut cx) = start(cx, 1200., 760.);
    look.update(&mut cx, |look, _| look.manual_raster = true);
    open(&mut cx, &look, &paths[0], (16., 16.), false);
    advance(&mut cx, SHOW_AFTER_MS + 1);
    assert_eq!(cards(&mut cx), (true, false), "the first wait is due");
    for path in &paths[1..] {
        open(&mut cx, &look, path, (16., 16.), false);
        for at in 0..12 {
            assert_eq!(
                cards(&mut cx),
                (true, false),
                "{path:?} blanked at frame {at}"
            );
            advance(&mut cx, 10);
        }
    }
    land(&mut cx, &look);
    assert_eq!(
        cards(&mut cx),
        (false, true),
        "a card past its minimum gives way at once"
    );
    cx.update(|window, _| window.remove_window());
}

#[gpui::test]
fn a_picture_that_lands_right_after_the_waiting_card_waits_out_its_minimum(
    cx: &mut TestAppContext,
) {
    let root = Root::new();
    let path = root.0.join("late.png");
    image::RgbImage::new(16, 16).save(&path).unwrap();
    let (look, mut cx) = start(cx, 1200., 760.);
    look.update(&mut cx, |look, _| look.manual_raster = true);
    open(&mut cx, &look, &path, (16., 16.), false);
    advance(&mut cx, SHOW_AFTER_MS + 1);
    assert_eq!(cards(&mut cx), (true, false));
    land(&mut cx, &look);
    for _ in 1..MIN_SHOW_MS / 10 {
        assert_eq!(cards(&mut cx), (true, false), "the card showed for a blink");
        advance(&mut cx, 10);
    }
    advance(&mut cx, 10);
    assert_eq!(cards(&mut cx), (false, true));
    cx.update(|window, _| window.remove_window());
}
