// Queues the requests that must see what an active undo, or a write on a server, leaves behind.
use crate::backend::events::Event;
use crate::backend::proto::{parse_request, Request};
use crate::backend::state::State as Shown;
use std::collections::VecDeque;
use std::path::Path;

#[path = "undoqueue.rs"]
mod queue;
#[path = "undoreach.rs"]
mod reach;
#[path = "remotewait.rs"]
mod remotewait;
#[path = "undorules.rs"]
mod rules;
use queue::{Mark, Waiting};
pub(crate) use reach::Scope;
use reach::{Ahead, ANYWHERE};
pub(crate) use remotewait::defer_if_needed;
pub(crate) use rules::{names_rows, writes_by_path};

pub(super) struct Active {
    pub(super) id: usize,
    pub(super) scope: Scope,
}

#[derive(Default)]
pub(crate) struct State {
    pub(super) active: Option<Active>,
    queued: VecDeque<Waiting>,
    held_events: VecDeque<Event>,
    closed: bool,
    // Writes on a server that have not answered or gone slow, by claim id, with what each one changes.
    remote: Vec<(usize, Scope)>,
    // Permission inspections on a server, by request id; only the same dialog's requests wait for one.
    inspecting: Vec<usize>,
    // Something a waiting request may have waited for ended since the loop last asked.
    freed: bool,
    #[cfg(test)]
    pub(super) hold: VecDeque<(std::sync::mpsc::Sender<()>, std::sync::mpsc::Receiver<()>)>,
    #[cfg(test)]
    pub(super) panic_next: bool,
}

fn same_search_event(a: &Event, b: &Event) -> bool {
    matches!(
        (a, b),
        (Event::SearchWalked, Event::SearchWalked)
            | (Event::SearchRefresh, Event::SearchRefresh)
            | (Event::SearchHeld, Event::SearchHeld)
    ) || matches!((a, b), (Event::SearchDelta(x), Event::SearchDelta(y)) if x == y)
}

impl State {
    pub(crate) fn running(&self) -> bool {
        self.active.is_some()
    }

    // True while a request may have to wait for an undo, a write on a server or an inspection there.
    pub(crate) fn holding(&self) -> bool {
        self.running() || !self.remote.is_empty() || !self.inspecting.is_empty()
    }

    // True while an accepted request has not run yet, so the backend cannot leave.
    pub(crate) fn waiting(&self) -> bool {
        !self.queued.is_empty()
    }

    pub(crate) fn begin_remote(&mut self, id: usize, scope: Scope) {
        self.remote.push((id, scope));
    }

    // The write landed or went slow; either way what waited for it is asked again.
    pub(crate) fn end_remote(&mut self, id: usize) {
        let before = self.remote.len();
        self.remote.retain(|(held, _)| *held != id);
        self.freed |= self.remote.len() != before;
    }

    pub(crate) fn begin_inspection(&mut self, id: usize) {
        self.inspecting.push(id);
    }

    pub(crate) fn end_inspection(&mut self, id: usize) {
        if let Some(at) = self.inspecting.iter().position(|held| *held == id) {
            self.inspecting.remove(at);
            // Only the same dialog's requests wait for an inspection, so nothing else is asked again.
            self.freed |= self.queued.iter().any(|waiting| waiting.of_dialog(id));
        }
    }

    pub(crate) fn inspecting(&self) -> bool {
        !self.inspecting.is_empty()
    }

    pub(crate) fn take_freed(&mut self) -> bool {
        std::mem::take(&mut self.freed)
    }

    pub(crate) fn closed(&self) -> bool {
        self.closed
    }

    pub(crate) fn close(&mut self) {
        self.closed = true;
    }

    pub(crate) fn take_queued(&mut self) -> VecDeque<String> {
        let queued = std::mem::take(&mut self.queued);
        queued.into_iter().map(|waiting| waiting.line).collect()
    }

    pub(crate) fn take_held_events(&mut self) -> VecDeque<Event> {
        std::mem::take(&mut self.held_events)
    }

    // Holds an event that would replace or reorder the listing while the undo changes it or a request waits on it.
    // A write on a server patches the listing when it lands, so there only a waiting request that names rows holds one.
    pub(crate) fn hold_event(&mut self, event: Event, st: &Shown) -> Option<Event> {
        if !self.holding() {
            return Some(event);
        }
        let touched = match &event {
            Event::Contents(_) => st
                .contents
                .scope_path()
                .is_some_and(|path| self.touches_search(&flea::bytename::view(path))),
            Event::SearchDelta(_)
            | Event::SearchWalked
            | Event::SearchRefresh
            | Event::SearchHeld => st
                .search_session
                .as_ref()
                .is_some_and(|session| self.touches_search(&session.scope)),
            _ => return Some(event),
        };
        let waits = match self.running() {
            true => touched || self.waiting(),
            false => self.rows_waiting(),
        };
        if !waits {
            return Some(event);
        }
        let repeated = |held: &Event| same_search_event(held, &event);
        if !self.held_events.iter().any(repeated) {
            self.held_events.push_back(event);
        }
        None
    }

    // A waiting request that names rows means the listing in force now, so nothing may renumber it first.
    pub(crate) fn rows_waiting(&self) -> bool {
        self.any_waiting(Mark::NamesRows)
    }

    fn any_waiting(&self, mark: Mark) -> bool {
        self.queued.iter().any(|waiting| waiting.is(mark))
    }

    // What the undo out changes, and everything once another undo waits, since its paths are not known yet.
    fn ahead(&self) -> Ahead<'_> {
        let undoing = self.active.as_ref().map(|active| &active.scope);
        Ahead(
            undoing
                .into_iter()
                .chain(self.any_waiting(Mark::Undoes).then_some(&ANYWHERE))
                .collect(),
        )
    }

    fn touches_search(&self, root: &Path) -> bool {
        self.ahead().touches_search(root)
    }

    // Leaving now would drop the writes that wait, so the loop closes once they have run.
    fn quit_waits(&mut self) -> bool {
        self.closed |= self.waiting();
        self.closed
    }

    // Requests that depend on the undo's result wait until UndoDone. Once one waits, the rest wait behind it in
    // order, except what no waiting request can affect. A closed undo still takes lines: input ends at quit, so each one
    // seen here was accepted before it.
    pub(crate) fn defer_if_needed(&mut self, request: &Request, line: &str, st: &Shown) -> bool {
        if !self.running() {
            return false;
        }
        if rules::independent(request, line) {
            return false;
        }
        if matches!(request, Request::Quit) {
            return self.quit_waits();
        }
        if !self.rows_waiting() {
            self.drop_stale(request, st);
        }
        let passes = if rules::reads_listing(request) {
            !self.any_waiting(Mark::Renumbers)
        } else if matches!(request, Request::List { .. }) {
            // The folder's own watch reports what a waiting write changes in it, so browsing goes on.
            self.queued
                .iter()
                .all(|waiting| waiting.is(Mark::WritesByPath))
        } else {
            self.queued.is_empty()
        };
        let writes = rules::is_write(request, line);
        let defer = !passes || writes || self.ahead().reads(request, line, st);
        if defer {
            // Every line is asked again once the undo lands, so until then a write may touch anything.
            let scope = writes.then(Scope::default);
            self.queued.push_back(Waiting::new(request, line, scope));
        }
        defer
    }

    // A list that names a folder again keeps what was asked of that folder, as Gate::let_go_rows does, because a client
    // counts one answer for every sort and window it sends. The folder a request means is the one listed ahead of it.
    fn drop_stale(&mut self, request: &Request, st: &Shown) {
        let Some(stale) = rules::superseded_by(request) else {
            return;
        };
        let again = |folder: &Path| matches!(request, Request::List { path, .. } if *flea::bytename::text_path(path) == *folder);
        let mut same = again(&st.base);
        self.queued.retain(|waiting| {
            let queued = parse_request(&waiting.line);
            match &queued {
                Request::List { path, .. } => same = again(&flea::bytename::text_path(path)),
                Request::ListPaths { .. } | Request::Search { .. } => same = false,
                _ => {}
            }
            (same && rules::of_its_folder(&queued)) || !stale(&queued)
        });
    }

    pub(super) fn finish(&mut self, id: usize) {
        if self.active.as_ref().is_some_and(|active| active.id == id) {
            self.active = None;
            self.freed = true;
        }
    }

    #[cfg(test)]
    pub(crate) fn hold_next(
        &mut self,
    ) -> (std::sync::mpsc::Receiver<()>, std::sync::mpsc::Sender<()>) {
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        self.hold.push_back((entered_tx, release_rx));
        (entered_rx, release_tx)
    }

    #[cfg(test)]
    pub(crate) fn empty_scope_touches(&self, path: &Path) -> bool {
        Scope::default().touches(path)
    }

    #[cfg(test)]
    pub(crate) fn panic_next(&mut self) {
        self.panic_next = true;
    }
}
