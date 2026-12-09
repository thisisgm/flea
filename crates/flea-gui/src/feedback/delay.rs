//! Loading marks hold back until their wait has lasted SHOW_AFTER_MS, so a wait that ends sooner never draws one.
use gpui::{Context, Task};
use std::time::Duration;

/// How long a wait runs before its loading mark and caption may draw; a wait that ends sooner draws neither.
pub const SHOW_AFTER_MS: u64 = 1000;

/// The time on the caller's millisecond clock at which a wait that began at `began` may draw its mark.
pub fn due_at(began: u64) -> u64 {
    began.saturating_add(SHOW_AFTER_MS)
}

/// Whether a wait that began at `began` has lasted long enough to draw its mark.
pub fn due(began: u64, now: u64) -> bool {
    now >= due_at(began)
}

/// A wait seen on a millisecond clock: it begins the first time it is seen out and ends the first time it is not.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Wait {
    began: Option<u64>,
}

impl Wait {
    /// Records whether the wait is out at `now` and answers whether its mark may draw.
    pub fn observe(&mut self, waiting: bool, now: u64) -> bool {
        if !waiting {
            self.began = None;
            return false;
        }
        due(*self.began.get_or_insert(now), now)
    }

    /// When a wait still held back may draw, or None when no wait is out or its mark may already draw.
    pub fn held_until(&self, now: u64) -> Option<u64> {
        self.began.map(due_at).filter(|at| *at > now)
    }
}

/// The one wake a held-back mark waits on: a single timer that runs `then` once after `after_ms`, never a frame loop.
pub fn wake<T: 'static>(
    after_ms: u64,
    cx: &mut Context<T>,
    then: impl FnOnce(&mut T, &mut Context<T>) + 'static,
) -> Task<()> {
    cx.spawn(async move |this, cx| {
        cx.background_executor()
            .timer(Duration::from_millis(after_ms))
            .await;
        let _ = this.update(cx, then);
    })
}

#[cfg(test)]
#[path = "delay_tests.rs"]
mod tests;
