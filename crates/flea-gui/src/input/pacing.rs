//! Scroll pacing on the frame clock: the device event clock, a glide's first step and the touchpad follow.
use super::scroll::{is_touchpad, Wheel, TOUCH_GAIN};
use gpui::{ScrollDelta, ScrollEvent};
use std::time::Instant;

/// A glide draws at least one 240 Hz frame along its curve, so a notch never draws a frame where it stood.
pub const FIRST_STEP_MS: f64 = 1000. / 240.;
/// The touchpad follow trails its input by at most one period of a 90 Hz pad.
pub const FOLLOW_MAX_MS: f64 = 1000. / 90.;
/// A device stamp further from the last one than this restarts the clock on the pane's own time.
const STAMP_GAP_MS: u32 = 1000;

/// Milliseconds for kinetic samples: the device's wrapping stamps when the platform gives them, else the pane clock.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EventClock {
    epoch: Option<Instant>,
    stamp: Option<(u32, f64)>,
    last: f64,
}

impl EventClock {
    /// One event's time; stamps keep their true spacing when a socket read delivers several at once.
    pub fn ms(&mut self, now: Instant, stamp: Option<u32>) -> f64 {
        let epoch = *self.epoch.get_or_insert(now);
        let pane = now.saturating_duration_since(epoch).as_secs_f64() * 1000.;
        let at = match (stamp, self.stamp) {
            (Some(stamp), Some((was, at))) if stamp.wrapping_sub(was) <= STAMP_GAP_MS => {
                at + f64::from(stamp.wrapping_sub(was))
            }
            _ => pane,
        }
        .max(self.last);
        self.stamp = stamp.map(|stamp| (stamp, at));
        self.last = at;
        at
    }
}

/// A touchpad stroke's drawn lag behind its input, closed linearly over one input period.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Follow {
    lag: f64,
    left: f64,
    span: f64,
}

impl Follow {
    /// A lag that closes over `period` ms, at most one 90 Hz period; none when nothing lags.
    pub fn new(lag: f64, period: f64) -> Option<Self> {
        let span = period.min(FOLLOW_MAX_MS);
        (lag != 0. && span > 0.).then_some(Self {
            lag,
            left: span,
            span,
        })
    }
    /// The distance the drawn position still trails the written one.
    pub fn offset(&self) -> f64 {
        self.lag * self.left / self.span
    }
    /// Closes `dt_ms` of the lag; false once it has landed.
    pub fn advance(&mut self, dt_ms: f64) -> bool {
        self.left = (self.left - dt_ms.max(0.)).max(0.);
        self.left > 0.
    }
}

/// A touchpad event in ungained pixels, the way Columns and Grid move them; a wheel notch keeps its angle.
pub(crate) fn ungained(event: &ScrollEvent, in_stroke: bool, viewport: f64) -> Option<Wheel> {
    let wheel = super::wheel_delivery(event, in_stroke, viewport)?;
    let ScrollDelta::Pixels(pixels) = event.delta else {
        return Some(wheel);
    };
    let y = f64::from(f32::from(pixels.y));
    Some(if is_touchpad(wheel.phase) {
        Wheel {
            pixel: y / TOUCH_GAIN,
            ..wheel
        }
    } else {
        Wheel {
            pixel: y,
            ..Wheel::default()
        }
    })
}

#[cfg(test)]
#[path = "pacing_tests.rs"]
mod tests;
