//! The shared viewport scroller drives Grid's own position without changing its cursor or selection.
use super::{host::GridHost, Shown};
use crate::{
    input::{
        past_slop,
        scroll::{Bar, Grab},
        Frame,
    },
    state::Shell,
    window::pane::PaneHost,
};
use gpui::{Context, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Window};

// The scroll the view took, which the held thumb follows on from.
fn scroll_to(host: &mut PaneHost, frame: Frame, position: f32, now: std::time::Instant) -> f32 {
    let Some(grid) = host.grid.as_mut() else {
        return frame.scroll;
    };
    let shown = host
        .filter
        .shown
        .as_deref()
        .map_or(Shown::All(host.pane.held.total), Shown::Only);
    host.nav.user_scrolled();
    grid.land();
    grid.view.scroll_by(
        shown,
        &GridHost::focus(&host.pane),
        position - grid.view.scroll,
    );
    let scroll = grid.view.scroll;
    if scroll != frame.scroll {
        host.input.moved(now);
    }
    scroll
}

impl Shell {
    pub(crate) fn grid_bar_down(
        &mut self,
        side: usize,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.button != MouseButton::Left || self.pointer_input_blocked(event.position, cx) {
            return;
        }
        let Some(host) = self.panes[side]
            .as_mut()
            .filter(|host| !host.pane.busy() && !host.stopped)
        else {
            return;
        };
        let Some(frame) = host
            .input
            .frame
            .filter(|frame| frame.listing == host.pane.held.listing)
        else {
            return;
        };
        if !frame.in_lane(event.position)
            || frame.max_scroll() <= 0.5
            || host
                .grid
                .as_ref()
                .is_none_or(|grid| grid.next_view.is_some())
        {
            return;
        }
        let bar = Bar::new(frame);
        let (_, y) = frame.local(event.position);
        host.cancel_pending_input();
        host.input.halt();
        host.input.press = None;
        let scroll = host
            .grid
            .as_ref()
            .map_or(frame.scroll, |grid| grid.view.drawn_scroll());
        if let Some(grab) = bar.grab(y, Frame { scroll, ..frame }) {
            if let Some(grid) = host.grid.as_mut() {
                grid.land();
            }
            host.input.grab = Some(grab);
        } else {
            let start = (y - bar.handle / 2.).clamp(0., bar.travel);
            let position = bar.position(frame, start);
            if !host.hold_jump(position, None, true, &self.locale) {
                let scroll = scroll_to(host, frame, position, cx.background_executor().now());
                host.input.grab = Some(Grab::new(y, y - start, scroll));
            }
        }
        self.hold_pointer(side, true, window, cx);
        self.focus_pane(side, cx);
        window.focus(&self.focus, cx);
        self.keyboard.context = flea::keys::Context::Listing;
        self.keyboard.disarm();
        self.arm_input_tick(side, window, cx);
        cx.stop_propagation();
        cx.notify();
    }

    pub(crate) fn grid_bar_move(
        &mut self,
        side: usize,
        event: &MouseMoveEvent,
        hovered: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let blocked = self.pointer_input_blocked(event.position, cx);
        let Some(host) = self.panes[side].as_mut() else {
            return;
        };
        // A left tile press past the slop is no tap, as in List, even when Drag files refused its drag (#534).
        if let Some(press) = host.input.press.as_mut() {
            press.dragged |= press.event.button == MouseButton::Left
                && past_slop(press.event.position, event.position);
        }
        if blocked
            || host.pane.busy()
            || host.stopped
            || host
                .grid
                .as_ref()
                .is_none_or(|grid| grid.next_view.is_some())
        {
            host.input.grab = None;
            return;
        }
        let Some(frame) = host
            .input
            .frame
            .filter(|frame| frame.listing == host.pane.held.listing)
        else {
            host.input.grab = None;
            return;
        };
        let was = host.input.in_lane;
        host.input.in_lane = hovered && frame.in_lane(event.position);
        if let Some(mut grab) = host.input.grab {
            let (_, y) = frame.local(event.position);
            let scroll = host
                .grid
                .as_ref()
                .map_or(frame.scroll, |grid| grid.view.scroll);
            let to = grab.drag(Frame { scroll, ..frame }, y);
            if to != scroll {
                grab.stood(scroll_to(host, frame, to, cx.background_executor().now()));
            }
            host.input.grab = Some(grab);
        }
        if was != host.input.in_lane || host.input.grab.is_some() {
            self.arm_input_tick(side, window, cx);
            self.notify_pane_motion(side, cx);
        }
    }

    pub(crate) fn grid_bar_up(
        &mut self,
        side: usize,
        event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let released = event.button == MouseButton::Left
            && self.panes[side].as_mut().is_some_and(|host| {
                let grabbed = host.input.grab.take().is_some();
                if grabbed {
                    host.input.press = None;
                }
                grabbed
            });
        if released {
            self.arm_input_tick(side, window, cx);
            cx.notify();
        }
    }
}
