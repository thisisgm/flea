//! A Grid touchpad stroke on the shared kinetic policy: the stroke moves the scroll and a lift leaves List's momentum tail.
use super::GridHost;
use crate::{
    grid::{FocusFacts, Shown},
    input::{
        pacing::{ungained, EventClock},
        scroll::{Axis, Kinetic, Limits},
        wheel_ms_since,
    },
    window::pane::PaneHost,
};
use gpui::{ScrollEvent, TouchPhase};
use std::time::Instant;

/// The grid's tail state; the grid draws neither overscroll nor lag, so the policy runs with returns landing at once.
#[derive(Debug, Default)]
pub(crate) struct GridMotion {
    pub kinetic: Kinetic,
    clock: EventClock,
    at: Option<Instant>,
    wrote: Option<f32>,
    stroke: bool,
}

impl GridMotion {
    pub fn running(&self) -> bool {
        self.kinetic.running()
    }
    /// A press, a landing or a write the tail did not make ends the tail where it is.
    pub fn halt(&mut self) {
        self.kinetic.halt();
        self.at = None;
        self.wrote = None;
    }
}

impl GridHost {
    /// A press lands the notch glide and holds the tail, so the tile under the pointer is the one it hits.
    pub(crate) fn land(&mut self) {
        self.view.land_glide();
        self.motion.halt();
    }

    /// The tag room moves the scroll with the tiles, so a stroke or its tail runs on from there.
    pub(super) fn set_tag_mark(&mut self, shown: Shown, tag_mark: f32) {
        let wrote = self.motion.wrote == Some(self.view.scroll);
        self.view.set_tag_mark(shown, tag_mark);
        if wrote {
            self.motion.wrote = Some(self.view.scroll);
        }
    }

    fn axis(&self, shown: Shown) -> Axis {
        let layout = self.view.layout(shown);
        Axis {
            at: f64::from(self.view.scroll),
            limits: Limits {
                min: 0.,
                max: f64::from(layout.max_scroll()),
            },
            size: f64::from(layout.height),
            interactive: shown.total() > 0,
        }
    }

    // Writes the policy's position clamped to the grid; true when the scroll moved.
    fn write(&mut self, shown: Shown, focus: &dyn FocusFacts, axis: Axis) -> bool {
        let before = self.view.scroll;
        let to = self.view.layout(shown).clamp(axis.at as f32);
        if to != before {
            self.view.scroll_by(shown, focus, to - before);
            self.view.glide = None;
        }
        self.motion.wrote = Some(self.view.scroll);
        self.view.scroll != before
    }

    /// One touchpad or pixel event; true when it moved the scroll or started a tail.
    pub(crate) fn touch_wheel(
        &mut self,
        shown: Shown,
        focus: &dyn FocusFacts,
        event: &ScrollEvent,
        clock: (Instant, Option<u32>),
    ) -> bool {
        let (now, stamp) = clock;
        let in_stroke = self.motion.stroke || event.touch_phase != TouchPhase::Moved;
        self.motion.stroke = match event.touch_phase {
            TouchPhase::Started => true,
            TouchPhase::Ended | TouchPhase::Cancelled => false,
            TouchPhase::Moved => self.motion.stroke,
        };
        if self
            .motion
            .wrote
            .is_some_and(|wrote| wrote != self.view.scroll)
        {
            self.motion.halt();
        }
        let mut axis = self.axis(shown);
        let Some(wheel) = ungained(event, in_stroke, axis.size) else {
            self.motion.halt();
            return false;
        };
        let at = self.motion.clock.ms(now, stamp);
        self.motion.kinetic.wheel(&mut axis, wheel, at, true);
        let moved = self.write(shown, focus, axis);
        let running = self.motion.kinetic.running();
        self.motion.at = running.then_some(now);
        moved || running
    }

    /// One presented frame of the tail; true while it still runs.
    pub(crate) fn step_tail(&mut self, shown: Shown, focus: &dyn FocusFacts, now: Instant) -> bool {
        if self.next_view.is_some()
            || self
                .motion
                .wrote
                .is_some_and(|wrote| wrote != self.view.scroll)
        {
            self.motion.halt();
        }
        if !self.motion.running() {
            self.motion.at = None;
            return false;
        }
        let dt = self.motion.at.map_or(0., |at| wheel_ms_since(at, now));
        let mut axis = self.axis(shown);
        let moved = self.motion.kinetic.advance(&mut axis, dt, true);
        let ended = moved > 0. && (axis.at <= axis.limits.min || axis.at >= axis.limits.max);
        let wall = ended || self.motion.kinetic.banked() != 0.;
        self.write(shown, focus, axis);
        // The grid draws no rubber band, so a tail that reaches an end stops there on that frame.
        if wall {
            self.motion.halt();
        }
        let running = self.motion.running();
        // A frame stamped before the motion's own start never moves its clock back.
        self.motion.at = running.then_some(self.motion.at.map_or(now, |at| at.max(now)));
        running
    }
}

/// The focused pane's tail for this frame, over the rows the grid shows.
pub(crate) fn step(host: &mut PaneHost, now: Instant) -> bool {
    let shown = host
        .filter
        .shown
        .as_deref()
        .map_or(Shown::All(host.pane.held.total), Shown::Only);
    let focus = GridHost::focus(&host.pane);
    host.grid
        .as_mut()
        .is_some_and(|grid| grid.step_tail(shown, &focus, now))
}

#[cfg(test)]
#[path = "motion_tests.rs"]
mod tests;
