//! Tests that want a slow listing's mark on screen spend its cap and the mark's delay in one step.
use super::{swap::CAP_MS, Pane};
use crate::feedback::delay;

impl Pane {
    /// Falls back at `now + CAP_MS` and reveals the mark at the delay; answers whether both happened.
    pub(crate) fn fall_back_revealed(&mut self, now: u64) -> bool {
        let fell = self.tick(now + CAP_MS);
        self.tick(delay::due_at(self.swap.since).max(now + CAP_MS));
        fell && self.swap.revealed
    }
}
