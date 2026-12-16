//! A Columns loading tile holds back its mark and caption until its landing has waited `delay::SHOW_AFTER_MS`.
use super::{Landing, Which};
use crate::feedback::delay;

impl Landing {
    /// When a carried stand began waiting: the landing it reads from while that one is still reading, else now.
    pub(super) fn reveal_from(&self, which: Option<Which>, reading: bool, now: u64) -> u64 {
        which
            .filter(|_| reading)
            .and_then(|which| self.state(which))
            .map_or(now, |state| state.reveal_from.min(now))
    }

    /// A loading slot draws its mark once its landing has waited the delay, or at once when its mark is already on screen.
    pub fn revealed(&self, path: &str, here: &str) -> bool {
        self.which_for(path, here)
            .and_then(|which| self.state(which))
            .is_some_and(|state| {
                state.revealed
                    || state
                        .held
                        .get(path)
                        .is_some_and(|stand| stand.shown_at.is_some())
            })
    }

    /// The earliest landing still holding back its marks, so the one Columns timer wakes for it once.
    pub fn reveal_deadline(&self) -> Option<u64> {
        self.states()
            .filter(|state| !state.revealed && !state.held.is_empty())
            .map(|state| delay::due_at(state.reveal_from))
            .min()
    }

    pub(super) fn reveal(&mut self, now: u64) {
        let mut changed = false;
        for which in [Which::Current, Which::Previous] {
            if let Some(state) = self
                .state_mut(which)
                .filter(|state| !state.revealed && delay::due(state.reveal_from, now))
            {
                state.revealed = true;
                changed = true;
            }
        }
        if changed {
            self.version += 1;
        }
    }
}
