//! A GIF or WebP's own frame clock for the column preview and Quick Look; gpui's img stops unfocused or motion off.
use gpui::{Context, RenderImage, Task};
use std::time::{Duration, Instant};

/// A frame delay under 20 ms plays at 100 ms, the rule browsers and Qt's movie reader follow.
const SHORT_DELAY_MS: u64 = 20;
const DEFAULT_DELAY_MS: u64 = 100;

/// One drawn picture's clock: the key names the picture, and the wake renders its next frame on time.
pub(crate) struct GifClock {
    key: u64,
    start: Instant,
    _wake: Task<()>,
}

/// The frame shown `elapsed` ms into a looping animation, and the ms until the next one.
pub(crate) fn frame_at(delays: &[u64], elapsed: u64) -> (usize, u64) {
    let total: u64 = delays.iter().sum();
    if total == 0 {
        return (0, DEFAULT_DELAY_MS);
    }
    let mut left = elapsed % total;
    for (at, &delay) in delays.iter().enumerate() {
        if left < delay {
            return (at, delay - left);
        }
        left -= delay;
    }
    (0, delays[0])
}

/// The frame of `image` to draw now, waking the next render when its delay runs out; a new key starts the loop over.
pub(crate) fn frame<V: 'static>(
    clock: &mut Option<GifClock>,
    key: u64,
    image: &RenderImage,
    cx: &mut Context<V>,
) -> usize {
    let now = cx.background_executor().now();
    let start = match clock {
        Some(clock) if clock.key == key => clock.start,
        _ => now,
    };
    let delays: Vec<u64> = (0..image.frame_count())
        .map(
            |at| match Duration::from(image.delay(at)).as_millis() as u64 {
                short if short < SHORT_DELAY_MS => DEFAULT_DELAY_MS,
                delay => delay,
            },
        )
        .collect();
    let elapsed = now.saturating_duration_since(start).as_millis() as u64;
    let (shown, wait) = frame_at(&delays, elapsed);
    let wake = cx.spawn(async move |this, cx| {
        cx.background_executor()
            .timer(Duration::from_millis(wait))
            .await;
        let _ = this.update(cx, |_, cx| cx.notify());
    });
    *clock = Some(GifClock {
        key,
        start,
        _wake: wake,
    });
    shown
}
