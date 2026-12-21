//! Wheel and lane gestures write only the painted track they own.
use super::super::pane::PaneHost;
use crate::{
    columns::{geometry::Slot, TrackRows},
    input::scroll::Bar,
    state::Shell,
};
use gpui::{
    Context, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ScrollEvent, Window,
};

pub(super) fn write(host: &mut PaneHost, slot: Slot, y: f32) {
    if slot == Slot::Active {
        host.pane.scroll_to(y);
    } else if let Some(columns) = &mut host.columns {
        let before = columns.area.scroll(slot);
        // The painted refusal band is this track's grown end, so a wheel never pulls the sentence back out.
        let band = columns.painters.get(slot).map_or(0., |paint| {
            paint
                .borrow()
                .drawn
                .as_ref()
                .map_or(0., |drawn| drawn.grow.band)
        });
        columns.area.scroll_grown(slot, y - before, band);
    }
}

impl Shell {
    pub(crate) fn columns_scroll_hold(&mut self, side: usize, position: gpui::Point<gpui::Pixels>) {
        let Some(host) = &mut self.panes[side] else {
            return;
        };
        let Some(columns) = &mut host.columns else {
            return;
        };
        let slot = columns.area.tracks().iter().find_map(|view| {
            let drawn = columns.painters.get(view.slot)?.borrow();
            drawn
                .drawn
                .as_ref()?
                .bounds
                .contains(&position)
                .then_some(view.slot)
        });
        let Some(slot) = slot else { return };
        if let Some(to) = columns.scroll[slot.index()].hold() {
            write(host, slot, to)
        }
    }

    #[cfg(test)]
    pub(crate) fn columns_scroll_wheel(
        &mut self,
        side: usize,
        event: &ScrollEvent,
        cx: &mut Context<Self>,
    ) {
        self.columns_scroll_wheel_at(side, event, None, cx);
    }

    /// One wheel event on the track under the pointer, with its device time in wrapping milliseconds.
    pub(crate) fn columns_scroll_wheel_at(
        &mut self,
        side: usize,
        event: &ScrollEvent,
        stamp: Option<u32>,
        cx: &mut Context<Self>,
    ) {
        if self.view != super::super::startup::View::Columns {
            return;
        }
        let now = cx.background_executor().now();
        let reduced = cx.reduce_motion();
        let blocked = self.pointer_input_blocked(event.position, cx);
        let Some(host) = self.panes[side].as_mut() else {
            return;
        };
        host.cancel_pending_input();
        let Some(columns) = &mut host.columns else {
            return;
        };
        let slot = columns.area.tracks().iter().find_map(|view| {
            let paint = columns.painters.get(view.slot)?.borrow();
            let drawn = paint.drawn.as_ref()?;
            (std::rc::Rc::ptr_eq(&drawn.tracks, columns.area.tracks())
                && drawn.bounds.contains(&event.position)
                && !matches!(view.rows, TrackRows::Preview)
                && view.enabled)
                .then_some(view.slot)
        });
        let Some(slot) = slot else { return };
        let state = &mut columns.scroll[slot.index()];
        // A card's own surface stops the wheel above it, so a card beside the track never does.
        if blocked || host.pane.busy() || state.input.grab.is_some() {
            state.input.halt();
            state.input.stroke = false;
            return;
        }
        host.nav.gate.navigating(host.pane.now());
        let scroll = state.input.frame.map(|frame| frame.scroll);
        let motion = state.input.motion_state();
        if state.wheel(event, (now, stamp), reduced) {
            cx.stop_propagation();
        }
        let after = state.input.frame.map(|frame| frame.scroll);
        let moving = motion != state.input.motion_state();
        if let Some(y) = after.filter(|_| scroll != after) {
            write(host, slot, y);
        }
        if scroll != after || moving {
            self.notify_pane_motion(side, cx);
        }
    }

    pub(crate) fn columns_bar_down(
        &mut self,
        side: usize,
        slot: Slot,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.view != super::super::startup::View::Columns {
            return;
        }
        if event.button != MouseButton::Left || self.pointer_input_blocked(event.position, cx) {
            return;
        }
        let Some(host) = self.panes[side].as_mut().filter(|host| !host.pane.busy()) else {
            return;
        };
        host.cancel_pending_input();
        let Some(columns) = &mut host.columns else {
            return;
        };
        let state = &mut columns.scroll[slot.index()];
        let Some(frame) = state
            .input
            .frame
            .filter(|f| f.in_lane(event.position) && f.max_scroll() > 0.5)
        else {
            return;
        };
        state.input.halt();
        let bar = Bar::new(frame);
        let (_, y) = frame.local(event.position);
        let grab = if y >= bar.offset && y <= bar.offset + bar.handle {
            y - bar.offset
        } else {
            bar.handle / 2.
        };
        state.input.grab = Some(grab);
        state.input.moved(cx.background_executor().now());
        let to = bar.position(frame, y - grab);
        if slot == Slot::Active
            && to != frame.scroll
            && host.hold_jump(to, None, false, &self.locale)
        {
            if let Some(columns) = &mut host.columns {
                columns.scroll[slot.index()].input.grab = None;
            }
            cx.stop_propagation();
            cx.notify();
            return;
        }
        let Some(columns) = host.columns.as_mut() else {
            return;
        };
        let state = &mut columns.scroll[slot.index()];
        state.input.wrote = Some(to);
        state.input.frame.as_mut().unwrap().scroll = to;
        write(host, slot, to);
        self.hold_pointer(side, true, window, cx);
        cx.stop_propagation();
        cx.notify();
    }

    pub(crate) fn columns_bar_move(
        &mut self,
        side: usize,
        slot: Slot,
        event: &MouseMoveEvent,
        hovered: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let blocked = self.pointer_input_blocked(event.position, cx);
        let Some(host) = self.panes[side].as_mut() else {
            return;
        };
        let Some(columns) = &mut host.columns else {
            return;
        };
        let state = &mut columns.scroll[slot.index()];
        let Some(frame) = state.input.frame else {
            return;
        };
        let lane = hovered && frame.in_lane(event.position);
        let mut changed = lane != state.input.in_lane;
        state.input.in_lane = lane;
        if let Some(grab) = state.input.grab {
            if blocked || host.pane.busy() || event.pressed_button != Some(MouseButton::Left) {
                state.input.grab = None;
                self.hold_pointer(side, false, window, cx);
                cx.notify();
                return;
            }
            let (_, y) = frame.local(event.position);
            let to = Bar::new(frame).position(frame, y - grab);
            state.input.moved(cx.background_executor().now());
            state.input.wrote = Some(to);
            state.input.frame.as_mut().unwrap().scroll = to;
            write(host, slot, to);
            changed = true;
            cx.stop_propagation();
        }
        if changed {
            cx.notify()
        }
    }

    pub(crate) fn columns_bar_up(
        &mut self,
        side: usize,
        slot: Slot,
        event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.button != MouseButton::Left {
            return;
        }
        let Some(state) = self.panes[side]
            .as_mut()
            .and_then(|h| h.columns.as_mut())
            .map(|c| &mut c.scroll[slot.index()])
        else {
            return;
        };
        let grabbed = state.input.grab.take().is_some();
        state.release(cx.background_executor().now(), cx.reduce_motion());
        if state.input.moving() {
            cx.notify()
        }
        if grabbed {
            self.hold_pointer(side, false, window, cx);
            cx.stop_propagation();
            cx.notify();
        }
    }
}
