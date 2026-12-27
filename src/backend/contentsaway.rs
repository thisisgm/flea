//! Off-loop remote reads for contents search results, matching listgate's pattern.
use crate::backend::events::{Event, Sender};
use crate::backend::listing::Listing;
use crate::backend::meta::{CachedRow, Meta};
use crate::backend::mountinfo::MountTable;
use crate::backend::proto::{parse_request, Request};
use crate::error::FleaError;
use flea::ui_logic_file_search::ContentsMatch;
use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;

// What a remote contents window, sort or first-window read brings back from its worker.
pub(crate) struct DoneRemote {
    pub(super) ask: crate::backend::contents::Ask,
    pub(super) refresh: bool,
    pub(super) window: (usize, usize),
    pub(super) snapshot: crate::backend::contents::Snapshot,
    pub(super) listing: Listing,
    pub(super) partial_reason: Option<&'static str>,
    pub(super) read: Result<(Vec<Meta>, f64), FleaError>,
    pub(super) root_check: Result<Option<PathBuf>, String>,
}

pub(crate) enum Work {
    Window {
        start: usize,
        count: usize,
        read: Result<(Vec<Meta>, f64), FleaError>,
    },
    Sort(Box<super::order::Remote>),
    Done(Box<DoneRemote>),
    Discard,
}

pub(super) fn filter_snapshot(
    ask: &crate::backend::contents::Ask,
    snapshot: &mut crate::backend::contents::Snapshot,
    mime: &crate::backend::mime::Db,
) -> (Listing, Option<&'static str>) {
    let mut listing = Listing::new();
    let mut partial_reason = snapshot.partial.then_some("unreadable");
    let rule_hidden = std::mem::take(&mut snapshot.rule_hidden);
    snapshot.matches.retain_mut(|hit| {
        let name = flea::ui_logic_file_search::base(&hit.path);
        if ask
            .picker_filter
            .as_ref()
            .is_some_and(|filter| !filter.keeps(&flea::bytename::display(name), false, mime))
        {
            return false;
        }
        let Some(row) = listing.push_search_entry(&hit.path, false, rule_hidden.contains(&hit.row))
        else {
            partial_reason.get_or_insert(if hit.path.len() > usize::from(u16::MAX) {
                "path-length"
            } else {
                "capacity"
            });
            return false;
        };
        hit.row = row;
        true
    });
    (listing, partial_reason)
}

pub struct Landing {
    ticket: u64,
    work: Work,
}

#[derive(Default)]
pub(crate) struct Gate {
    reading: Option<u64>,
    tickets: u64,
    deferred: VecDeque<String>,
    held: Vec<Event>,
    closed: bool,
}

impl Gate {
    pub(crate) fn reading(&self) -> bool {
        self.reading.is_some()
    }

    pub(crate) fn closed(&self) -> bool {
        self.closed
    }

    pub(crate) fn close(&mut self) {
        self.closed = true;
    }

    pub(crate) fn idle(&self) -> bool {
        !self.reading() && self.deferred.is_empty()
    }

    pub(crate) fn clear_read(&mut self) {
        self.reading = None;
    }

    // Runs a bounded remote contents read on its own thread; a stale ticket is dropped on return.
    pub(crate) fn read(
        &mut self,
        tx: &Sender<Event>,
        work: impl FnOnce() -> Work + Send + 'static,
    ) {
        self.tickets += 1;
        let (ticket, answers) = (self.tickets, tx.clone());
        self.reading = Some(ticket);
        std::thread::spawn(move || {
            let work = work();
            let _ = answers.send(Event::ContentsRows(Box::new(Landing { ticket, work })));
        });
    }

    pub(crate) fn landed(&mut self, landing: Landing) -> Option<Work> {
        (self.reading == Some(landing.ticket)).then(|| {
            self.reading = None;
            landing.work
        })
    }

    pub(crate) fn defer(&mut self, line: String) {
        self.deferred.push_back(line);
    }

    pub(crate) fn prepend(&mut self, mut lines: VecDeque<String>) {
        lines.append(&mut self.deferred);
        self.deferred = lines;
    }

    pub(crate) fn take_deferred(&mut self) -> VecDeque<String> {
        std::mem::take(&mut self.deferred)
    }

    pub(crate) fn hold(&mut self, event: Event) {
        // A walk reports many times and one landing reads them all.
        let walked = |ev: &Event| matches!(ev, Event::SearchWalked);
        if walked(&event) && self.held.iter().any(walked) {
            return;
        }
        self.held.push(event);
    }

    // Matches and walks stay held while a request that waits names rows, since they would give those rows new numbers.
    pub(crate) fn take_held(&mut self) -> Vec<Event> {
        let rows_wait = self
            .deferred
            .iter()
            .any(|line| crate::backend::opsdispatch::undowork::names_rows(line));
        let (wait, go) = std::mem::take(&mut self.held)
            .into_iter()
            .partition(|event| rows_wait && crate::backend::listwork::renumbers(event));
        self.held = wait;
        go
    }

    // Leaving the held contents listing drops the in-flight read and queued scrolls/sorts behind it. Only a waiting
    // action on unnumbered rows keeps it, so a thumb or thumbcancel never makes a local folder wait for the server.
    pub(crate) fn let_go(&mut self, line: &str) -> bool {
        if !self.reading()
            || !matches!(
                parse_request(line),
                Request::List { .. }
                    | Request::ListPaths { .. }
                    | Request::Search { .. }
                    | Request::SearchOpen { .. }
            )
            || self.deferred.iter().any(|waiting| crate::backend::rowguard::unnumbered(waiting))
        {
            return false;
        }
        self.reading = None;
        self.deferred.retain(|waiting| {
            !matches!(
                parse_request(waiting),
                Request::Sort { .. } | Request::Window { .. } | Request::SearchQuery { .. }
            )
        });
        true
    }
}

fn zero_cached_row() -> CachedRow {
    CachedRow {
        size: 0,
        mtime: 0,
        mode: 0,
        target: String::new(),
        is_symlink: false,
        base_dev: 0,
    }
}

// The rows of a local folder, whose hits can still be on a server mounted below it.
pub(in crate::backend) fn stat_local_window(
    base: &Path,
    listing: &Listing,
    matches: &[ContentsMatch],
    start: usize,
    count: usize,
) -> (Vec<Meta>, f64) {
    let (mut metas, ms) = crate::backend::meta::stat_range(base, listing, start, count);
    for (offset, meta) in metas.iter_mut().enumerate() {
        if !matches[start + offset].operable {
            *meta = Meta::default();
        }
    }
    (metas, ms)
}

pub(super) fn prepare_remote_window(
    base: PathBuf,
    table: Arc<MountTable>,
    listing: &Listing,
    matches: &[ContentsMatch],
    range: (usize, usize),
    #[cfg(test)] stage: Stage,
) -> Option<impl FnOnce() -> Result<(Vec<Meta>, f64), FleaError> + Send + 'static> {
    let (start, count) = range;
    let mut rows = crate::backend::meta::window_rows(listing, start, count);
    if rows.is_empty() {
        return None;
    }
    for (offset, row) in rows.iter_mut().enumerate() {
        if !matches[start + offset].operable {
            row.cached = Some(zero_cached_row());
        }
    }
    Some(move || {
        stat_remote(
            base,
            &table,
            rows,
            #[cfg(test)]
            stage,
        )
    })
}

// One window's rows on their mount's worker, failed only after CALL_DEADLINE without an answer.
fn stat_remote(
    base: PathBuf,
    table: &MountTable,
    rows: Vec<crate::backend::meta::WindowRow>,
    #[cfg(test)] stage: Stage,
) -> Result<(Vec<Meta>, f64), FleaError> {
    let key = base.clone();
    crate::backend::iomount::call_paced_in(
        &key,
        table,
        "window",
        crate::backend::iomount::CALL_DEADLINE,
        move |pace| {
            #[cfg(test)]
            held(&base.to_string_lossy(), stage);
            crate::backend::meta::stat_window_rows_paced(&base, &rows, false, pace)
        },
    )
}

pub(super) fn stat_remote_sorted_first(
    base: PathBuf,
    table: Arc<MountTable>,
    listing: &Listing,
    non_operable: &HashSet<u32>,
    count: usize,
) -> Result<(Vec<Meta>, f64), FleaError> {
    let mut rows = crate::backend::meta::window_rows(listing, 0, count);
    if rows.is_empty() {
        return Ok((Vec::new(), 0.0));
    }
    for (offset, row) in rows.iter_mut().enumerate() {
        if non_operable.contains(&listing.spans[offset].off) {
            row.cached = Some(zero_cached_row());
        }
    }
    stat_remote(
        base,
        &table,
        rows,
        #[cfg(test)]
        Stage::Window,
    )
}

pub(super) fn mountinfo_failure(where_: &str, base: &Path, err: std::io::Error) -> FleaError {
    FleaError {
        where_: where_.into(),
        path: base.to_string_lossy().into_owned(),
        msg: format!("/proc/self/mountinfo: {err}"),
    }
}

#[cfg(test)]
pub(crate) fn test_stat_remote_window(
    base: PathBuf,
    table: Arc<MountTable>,
    listing: &Listing,
    matches: &[ContentsMatch],
    start: usize,
    count: usize,
) -> Result<(Vec<Meta>, f64), FleaError> {
    match prepare_remote_window(base, table, listing, matches, (start, count), Stage::Window) {
        Some(work) => work(),
        None => Ok((Vec::new(), 0.0)),
    }
}

#[cfg(test)]
pub(crate) use test_hold::{held, hold, Hold, Stage};

#[cfg(test)]
mod test_hold {
    use std::collections::HashMap;
    use std::sync::mpsc::{channel, Receiver, Sender};
    use std::sync::{Arc, LazyLock, Mutex};
    use std::time::Duration;

    const BOUND: Duration = Duration::from_secs(5);

    #[derive(Clone, Copy, PartialEq, Eq, Hash)]
    pub(crate) enum Stage {
        Window,
        Sort,
        Done,
    }

    struct Slot {
        entered: Sender<()>,
        release: Mutex<Receiver<()>>,
    }

    type Table = Mutex<HashMap<(String, Stage), Arc<Slot>>>;

    fn table() -> &'static Table {
        static HOLDS: LazyLock<Table> = LazyLock::new(|| Mutex::new(HashMap::new()));
        &HOLDS
    }

    pub(crate) struct Hold {
        key: (String, Stage),
        pub(crate) entered: Receiver<()>,
        release: Sender<()>,
    }

    pub(crate) fn hold(path: &str, stage: Stage) -> Hold {
        let (entered_tx, entered) = channel();
        let (release, release_rx) = channel();
        let slot = Arc::new(Slot {
            entered: entered_tx,
            release: Mutex::new(release_rx),
        });
        let key = (path.to_string(), stage);
        table()
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(key.clone(), slot);
        Hold {
            key,
            entered,
            release,
        }
    }

    impl Hold {
        pub(crate) fn release(&self) {
            let _ = self.release.send(());
        }
    }

    impl Drop for Hold {
        fn drop(&mut self) {
            table()
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .remove(&self.key);
        }
    }

    pub(crate) fn held(path: &str, stage: Stage) {
        let slot = table()
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(&(path.to_string(), stage))
            .cloned();
        if let Some(slot) = slot {
            let _ = slot.entered.send(());
            let _ = slot
                .release
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .recv_timeout(BOUND);
        }
    }
}
