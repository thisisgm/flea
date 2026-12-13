use super::step_of;
use crate::{state::Shell, window::pane::PaneHost};
use gpui::{Context, Window};

/// The cursor keys the re-read guard held for their own folder, in order, each run of one key counted once.
pub(crate) struct Queued {
    runs: Vec<(&'static str, usize)>,
    path: String,
}

// The held action's own name, so a run keeps no copy of the key.
pub(crate) fn held(action: &str) -> Option<&'static str> {
    Some(match action {
        "cursorUp" => "cursorUp",
        "cursorDown" => "cursorDown",
        "extendUp" => "extendUp",
        "extendDown" => "extendDown",
        "pageUp" => "pageUp",
        "pageDown" => "pageDown",
        "cursorFirst" => "cursorFirst",
        "cursorLast" => "cursorLast",
        "extendLast" => "extendLast",
        _ => return None,
    })
}

impl Shell {
    /// The row-action guard swallows keys while the listing is out; a cursor key is held for the re-read instead.
    pub(crate) fn hold_cursor_key(&mut self, action: &str) {
        if let Some(host) = &mut self.panes[self.focus_side] {
            if held(action).is_some()
                && host.pane.busy()
                && host.pane.place() == host.pane.path()
                && host.input.band.is_none()
            {
                host.input.queue(action, host.pane.place());
            }
        }
    }

    /// After each reply: a held key lands once its folder's re-read and anchor have, and goes stale when the folder or focus changes.
    pub(crate) fn replay_queued(
        &mut self,
        side: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(host) = self.panes.get_mut(side).and_then(Option::as_mut) else {
            return;
        };
        let Some(queued) = &host.input.queued else {
            return;
        };
        if queued.path != host.pane.place() {
            host.input.queued = None;
            return;
        }
        let anchored = host
            .nav
            .anchor
            .as_ref()
            .is_some_and(|anchor| anchor.path == host.pane.path());
        if host.pane.busy() || !host.pane.swap.sorts_out.is_empty() || anchored {
            return;
        }
        let Some(queued) = host.input.queued.take() else {
            return;
        };
        if side != self.focus_side
            || self.keyboard.context != flea::keys::Context::Listing
            || host.input.band.is_some()
        {
            return;
        }
        // The drawn frame still counts the replaced rows until the next prepaint.
        if let Some(frame) = &mut host.input.frame {
            frame.total = host.pane.held.total;
        }
        if self.input_blocked(cx) {
            return;
        }
        for (action, count) in queued.runs {
            if self.view == crate::window::startup::View::Grid && self.grid_key(action, cx) {
                for _ in 1..count {
                    self.grid_key(action, cx);
                }
            } else if let Some(step) = step_of(action) {
                self.move_on(side, action, step, count, window, cx);
            } else {
                for _ in 0..count {
                    self.input_action(action, window, cx);
                }
            }
        }
    }
}

impl crate::input::PaneInput {
    pub(crate) fn has_queued(&self) -> bool {
        self.queued.is_some()
    }

    pub(crate) fn queue(&mut self, action: &str, place: &str) {
        let action = match action {
            "invertSelection" => "invertSelection",
            "selectAll" => "selectAll",
            "toggleSelect" => "toggleSelect",
            "escape" => "escape",
            "cursorLeft" => "cursorLeft",
            "cursorRight" => "cursorRight",
            "extendLeft" => "extendLeft",
            "extendRight" => "extendRight",
            _ => match held(action) {
                Some(action) => action,
                None => return,
            },
        };
        let queued = match &mut self.queued {
            Some(queued) if queued.path == place => queued,
            slot => slot.insert(Queued {
                runs: Vec::new(),
                path: place.to_owned(),
            }),
        };
        match queued.runs.last_mut() {
            Some((last, count)) if *last == action => *count = count.saturating_add(1),
            _ => queued.runs.push((action, 1)),
        }
    }
}

pub(crate) fn defer_move(host: &mut PaneHost, action: &str, to: usize) -> bool {
    if !host.nav.has_size_sort() {
        return false;
    }
    let held = &host.pane.held;
    let from = host.pane.cursor;
    let off_window = held.row(to).is_none()
        || (action.starts_with("extend") && {
            let pulled = host
                .input
                .pulled
                .as_ref()
                .filter(|pull| pull.to == from && pull.listing == held.listing);
            let first = host
                .input
                .selection
                .range_start(from, pulled.map(|pull| pull.from));
            held.row(first).is_none() || (held.indexed() && held.rows.len() < held.total)
        });
    if host.input.queued.is_some() || off_window {
        host.input.queue(action, host.pane.path());
        return true;
    }
    false
}
