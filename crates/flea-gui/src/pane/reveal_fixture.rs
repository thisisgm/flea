//! Tests that want a slow listing's mark on screen spend its cap and the mark's delay in one step.
use super::Pane;
use crate::feedback::delay;

impl Pane {
    /// Exchanges the hold for its loading mark once the wait is due.
    pub(crate) fn fall_back_revealed(&mut self, now: u64) -> bool {
        self.tick(delay::due_at(self.swap.since.max(now))) && self.swap.revealed
    }
}
