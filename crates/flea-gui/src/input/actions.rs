use crate::{
    list::pane::{page_items, Move},
    state::Shell,
};
use gpui::{Context, KeyDownEvent, Window};

// Marks.js follow only(cursor, keep): a lone mark moves with a plain move, and a carried landing stays the landing, so Escape still climbs through it.
pub(crate) fn follow_cursor(host: &mut crate::window::pane::PaneHost, from: usize) {
    host.input
        .selection
        .follow(&mut host.selected, host.pane.cursor);
    if let Some((listing, row)) = host.nav.landed
        && row == from
        && host.selected == [host.pane.cursor]
    {
        host.nav.landed = Some((listing, host.pane.cursor));
    }
}

impl Shell {
    /// Focus.js handleKey: a tracking selection band takes every key; Escape rolls it back and the rest do nothing.
    pub(crate) fn band_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let tracking = self.panes[self.focus_side]
            .as_ref()
            .is_some_and(|host| host.input.band.is_some());
        if !tracking {
            return false;
        }
        if event.keystroke.key == "escape" {
            self.input_action("escape", window, cx);
        }
        cx.stop_propagation();
        true
    }

    /// One Tab or Shift+Tab along the window's ring from `current`, the stop the keyboard is on.
    pub(crate) fn ring_step(
        &mut self,
        current: &str,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dual = self.view == crate::window::startup::View::Dual;
        if dual
            && current == "list"
            && ((forward && self.focus_side == 0) || (!forward && self.focus_side == 1))
        {
            self.set_focus_side(1 - self.focus_side);
            self.enter_list_stop(forward, window, cx);
        } else if let Some(stop) = self.input.step(current, forward) {
            window.focus(&stop.handle, cx);
            self.keyboard.context = stop.context;
            if stop.name == "rail" {
                self.set_focus_side(0);
            } else if stop.name == "chrome" {
                self.enter_chrome(forward, window, cx);
            } else if stop.name == "strip" {
                self.enter_strip(forward);
            }
        } else {
            self.set_focus_side(usize::from(dual && !forward));
            self.enter_list_stop(forward, window, cx);
            self.keyboard.context = flea::keys::Context::Listing;
        }
        self.keyboard.disarm();
        cx.notify();
    }

    pub(crate) fn input_action(
        &mut self,
        action: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.wheel_blocked(cx) {
            return true;
        }
        if let Some(host) = &mut self.panes[self.focus_side]
            && host.input.band.is_some()
        {
            if action == "escape" {
                host.input.cancel(&mut host.selected, &mut host.pane.cursor);
                cx.notify();
            }
            return true;
        }
        if action == "focusNext" || action == "focusPrevious" {
            let current = self.focus_view(window, cx);
            self.ring_step(current, action == "focusNext", window, cx);
            return true;
        }
        if action == "escape" && !matches!(self.focus_view(window, cx), "" | "list") {
            window.focus(&self.overlay_return_focus(cx), cx);
            self.keyboard.context = flea::keys::Context::Listing;
            cx.notify();
            return true;
        }
        if self.keyboard.context != flea::keys::Context::Listing {
            return false;
        }
        if action == "escape" && self.escape_pending_input() {
            return true;
        }
        let climbs = action == "escape" && self.escape_climbs();
        if let Some(step) = step_of(action) {
            return self.move_on(self.focus_side, action, step, 1, window, cx);
        }
        let Some(host) = &mut self.panes[self.focus_side] else {
            return false;
        };
        if action == "toggleSelect" && !host.row_shown(host.pane.cursor) {
            return true;
        }
        if host.nav.has_size_sort()
            && matches!(action, "toggleSelect" | "selectAll" | "invertSelection")
        {
            let held = &host.pane.held;
            let needs_rows = match action {
                "toggleSelect" => {
                    // A full selection travels without row identities, so its toggle waits for the sorted landing.
                    held.row(host.pane.cursor).is_none() || host.selected.len() == held.total
                }
                "invertSelection" => held.rows.len() < held.total || host.nav.size_sort_locating(),
                _ => false,
            };
            if host.input.queued.is_some() || needs_rows {
                host.queue_input(action);
                return true;
            }
        }
        let cleared_pending = action == "escape" && host.nav.clear_locating_size_marks();
        // Empty Escape still cancels a ground click, then falls through to the listing's notice or climb.
        if action == "escape" && host.selected.is_empty() {
            host.input.selection.reset();
        }
        match action {
            "toggleSelect" if host.pane.cursor < host.pane.held.total => {
                let pending = host
                    .pane
                    .held
                    .row(host.pane.cursor)
                    .is_some_and(|row| host.nav.take_locating_size_mark(&row.name));
                if pending && host.selected.binary_search(&host.pane.cursor).is_err() {
                    return true;
                }
                if !host
                    .input
                    .selection
                    .promote(&host.selected, host.pane.cursor)
                {
                    host.input
                        .selection
                        .toggle(&mut host.selected, host.pane.cursor);
                }
            }
            "selectAll" => host.input.selection.all(
                &mut host.selected,
                host.pane.held.total,
                host.input.shown.as_deref(),
                false,
            ),
            "invertSelection" => host.input.selection.all(
                &mut host.selected,
                host.pane.held.total,
                host.input.shown.as_deref(),
                true,
            ),
            "clearSelection" => {
                host.nav.clear_locating_size_marks();
                host.input.selection.clear(&mut host.selected);
            }
            // Focus.js:187-193 unwinds filter, search, Recent, status and escape-up before escapePressed clears marks last; the climb is the listing family's (window/dispatch/listing.rs).
            "escape" if cleared_pending || (!host.selected.is_empty() && !climbs) => {
                host.input.selection.clear(&mut host.selected)
            }
            _ => return false,
        }
        host.nav.landed = None;
        host.input.pulled = None;
        host.input.keyboard();
        self.keyboard.disarm();
        cx.notify();
        true
    }
}

fn step_of(action: &str) -> Option<Move> {
    match action {
        "cursorUp" | "extendUp" => Some(Move::Up),
        "cursorDown" | "extendDown" => Some(Move::Down),
        "pageUp" => Some(Move::PageUp),
        "pageDown" => Some(Move::PageDown),
        "cursorFirst" => Some(Move::Home),
        "cursorLast" => Some(Move::End),
        _ => None,
    }
}

#[path = "actions_queue.rs"]
pub(super) mod queue;
pub(crate) use queue::{defer_move, held, Queued};

#[path = "step_index.rs"]
mod indices;

impl Shell {
    fn move_on(
        &mut self,
        side: usize,
        action: &str,
        step: Move,
        count: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let following = self.quick_look_open(cx);
        let Some(host) = &mut self.panes[side] else {
            return false;
        };
        // The re-read renumbers the rows, so the key waits for it instead of moving the rows it replaces.
        if host.pane.busy() {
            host.queue_input(action);
            return true;
        }
        host.jump.owner.cancel_pending_moves();
        let from = host.pane.cursor;
        let before_scroll = host.pane.scroll_y;
        let wrap = flea::ui_logic_settings_pages::pages::is_true(
            &self.launch.settings.data,
            &["wrapAtEnds"],
        );
        let frame = if self.view == crate::window::startup::View::Columns {
            host.columns_key_frame(self.grows[side])
        } else {
            host.input.frame
        };
        let to = if let Some(frame) = frame {
            if frame.total == 0 {
                return true;
            }
            let at = host.input.view_index(from);
            // Quick Look follows adjacent files, regardless of the grid behind it.
            let columns = if following { 1 } else { frame.columns.max(1) };
            let page = page_items((frame.viewport() / frame.row).ceil() as usize) * columns;
            let to = indices::advance(
                at,
                frame.total,
                columns,
                page,
                step,
                count,
                wrap && !action.starts_with("extend"),
            );
            host.input.index(to)
        } else {
            let total = host.pane.held.total;
            if total == 0 {
                return true;
            }
            let page = page_items(host.pane.visible_rows());
            indices::advance(
                from,
                total,
                1,
                page,
                step,
                count,
                wrap && !action.starts_with("extend"),
            )
        };
        if defer_move(host, action, to) {
            return true;
        }
        let scroll = frame.map(|mut frame| {
            frame.scroll = before_scroll;
            let target = host.input.view_index(to);
            if matches!(step, Move::Up | Move::Down) {
                super::scroll::reveal_step(frame, host.input.view_index(from), target, 3)
            } else {
                super::scroll::reveal(frame, target, 3)
            }
        });
        if !matches!(step, Move::Up | Move::Down)
            && !following
            && let Some(scroll) = scroll
            && host.hold_jump(scroll, Some(to), false, &self.locale)
        {
            return true;
        }
        host.pane.cursor = to;
        if let Some(scroll) = scroll {
            host.pane.scroll_to(scroll);
        } else {
            host.pane.reveal_cursor();
        }
        if host.pane.cursor == from && host.pane.scroll_y == before_scroll {
            return true;
        }
        let extend = action.starts_with("extend");
        let pulled = host.input.take_pull(from, host.pane.held.listing);
        if extend {
            // Selection.js dropLone: a deliberate change spends the landing, so Escape no longer climbs past it.
            host.nav.landed = None;
            host.input.selection.extend(
                &mut host.selected,
                from,
                host.pane.cursor,
                pulled,
                &host.input.shown,
            );
        } else {
            follow_cursor(host, from);
        }
        host.input.keyboard();
        if host.pane.scroll_y != before_scroll {
            host.input.moved(cx.background_executor().now());
        }
        self.seam.selected(host.pane.cursor);
        self.arm_input_tick(side, window, cx);
        cx.notify();
        true
    }
}

#[cfg(test)]
#[path = "actions_tests.rs"]
mod tests;
