//! Each track retains the shared kinetic policy, the notch glide and the bar's reveal state.
use crate::input::{
    pacing::{ungained, EventClock},
    scroll::{Axis, Limits},
    wheel_ms_since as ms_since, Frame, Glide, PaneInput,
};
use gpui::{ScrollWheelEvent, TouchPhase};
use std::{rc::Rc, time::Instant};

#[derive(Default)]
pub(crate) struct Scrolling {
    pub input: PaneInput,
    path: String,
    clock: EventClock,
    snapshot: usize,
}

impl crate::state::Shell {
    pub(crate) fn advance_columns_scroll(
        &mut self,
        side: usize,
        window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) {
        let blocked = self.wheel_blocked(cx);
        // Motion samples the frame's target time, so a step never carries draw-start jitter.
        let now = window.frame_time();
        let reduced = cx.reduce_motion();
        let Some(host) = &mut self.panes[side] else {
            return;
        };
        let Some(columns) = &mut host.columns else {
            return;
        };
        let tracks = Rc::clone(columns.area.tracks());
        let mut writes = [None; 5];
        let mut released = false;
        for (index, state) in columns.scroll.iter_mut().enumerate() {
            if !tracks.iter().any(|view| view.slot.index() == index) {
                released |= state.input.grab.is_some();
                *state = Scrolling::default();
            }
        }
        for view in tracks.iter() {
            let state = &mut columns.scroll[view.slot.index()];
            if blocked
                || host.pane.busy()
                || matches!(view.rows, crate::columns::TrackRows::Preview)
            {
                state.input.halt();
                state.input.stroke = false;
                released |= state.input.grab.take().is_some();
                continue;
            }
            let Some(mut frame) = state.input.frame else {
                continue;
            };
            frame.scroll = if view.slot == crate::columns::geometry::Slot::Active {
                host.pane.scroll_y
            } else {
                columns.area.scroll(view.slot)
            };
            let total = match &view.rows {
                crate::columns::TrackRows::Listing => host
                    .filter
                    .shown
                    .as_ref()
                    .map_or(host.pane.held.total, |rows| rows.len()),
                crate::columns::TrackRows::Peek(rows) => rows.len(),
                _ => 0,
            };
            let snapshot = snapshot(
                &view.rows,
                host.filter.shown.as_ref().map(|rows| rows.as_ptr()),
            );
            if total != frame.total || view.path != state.path || snapshot != state.snapshot {
                released |= state.input.grab.is_some();
                *state = Scrolling::default();
                continue;
            }
            if view.slot == crate::columns::geometry::Slot::Active {
                frame.listing = host.pane.held.listing
            }
            let grabbed = state.input.grab.is_some();
            state.prepare(&view.path, frame, snapshot);
            released |= grabbed && state.input.grab.is_none();
            if let Some(y) = state.advance(now, reduced) {
                writes[view.slot.index()] = Some((view.slot, y));
            }
            if state.input.moving() {
                host.nav.gate.navigating(host.pane.now());
                Self::next_pane_frame(side, window, cx);
            }
        }
        for (slot, y) in writes.into_iter().flatten() {
            super::scroll_input::write(host, slot, y)
        }
        if released {
            self.hold_pointer(side, false, window, cx)
        }
    }
}

impl Scrolling {
    pub fn prepare(&mut self, path: &str, frame: Frame, snapshot: usize) {
        if self.path != path
            || self.snapshot != snapshot
            || self.input.frame.is_some_and(|old| {
                old.listing != frame.listing
                    || old.total != frame.total
                    || old.bounds != frame.bounds
                    || old.lane != frame.lane
            })
        {
            *self = Self::default();
            self.path = path.into();
            self.snapshot = snapshot;
        }
        if self.input.wrote.is_some_and(|wrote| wrote != frame.scroll) {
            self.input.halt();
        }
        self.input.frame = Some(frame);
    }

    fn axis(&self) -> Option<Axis> {
        let frame = self.input.frame?;
        Some(Axis {
            at: f64::from(frame.scroll + self.input.over),
            limits: Limits {
                min: 0.,
                max: f64::from(frame.max_scroll()),
            },
            size: f64::from(frame.viewport()),
            interactive: frame.total > 0,
        })
    }

    fn apply(&mut self, axis: Axis) -> f32 {
        let frame = self.input.frame.as_mut().expect("prepared track");
        frame.scroll = (axis.at as f32).clamp(0., frame.max_scroll());
        self.input.over = axis.at as f32 - frame.scroll;
        self.input.wrote = Some(frame.scroll);
        frame.scroll
    }

    pub fn wheel(
        &mut self,
        event: &ScrollWheelEvent,
        clock: (Instant, Option<u32>),
        reduced: bool,
    ) -> bool {
        let (now, stamp) = clock;
        let in_stroke = self.input.stroke || event.touch_phase != TouchPhase::Moved;
        self.input.stroke = match event.touch_phase {
            TouchPhase::Started => true,
            TouchPhase::Ended | TouchPhase::Cancelled => false,
            TouchPhase::Moved => self.input.stroke,
        };
        let Some(mut axis) = self.axis() else {
            return false;
        };
        // Columns touchpad pixels pass through ungained, as v0.3.12's FastScrollHandler moves them.
        let Some(wheel) = ungained(event, in_stroke) else {
            self.input.kinetic.press(&mut axis);
            self.input.kinetic.start_return(&mut axis, true);
            self.input.glide = None;
            self.apply(axis);
            self.update_motion_at(now);
            return true;
        };
        // The follow closes to the event's own time first, so the new lag starts from what is drawn then.
        let lagging = self.input.kinetic.lag() != 0.;
        if let Some(was) = self.input.motion_at.filter(|_| lagging) {
            self.input.kinetic.catch_up(ms_since(was, now));
        }
        let motion = self.input.motion_state();
        let before = axis.at;
        let frame = self.input.frame.unwrap();
        let from = self.input.drawn(frame.scroll);
        let at = self.clock.ms(now, stamp);
        let consumed = self.input.kinetic.wheel(&mut axis, wheel, at, reduced);
        let to = self.apply(axis);
        if wheel.angle != 0. && !reduced && before != axis.at {
            self.input.glide = Some(Glide {
                from,
                to,
                elapsed: 0.,
            });
        }
        if before != axis.at {
            self.input.moved(now);
        }
        // A motion this event started or retargeted runs from the event, never from an older frame or back past a later one.
        let fresh = lagging
            || self.input.kinetic.lag() != 0.
            || self.input.glide != motion.1
            || self.input.kinetic.running() != motion.2;
        if fresh && self.input.moving() {
            self.input.motion_at = Some(self.input.motion_at.map_or(now, |at| at.max(now)));
        }
        self.update_motion_at(now);
        consumed
    }

    fn update_motion_at(&mut self, now: Instant) {
        if self.input.moving() {
            self.input.motion_at.get_or_insert(now);
        } else {
            self.input.motion_at = None;
        }
    }

    pub fn advance(&mut self, now: Instant, reduced: bool) -> Option<f32> {
        let mut axis = self.axis()?;
        let dt = self.input.motion_at.map_or(0., |at| ms_since(at, now));
        let before = axis.at;
        let scroll = self.input.frame?.scroll;
        self.input.kinetic.advance(&mut axis, dt, reduced);
        let to = self.apply(axis);
        if before != axis.at {
            self.input.moved(now);
        }
        if let Some(glide) = &mut self.input.glide {
            glide.elapsed += dt as f32;
            if reduced || f64::from(glide.elapsed) >= crate::input::scroll::RETURN_MS {
                self.input.glide = None;
            }
        }
        // A frame stamped before the motion's own start never moves its clock back.
        let at = self.input.motion_at.map_or(now, |at| at.max(now));
        self.input.motion_at = self.input.moving().then_some(at);
        (scroll != to).then_some(to)
    }

    pub fn hold(&mut self) -> Option<f32> {
        let frame = self.input.frame?;
        let to = self.input.drawn(frame.scroll);
        self.input.glide = None;
        let mut axis = self.axis()?;
        axis.at = f64::from(to);
        self.input.kinetic.press(&mut axis);
        self.input.motion_at = None;
        Some(self.apply(axis))
    }

    pub fn release(&mut self, now: Instant, reduced: bool) {
        let Some(mut axis) = self.axis() else { return };
        if self.input.kinetic.overscrolled(&axis) {
            self.input.kinetic.start_return(&mut axis, reduced);
            self.apply(axis);
        }
        self.update_motion_at(now);
    }
}

pub(super) fn snapshot(rows: &crate::columns::TrackRows, filter: Option<*const usize>) -> usize {
    match rows {
        crate::columns::TrackRows::Peek(rows) => Rc::as_ptr(rows) as *const () as usize,
        crate::columns::TrackRows::Listing => filter.map_or(0, |rows| rows as usize),
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, px, size, Bounds, ScrollDelta};
    use std::time::Duration;

    #[test]
    fn a_reversed_notch_glides_after_idle_at_either_boundary() {
        let mut frame = Frame {
            bounds: Bounds {
                origin: point(px(0.), px(0.)),
                size: size(px(300.), px(300.)),
            },
            row: 20.,
            lane: 8.,
            content: 2000.,
            scroll: 0.,
            listing: 1,
            total: 100,
            columns: 1,
            cell_width: 292.,
            grow: Default::default(),
            cell_origin: (0., 0.),
        };
        let wheel = |y| ScrollWheelEvent {
            delta: ScrollDelta::Lines(point(0., y)),
            ..Default::default()
        };
        let now = Instant::now();
        for (at, outward) in [(0., 3.), (frame.max_scroll(), -3.)] {
            let mut state = Scrolling::default();
            frame.scroll = at;
            state.prepare("/files", frame, 0);
            state.wheel(&wheel(outward), (now, None), false);
            assert_eq!(state.input.motion_at, None);
            assert_eq!(state.input.frame.unwrap().scroll, at);
            let inward = now + Duration::from_millis(250);
            state.wheel(&wheel(-outward), (inward, None), false);
            let target = state.input.frame.unwrap().scroll;
            assert_ne!(target, at);
            state.advance(inward + Duration::from_millis(16), false);
            let drawn = state.input.drawn(target);
            assert!(drawn > at.min(target) && drawn < at.max(target));
            assert!(state.input.glide.is_some());
        }
    }

    #[test]
    fn outward_notches_do_not_notify_the_mounted_columns_shell() {
        use crate::{columns::geometry::Slot, window::columns_tests::host};
        use std::cell::Cell;

        let mut cx = host::context();
        let (handle, _requests) = host::open(&mut cx, "/srv/a/b/c");
        host::change(&mut cx, handle, |shell, window, cx| {
            let names: Vec<_> = (0..120).map(|row| format!("row-{row}")).collect();
            let rows: Vec<_> = names.iter().map(|name| (name.as_str(), false)).collect();
            host::peek(shell, "/srv/a/b", &rows, false, window, cx);
            host::settle(shell, window, cx);
        });
        host::frame(&mut cx, handle);
        let entity = handle.update(&mut cx, |_, _, cx| cx.entity()).unwrap();
        let changes = Rc::new(Cell::new(0));
        let heard = Rc::clone(&changes);
        let _watch = cx.update(|app| app.observe(&entity, move |_, _| heard.set(heard.get() + 1)));
        host::change(&mut cx, handle, |shell, _, cx| {
            let host = shell.panes[0].as_ref().unwrap();
            let columns = host.columns.as_ref().unwrap();
            let frame = columns.scroll[Slot::Parent.index()].input.frame.unwrap();
            let event = ScrollWheelEvent {
                position: frame.bounds.center(),
                delta: ScrollDelta::Lines(point(0., 3.)),
                ..Default::default()
            };
            assert!(frame.max_scroll() > 0.);
            assert_eq!(frame.scroll, 0.);
            shell.columns_scroll_wheel(0, &event, cx);
            let host = shell.panes[0].as_ref().unwrap();
            assert_eq!(host.columns.as_ref().unwrap().area.scroll(Slot::Parent), 0.);
            assert!(
                host.nav.gate.navigation_until > host.pane.now(),
                "the wheel reached the track"
            );
        });
        assert_eq!(changes.get(), 0);
    }
}

#[cfg(test)]
#[path = "columns_pacing_tests.rs"]
mod pacing_tests;
