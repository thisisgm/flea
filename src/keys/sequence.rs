//! Consecutive sequence identity; destructive confirmation policy remains with the action owner.
use super::{Context, SEQUENCES};

/// Matches `trash::ARM_MS`: long enough for a deliberate pair, short enough to avoid stale triggers.
pub const TIMEOUT_MS: u64 = 1500;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Seat {
    pub listing: u64,
    pub cursor: usize,
    pub selection: u64,
    pub view: u64,
    pub focus: u64,
}

impl Seat {
    /// Keep the pane, view and selection scope while mapping a verified file to its new row.
    pub fn refreshed(self, next: Self) -> Option<Self> {
        (self.view == next.view && self.focus == next.focus && self.selection == next.selection)
            .then_some(next)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Sequence {
    pending: Option<(&'static str, Seat, Context, &'static str, Option<u64>)>,
}

impl Sequence {
    pub fn clear(&mut self) {
        self.pending = None;
    }

    /// The armed action and the seat it was armed on, while a pair waits for its second press.
    pub fn pending(&self) -> Option<(&'static str, Seat)> {
        self.pending.map(|(action, seat, _, _, _)| (action, seat))
    }

    /// The armed pair if still within `TIMEOUT_MS` of when it was armed.
    pub fn pending_at(&self, now_ms: u64) -> Option<(&'static str, Seat)> {
        self.pending
            .filter(|(_, _, _, _, stamp)| {
                stamp.is_none_or(|at| now_ms.saturating_sub(at) < TIMEOUT_MS)
            })
            .map(|(action, seat, _, _, _)| (action, seat))
    }

    /// Update row coordinates after the frontend verifies that the same file still holds the cursor.
    pub fn refresh_seat(&mut self, next: Seat) {
        if let Some((_, seat, _, _, _)) = &mut self.pending {
            if let Some(next) = seat.refreshed(next) {
                *seat = next;
            } else {
                self.clear();
            }
        }
    }

    pub fn live(&self, seat: Seat, context: Context, preset: &'static str) -> bool {
        self.pending.is_some_and(|(_, armed, at, under, _)| {
            armed == seat && at == context && under == preset
        })
    }

    pub fn live_at(&self, seat: Seat, context: Context, preset: &'static str, now_ms: u64) -> bool {
        self.pending.is_some_and(|(_, armed, at, under, stamp)| {
            armed == seat
                && at == context
                && under == preset
                && stamp.is_none_or(|t| now_ms.saturating_sub(t) < TIMEOUT_MS)
        })
    }

    pub fn advance(
        &mut self,
        action: &'static str,
        seat: Seat,
        context: Context,
        preset: &'static str,
    ) -> Option<&'static str> {
        self.advance_impl(action, seat, context, preset, None)
    }

    pub fn advance_at(
        &mut self,
        action: &'static str,
        seat: Seat,
        context: Context,
        preset: &'static str,
        now_ms: u64,
    ) -> Option<&'static str> {
        self.advance_impl(action, seat, context, preset, Some(now_ms))
    }

    fn advance_impl(
        &mut self,
        action: &'static str,
        seat: Seat,
        context: Context,
        preset: &'static str,
        now_ms: Option<u64>,
    ) -> Option<&'static str> {
        let binding = SEQUENCES.iter().find(|row| row.arm == action && row.paired);
        let previous = self.pending.take();
        let Some(binding) = binding else {
            return Some(action);
        };
        if let Some((prev_action, prev_seat, prev_context, prev_preset, prev_stamp)) = previous {
            let fresh = match (prev_stamp, now_ms) {
                (Some(at), Some(now)) => now.saturating_sub(at) < TIMEOUT_MS,
                _ => true,
            };
            if fresh
                && prev_action == action
                && prev_seat == seat
                && prev_context == context
                && prev_preset == preset
            {
                return Some(binding.action);
            }
        }
        self.pending = Some((action, seat, context, preset, now_ms));
        None
    }
}

#[cfg(test)]
#[path = "sequence_tests.rs"]
mod tests;
