// Tracks which folders an active undo touches and queues requests that must see its result.
use crate::backend::events::Event;
use crate::backend::proto::{parse_request, Request};
use crate::backend::state::State as Shown;
use crate::backend::undo::Step;
use crate::json::field_str;
use std::collections::{BTreeSet, VecDeque};
use std::path::{Path, PathBuf};

#[path = "undorules.rs"]
mod rules;
pub(crate) use rules::{names_rows, writes_by_path};

const MAX_SCOPE_ITEMS: usize = 256;

#[derive(Default)]
pub(super) struct Scope {
    parents: BTreeSet<PathBuf>,
    items: Vec<PathBuf>,
}

impl Scope {
    fn record(&mut self, path: &Path) {
        if let Some(parent) = path.parent() {
            self.parents.insert(parent.to_path_buf());
        }
        if self.items.len() < MAX_SCOPE_ITEMS && !self.items.iter().any(|p| p == path) {
            self.items.push(path.to_path_buf());
        }
    }

    fn record_dir(&mut self, dir: &Path) {
        self.parents.insert(dir.to_path_buf());
        if self.items.len() < MAX_SCOPE_ITEMS && !self.items.iter().any(|p| p == dir) {
            self.items.push(dir.to_path_buf());
        }
    }

    pub(super) fn of_steps(steps: &[Step]) -> Scope {
        let mut scope = Scope::default();
        for step in steps {
            match step {
                Step::Moved { from, to, .. } => {
                    scope.record(from);
                    scope.record(to);
                }
                Step::Copied { to, .. } if crate::backend::undo::list::is_list(step) => {
                    scope.record_dir(to);
                }
                Step::Copied { to, .. } => scope.record(to),
                Step::MadeDir { path, .. }
                | Step::MadeFile { path, .. }
                | Step::Created { path, .. }
                | Step::RemovedEmptyDir { path, .. }
                | Step::Linked { path, .. }
                | Step::Mode { path, .. }
                | Step::Tags { path, .. } => scope.record(path),
                Step::Trashed(entry) => scope.record(&entry.original),
                Step::Barrier => {}
            }
        }
        scope
    }

    fn is_empty(&self) -> bool {
        self.parents.is_empty() && self.items.is_empty()
    }

    // An empty/unknown scope fails closed so reads never race an undo whose paths are unknown.
    pub(super) fn touches(&self, path: &Path) -> bool {
        self.is_empty()
            || self.parents.contains(path)
            || self
                .items
                .iter()
                .any(|item| path == item || path.starts_with(item))
            // Past the cap the items are incomplete, so anything below a touched folder counts.
            || (self.items.len() >= MAX_SCOPE_ITEMS
                && path.ancestors().any(|above| self.parents.contains(above)))
    }

    fn overlaps_tree(&self, root: &Path) -> bool {
        self.is_empty()
            || self
                .parents
                .iter()
                .any(|p| p.starts_with(root) || root.starts_with(p))
            || self
                .items
                .iter()
                .any(|p| p.starts_with(root) || root.starts_with(p))
    }
}

pub(super) struct Active {
    pub(super) id: usize,
    pub(super) scope: Scope,
}

#[derive(Default)]
pub(crate) struct State {
    pub(super) active: Option<Active>,
    queued: VecDeque<String>,
    held_events: VecDeque<Event>,
    closed: bool,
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

    pub(crate) fn closed(&self) -> bool {
        self.closed
    }

    pub(crate) fn close(&mut self) {
        self.closed = true;
    }

    pub(crate) fn take_queued(&mut self) -> VecDeque<String> {
        std::mem::take(&mut self.queued)
    }

    pub(crate) fn take_held_events(&mut self) -> VecDeque<Event> {
        std::mem::take(&mut self.held_events)
    }

    // Holds an event that would replace or reorder the listing while the undo changes it or a request waits on it.
    pub(crate) fn hold_event(&mut self, event: Event, st: &Shown) -> Option<Event> {
        if !self.running() {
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
        if self.queued.is_empty() && !touched {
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
        self.running() && self.queued.iter().any(|queued| rules::names_rows(queued))
    }

    fn has_queued_undo(&self) -> bool {
        self.queued.iter().any(|line| {
            matches!(field_str(line, "c").as_deref(), Some("undo"))
                || (field_str(line, "c").as_deref() == Some("jobs")
                    && field_str(line, "op").as_deref() == Some("undo"))
        })
    }

    fn touches_path_buf(&self, path: &Path) -> bool {
        self.has_queued_undo()
            || self
                .active
                .as_ref()
                .is_some_and(|active| active.scope.touches(path))
    }

    fn touches_path(&self, raw: &str) -> bool {
        let path = flea::bytename::view(raw);
        self.touches_path_buf(&path)
    }

    // A list also draws every folder open in place under it, whatever the request itself names.
    fn touches_list(&self, raw: &str, st: &Shown) -> bool {
        let base = flea::bytename::view(raw);
        self.touches_path_buf(&base)
            || (!st.outline.disabled
                && st
                    .outline
                    .open
                    .iter()
                    .any(|child| child.starts_with(&base) && self.touches_path_buf(child)))
    }

    fn touches_search(&self, root: &Path) -> bool {
        self.has_queued_undo()
            || self
                .active
                .as_ref()
                .is_some_and(|active| active.scope.overlaps_tree(root))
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
            // Leaving now would drop the writes that wait, so the loop closes once they have run.
            self.closed |= !self.queued.is_empty();
            return self.closed;
        }
        if !self.rows_waiting() {
            self.drop_stale(request, st);
        }
        let mut waiting = self.queued.iter();
        let passes = if rules::reads_listing(request) {
            !waiting.any(|queued| rules::renumbers(queued))
        } else if matches!(request, Request::List { .. }) {
            // The folder's own watch reports what a waiting write changes in it, so browsing goes on.
            waiting.all(|queued| rules::writes_by_path(queued))
        } else {
            self.queued.is_empty()
        };
        let defer = !passes || self.needs_undo(request, line, st);
        if defer {
            self.queued.push_back(line.to_string());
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
        self.queued.retain(|line| {
            let queued = parse_request(line);
            match &queued {
                Request::List { path, .. } => same = again(&flea::bytename::text_path(path)),
                Request::ListPaths { .. } | Request::Search { .. } => same = false,
                _ => {}
            }
            (same && rules::of_its_folder(&queued)) || !stale(&queued)
        });
    }

    fn needs_undo(&self, request: &Request, line: &str, st: &Shown) -> bool {
        rules::is_write(request, line)
            || match request {
                Request::List { path, .. } => self.touches_list(path, st),
                Request::SearchQuery { .. } => st
                    .search_session
                    .as_ref()
                    .is_some_and(|session| self.touches_search(&session.scope)),
                Request::SearchOpen { path, folder, .. } => {
                    self.touches_search(&flea::bytename::view(path))
                        || (!folder.is_empty() && self.touches_path(folder))
                }
                Request::Search { path, .. } => self.touches_search(&flea::bytename::view(path)),
                Request::SearchContents { .. } => field_str(line, "path")
                    .filter(|p| !p.is_empty())
                    .is_some_and(|p| self.touches_search(&flea::bytename::view(&p))),
                Request::ListPaths { paths, .. } => paths.iter().any(|p| self.touches_path(p)),
                Request::Locate { path } | Request::Peek { path, .. } => self.touches_path(path),
                Request::Outline {
                    undo: false,
                    settle,
                    ..
                } => settle.is_empty() && self.touches_path_buf(&st.base),
                _ => false,
            }
    }

    pub(super) fn finish(&mut self, id: usize) {
        if self.active.as_ref().is_some_and(|active| active.id == id) {
            self.active = None;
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
