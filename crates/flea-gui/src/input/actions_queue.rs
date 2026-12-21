use super::step_of;
use crate::{state::Shell, window::pane::PaneHost};
use gpui::{Context, Window};

const MAX_KEYS: usize = 64;
const MAX_AGE_MS: u64 = 3_000;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::input) struct Owner {
    pane: u64,
    request: usize,
    listing: usize,
    tab: Option<u64>,
    epoch: u64,
}

pub(crate) struct Queued {
    runs: Vec<(&'static str, usize)>,
    owner: Owner,
    since: u64,
    count: usize,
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
        "cursorLeft" => "cursorLeft",
        "cursorRight" => "cursorRight",
        "extendLeft" => "extendLeft",
        "extendRight" => "extendRight",
        _ => return None,
    })
}

impl Shell {
    pub(crate) fn cancel_pending_input(&mut self) {
        for host in self.panes.iter_mut().flatten() {
            host.cancel_pending_input();
        }
    }

    pub(crate) fn escape_pending_input(&mut self) -> bool {
        self.panes[self.focus_side].as_mut().is_some_and(|host| {
            host.prune_jump();
            if host.input.has_queued() || host.input.has_jump() {
                host.cancel_pending_input();
                true
            } else {
                false
            }
        })
    }

    /// Retain navigation input against the destination while its listing is in flight.
    pub(crate) fn hold_cursor_key(&mut self, action: &str) -> bool {
        let Some(host) = &mut self.panes[self.focus_side] else {
            return false;
        };
        host.prune_jump();
        if (action == "open" || held(action).is_some())
            && (host.pane.busy() || host.input.has_jump())
            && host.input.band.is_none()
        {
            host.queue_input(action);
            return true;
        }
        false
    }

    pub(crate) fn replay_queued(
        &mut self,
        side: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let blocked = side != self.focus_side
            || !window.is_window_active()
            || self.keyboard.context != flea::keys::Context::Listing
            || self.input_blocked(cx)
            || self.rename.edit.is_some();
        let Some(host) = &mut self.panes[side] else {
            return;
        };
        host.prune_jump();
        let Some(queued) = &host.input.queued else {
            return;
        };
        let owner = host.input_owner();
        let mut expected = queued.owner;
        if expected.listing == 0 {
            expected.listing = owner.listing;
        }
        if blocked
            || host.stopped
            || host.input.band.is_some()
            || (!host.pane.busy() && host.pane.held.total == 0)
        {
            host.cancel_pending_input();
            return;
        }
        if owner != expected || host.pane.now().saturating_sub(queued.since) >= MAX_AGE_MS {
            host.input.queued = None;
            return;
        }
        if host.pane.busy()
            || host.input.has_jump()
            || !host.pane.swap.sorts_out.is_empty()
            || host
                .nav
                .anchor
                .as_ref()
                .is_some_and(|anchor| anchor.path == host.pane.path())
        {
            return;
        }
        let Some(mut queued) = host.input.queued.take() else {
            return;
        };
        queued.owner = owner;
        if let Some(frame) = &mut host.input.frame {
            frame.total = host.pane.held.total;
        }
        while let Some((action, count)) = queued.runs.first_mut() {
            let action = *action;
            // A discrete key can start a second window request. Only adjacent List steps batch.
            let step = step_of(action);
            let batch = self.view != crate::window::startup::View::Grid
                && matches!(
                    action,
                    "cursorUp" | "cursorDown" | "extendUp" | "extendDown"
                );
            let repeats = if batch { *count } else { 1 };
            *count -= repeats;
            queued.count -= repeats;
            if *count == 0 {
                queued.runs.remove(0);
            }
            if !self.grid_key(action, cx) {
                if let Some(step) = step {
                    self.move_on(side, action, step, repeats, window, cx);
                } else if matches!(action, "open" | "cursorLeft" | "cursorRight") {
                    self.run_key_action(action, Default::default(), false, false, window, cx);
                } else {
                    self.input_action(action, window, cx);
                }
            }
            if side != self.focus_side
                || !window.is_window_active()
                || self.keyboard.context != flea::keys::Context::Listing
                || self.input_blocked(cx)
                || self.rename.edit.is_some()
            {
                break;
            }
            let Some(host) = &mut self.panes[side] else {
                break;
            };
            if host.input_owner() != owner || host.stopped {
                break;
            }
            if host.input.has_jump() || host.input.has_queued() {
                queued.runs.splice(
                    0..0,
                    host.input.queued.take().into_iter().flat_map(|q| q.runs),
                );
                queued.count = queued.runs.iter().map(|(_, count)| count).sum();
                if queued.count > 0 {
                    host.input.queued = Some(queued);
                }
                break;
            }
        }
    }
}

impl crate::input::PaneInput {
    pub(crate) fn has_queued(&self) -> bool {
        self.queued.is_some()
    }

    pub(crate) fn has_jump(&self) -> bool {
        self.jump.is_some()
    }

    pub(in crate::input) fn cancel_pending(&mut self) -> Option<crate::input::jump::Jump> {
        self.queued = None;
        self.owner_epoch = self.owner_epoch.wrapping_add(1);
        self.jump.take()
    }
}

impl PaneHost {
    pub(crate) fn cancel_pending_input(&mut self) {
        if let Some(request) = self.input.cancel_pending().and_then(|jump| jump.request) {
            self.pane.requests.retire(request);
        }
    }
    pub(in crate::input) fn input_owner(&self) -> Owner {
        Owner {
            pane: self.pane.identity(),
            request: self.pane.list_requests,
            listing: self.pane.held.listing,
            tab: self.input.owner_tab,
            epoch: self.input.owner_epoch,
        }
    }

    pub(crate) fn queue_input(&mut self, action: &str) {
        let action = match action {
            "invertSelection" => "invertSelection",
            "selectAll" => "selectAll",
            "toggleSelect" => "toggleSelect",
            "open" => "open",
            _ => match held(action) {
                Some(action) => action,
                None => return,
            },
        };
        let mut owner = self.input_owner();
        // The request owns input until its listing is committed. An in-place size sort also renumbers rows.
        if self.pane.busy() || self.nav.has_size_sort() {
            owner.listing = 0;
        }
        let now = self.pane.now();
        let queued = self.input.queued.get_or_insert_with(|| Queued {
            runs: Vec::new(),
            owner,
            since: now,
            count: 0,
        });
        if queued.owner != owner {
            *queued = Queued {
                runs: Vec::new(),
                owner,
                since: now,
                count: 0,
            };
        }
        if queued.count >= MAX_KEYS || now.saturating_sub(queued.since) >= MAX_AGE_MS {
            return;
        }
        queued.count += 1;
        match queued.runs.last_mut() {
            Some((last, count)) if *last == action => *count += 1,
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
        host.queue_input(action);
        return true;
    }
    false
}

#[cfg(test)]
#[gpui::test]
fn queue_caps_alternating_keys_and_expires_the_whole_run(cx: &mut gpui::TestAppContext) {
    let (backend, _lines) = crate::backend::Backend::test_lines();
    let (shell, cx) = cx.add_window_view(|_, cx| crate::state::tests::shell_with(backend, cx));
    cx.update(|window, cx| {
        window.activate_window();
        shell.update(cx, |shell, _| {
            let host = shell.panes[0].as_mut().unwrap();
            for _ in 0..MAX_KEYS {
                host.queue_input("cursorDown");
                host.queue_input("cursorUp");
            }
            let queued = host.input.queued.as_ref().unwrap();
            assert_eq!(queued.runs.len(), MAX_KEYS);
            assert_eq!(queued.count, MAX_KEYS);
        });
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(MAX_AGE_MS));
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.panes[0].as_mut().unwrap().queue_input("open");
            shell.replay_queued(0, window, cx);
            let host = shell.panes[0].as_ref().unwrap();
            assert!(!host.input.has_queued());
            assert_eq!(host.pane.cursor, 0);
        });
    });
}
