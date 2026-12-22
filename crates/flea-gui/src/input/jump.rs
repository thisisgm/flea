//! A discrete jump keeps its current rows and cursor until its destination window arrives.
use crate::{
    state::Shell,
    window::{locale::Snapshot, pane::PaneHost},
};
use gpui::Context;

#[cfg(test)]
#[path = "jump_tests.rs"]
pub(crate) mod tests;

#[derive(Clone, Copy)]
pub(in crate::input) struct Jump {
    owner: super::actions::queue::Owner,
    cancelled: usize,
    scroll: f32,
    cursor: Option<usize>,
    grid: bool,
    pub(in crate::input) request: Option<crate::pane::requests::WindowRequest>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum JumpRefusal {
    None,
    Retired,
    Active,
}

impl PaneHost {
    pub(crate) fn prune_jump(&mut self) {
        if self.input.jump.is_some_and(|jump| {
            jump.owner != self.input_owner()
                || jump.cancelled != self.pane.requests.cancelled
                || self.pane.requests.refused.is_some()
                || self.pane.held.total == 0
                || self.pane.busy()
                || self.stopped
        }) {
            self.cancel_pending_input();
        }
    }

    pub(crate) fn refuse_jump(&mut self, event: &crate::backend::Event) -> JumpRefusal {
        let (operation, path) = match event {
            crate::backend::Event::Refused {
                operation, path, ..
            }
            | crate::backend::Event::Reply(flea::protocol::Reply::Error {
                operation, path, ..
            }) => (operation.as_str(), path.as_str()),
            _ => return JumpRefusal::None,
        };
        if operation != "window"
            || !(path.is_empty() || path == self.pane.place() || path == self.pane.path())
        {
            return JumpRefusal::None;
        }
        if self
            .pane
            .requests
            .drop_retired_refusal(self.pane.held.listing)
        {
            return JumpRefusal::Retired;
        }
        self.prune_jump();
        let jumping = self.input.has_jump();
        if jumping || self.pane.requests.outstanding.is_some() {
            let _ = self.input.cancel_pending();
        }
        if jumping {
            self.pane.requests.cancel();
            JumpRefusal::Active
        } else {
            JumpRefusal::None
        }
    }

    pub(crate) fn hold_jump(
        &mut self,
        scroll: f32,
        cursor: Option<usize>,
        grid: bool,
        locale: &Snapshot,
    ) -> bool {
        let owner = self.input_owner();
        let pane = &mut self.pane;
        let shown = self.input.shown.as_deref();
        let total = shown.map_or(pane.held.total, <[usize]>::len);
        if total == 0 {
            if self.input.has_jump() {
                self.cancel_pending_input();
            }
            return false;
        }
        let ((first, end), (cur_first, cur_end)) = if grid {
            let Some(grid) = &self.grid else { return false };
            let shown = shown.map_or(crate::grid::Shown::All(total), crate::grid::Shown::Only);
            let layout = grid.view.layout(shown);
            let span = layout.drawn(scroll);
            let current = layout.drawn(grid.view.drawn_scroll());
            ((span.start, span.end), (current.start, current.end))
        } else if let Some(frame) = self.input.frame {
            let first = frame.grow.position_at(scroll, frame.row).min(total);
            let end = (frame.grow.position_at(scroll + frame.viewport(), frame.row) + 1).min(total);
            let cur_first = frame.grow.position_at(pane.scroll_y, frame.row).min(total);
            let cur_end = (frame
                .grow
                .position_at(pane.scroll_y + frame.viewport(), frame.row)
                + 1)
            .min(total);
            ((first, end), (cur_first, cur_end))
        } else {
            return false;
        };
        let covered = (first..end).all(|index| {
            pane.held
                .row(shown.map_or(index, |rows| rows[index]))
                .is_some()
        });
        if covered && cursor.is_none_or(|row| pane.held.row(row).is_some()) {
            self.input.jump = None;
            return false;
        }

        let owned = self
            .input
            .jump
            .and_then(|jump| jump.request)
            .filter(|&request| pane.requests.outstanding == Some(request));
        let target = Jump {
            owner,
            cancelled: pane.requests.cancelled,
            scroll,
            cursor,
            grid,
            request: owned,
        };
        self.input.jump = Some(target);
        // Only the scrollbar jumps without a cursor.
        if cursor.is_none() {
            self.nav.user_scrolled();
        }
        if pane.requests.outstanding.is_some() || pane.requests.retired_full(pane.held.listing) {
            return true;
        }
        let request = if let Some(rows) = shown {
            // Keep currently drawn filtered rows alongside the jump target across multi-window fetches.
            let mut wanted = Vec::with_capacity(
                cur_end.saturating_sub(cur_first)
                    + end.saturating_sub(first)
                    + usize::from(cursor.is_some()),
            );
            wanted.extend_from_slice(&rows[cur_first..cur_end]);
            wanted.extend_from_slice(&rows[first..end]);
            if let Some(row) = cursor {
                wanted.push(row);
            }
            pane.requests.wanted_sparse(&pane.held, &wanted)
        } else {
            pane.requests
                .wanted(&pane.held, first, end.saturating_sub(first))
        };
        let (Some(request), Some(backend)) = (request, self.backend.as_ref()) else {
            let _ = self.input.cancel_pending();
            pane.requests.cancel();
            return true;
        };
        if let Err(error) = backend.window(request.start, request.count) {
            let _ = self.input.cancel_pending();
            pane.requests.cancel();
            self.stopped = true;
            if grid && let Some(host) = &mut self.grid {
                host.failure = Some(error);
            } else {
                self.record_error(error, locale);
            }
        } else if let Some(jump) = &mut self.input.jump {
            jump.request = Some(request);
        }
        true
    }
}

impl Shell {
    pub(crate) fn finish_jump(&mut self, side: usize, cx: &mut Context<Self>) {
        let is_grid = self.view == crate::window::startup::View::Grid;
        let Some(host) = self.panes[side].as_mut() else {
            return;
        };
        host.prune_jump();
        let Some(jump) = host.input.jump else { return };
        if is_grid != jump.grid {
            host.cancel_pending_input();
            return;
        }
        if host.pane.requests.outstanding.is_some() {
            return;
        }
        if host.hold_jump(jump.scroll, jump.cursor, jump.grid, &self.locale) {
            return;
        }

        let before = host.pane.cursor;
        if let Some(grid) = host.grid.as_mut().filter(|_| is_grid) {
            grid.land();
            grid.view.scroll = jump.scroll;
        } else {
            host.pane.scroll_to(jump.scroll);
        }
        if let Some(cursor) = jump.cursor {
            host.pane.cursor = cursor;
            super::follow_cursor(host, before);
        } else if !is_grid {
            host.input
                .scrolled(host.pane.scroll_y, &mut host.pane.cursor);
        }
        host.input.moved(cx.background_executor().now());
        self.seam.selected(host.pane.cursor);
        self.record_cursor_step(side, Some(before));
        cx.notify();
    }
}
