//! The remote scan gate, on the stage's extracted owner.
use super::rowlimit::{RowLimit, RowPermit};
use super::scanner::{Scanner, Work};
use super::{Done, Job, Requested, Rows};
use crate::backend::events::Event;
use crate::backend::iomount::{internal_failure, not_responding, ListErr, ListOut, ReadCap};
use crate::backend::proto::{parse_request, Request};
use std::collections::VecDeque;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

// What became of the scan out (reading, answered with its Event::List, or let go for a newer list); worker and loop each try to leave READING and the first decides, so a let-go scan never also answers.
const READING: u8 = 0;
const ANSWERED: u8 = 1;
const LET_GO: u8 = 2;

pub struct Landing {
    ticket: u64,
    rows: Rows,
}

// What waits for a scan: the job, the requests behind it, and the watch bursts and unmounts seen before the new descriptor is known.
pub struct Gate {
    // The loop's channel: the scan answers on it and its worker hands a late watch descriptor back on it.
    answers: crate::backend::events::Sender<Event>,
    // At most two remote readers and one replaceable queued scan; the ordinary path keeps its reader.
    pub(super) scanner: Option<Scanner>,
    // The newest scan's fate, shared with its worker.
    fate: Arc<AtomicU8>,
    job: Option<Job>,
    // The sort or window out, by ticket, so the late answer of one let go names nothing.
    reading: Option<u64>,
    reading_paths: bool,
    reading_cap: Option<Arc<ReadCap>>,
    row_limit: RowLimit,
    tickets: u64,
    // Runs from the first quit that had to wait, across every read that follows it.
    quit: super::limit::QuitGrace,
    // A quit was accepted, here or behind an undo or a contents read, so a scan that starts later has the grace too.
    leaving: bool,
    deferred: VecDeque<String>,
    changes: Vec<i32>,
    unmounts: Vec<i32>,
    // A poll's change or a probe's figures for the folder being left, which wait like a burst and are judged against the folder that lands.
    held: Vec<Event>,
    // Descriptors a let-go scan handed back while another scan was out; inotify gives the same one for the same folder.
    late: Vec<i32>,
    closed: bool,
}

impl Gate {
    pub fn new(answers: crate::backend::events::Sender<Event>) -> Gate {
        Gate {
            answers,
            scanner: None,
            fate: Arc::new(AtomicU8::new(ANSWERED)),
            job: None,
            reading: None,
            reading_paths: false,
            reading_cap: None,
            row_limit: RowLimit::default(),
            tickets: 0,
            quit: super::limit::QuitGrace::default(),
            leaving: false,
            deferred: VecDeque::new(),
            changes: Vec::new(),
            unmounts: Vec::new(),
            held: Vec::new(),
            late: Vec::new(),
            closed: false,
        }
    }

    // True while a scan, a sort or a window is out, which is when a request cannot be answered against the rows it may replace.
    pub fn holds(&self) -> bool {
        self.job.is_some() || self.reading()
    }

    // True while a sort or a window is out over the listing still current.
    pub fn reading(&self) -> bool {
        self.reading.is_some()
    }

    // Fresh total-time cap for the next remote sort or window; pre-armed if quit already waits.
    pub fn read_cap(&mut self) -> Arc<ReadCap> {
        let cap = Arc::new(ReadCap::default());
        if self.leaving || self.closed { cap.arm(); }
        self.reading_cap = Some(Arc::clone(&cap));
        cap
    }

    // Reads a remote folder's rows on their own thread under a per-mount cap; answers once on failure too.
    pub fn read(
        &mut self,
        where_: &'static str,
        path: PathBuf,
        mount: PathBuf,
        picker: Option<usize>,
        work: impl FnOnce(RowPermit) -> Rows + Send + 'static,
    ) {
        self.read_lazy(where_, path, mount, picker, move || work);
    }

    // Skips building work (such as cloning a listing) when the mount is already at its reader limit.
    pub fn read_lazy<W>(
        &mut self,
        where_: &'static str,
        path: PathBuf,
        mount: PathBuf,
        picker: Option<usize>,
        build: impl FnOnce() -> W,
    ) where
        W: FnOnce(RowPermit) -> Rows + Send + 'static,
    {
        self.read_with(where_, path, mount, picker, build, |run| {
            std::thread::Builder::new().spawn(run).map(|_| ())
        });
    }

    fn read_with<W>(
        &mut self,
        where_: &'static str,
        path: PathBuf,
        mount: PathBuf,
        picker: Option<usize>,
        build: impl FnOnce() -> W,
        spawn: impl FnOnce(Box<dyn FnOnce() + Send>) -> std::io::Result<()>,
    ) where
        W: FnOnce(RowPermit) -> Rows + Send + 'static,
    {
        self.reading_paths = where_ == "listpaths";
        self.tickets += 1;
        let ticket = self.tickets;
        let Some(permit) = self.row_limit.try_acquire(mount.clone()) else {
            return self.queue_failed(ticket, not_responding(where_, &path, &mount), picker);
        };
        let (answers, failed_path, work) = (self.answers.clone(), path.clone(), build());
        let run: Box<dyn FnOnce() + Send> = Box::new(move || {
            let rows = catch_unwind(AssertUnwindSafe(move || work(permit))).unwrap_or_else(|_| {
                Rows::Failed {
                    error: internal_failure(where_, &path),
                    picker,
                }
            });
            let _ = answers.send(Event::Rows(Box::new(Landing { ticket, rows })));
        });
        match spawn(run) {
            Ok(()) => self.reading = Some(ticket),
            Err(_) => self.queue_failed(ticket, internal_failure(where_, &failed_path), picker),
        }
    }

    fn queue_failed(&mut self, ticket: u64, error: crate::error::FleaError, picker: Option<usize>) {
        let rows = Rows::Failed { error, picker };
        if self
            .answers
            .send(Event::Rows(Box::new(Landing { ticket, rows })))
            .is_ok()
        {
            self.reading = Some(ticket);
        } else {
            self.clear_read();
        }
    }

    // A Recents window shares the root's base, but listing the root leaves Recents.
    pub(crate) fn mark_paths_window(&mut self) {
        self.reading_paths = self.reading();
    }

    fn clear_read(&mut self) {
        self.reading = None;
        self.reading_paths = false;
        self.reading_cap = None;
    }

    #[cfg(test)]
    pub(crate) fn row_active(&self, mount: &Path) -> usize {
        self.row_limit.active(mount)
    }

    #[cfg(test)]
    pub(crate) fn acquire_row_permit(&self, mount: PathBuf) -> Option<RowPermit> {
        self.row_limit.try_acquire(mount)
    }

    // The rows the gate still waits for; None for a read already let go.
    pub fn landed(&mut self, landing: Landing) -> Option<Rows> {
        (self.reading == Some(landing.ticket)).then(|| {
            self.clear_read();
            landing.rows
        })
    }

    // Another folder's list ends the sort or window out and the ones behind it. Within the folder each keeps its turn,
    // because a client counts one answer for every sort and window it sends.
    pub fn let_go_rows(&mut self, requested: &Requested, base: &Path) -> bool {
        if !self.reading()
            || self.quit.armed()
            || (!self.reading_paths && *flea::bytename::text_path(&requested.path) == *base)
            || self.deferred.iter().any(|line| crate::backend::rowguard::unnumbered(line))
        {
            return false;
        }
        self.clear_read();
        self.deferred.retain(|line| {
            !matches!(
                parse_request(line),
                Request::Sort { .. } | Request::Window { .. } | Request::SearchQuery { .. }
            )
        });
        true
    }

    // The loop's channel, so an inline scan names the same answer path its worker would.
    pub fn answers(&self) -> crate::backend::events::Sender<Event> {
        self.answers.clone()
    }

    pub fn begin(&mut self, job: Job) {
        self.job = Some(job);
        if self.leaving { self.arm_quit(); }
    }

    // Another folder or an explicit Reload supersedes the read out; ordinary same-folder lists keep their order.
    pub fn let_go(&mut self, requested: &Requested) -> bool {
        let plain = !self.quit.armed()
            && self.job.as_ref().is_some_and(|job| {
                job.session.is_none() && (job.path != requested.path || requested.reload)
            });
        if !plain
            || self
                .fate
                .compare_exchange(READING, LET_GO, Ordering::SeqCst, Ordering::SeqCst)
                .is_err()
        {
            return false;
        }
        self.job = None;
        if let Some(scanner) = &self.scanner {
            scanner.abandon();
        }
        true
    }

    // Nothing asked after a waiting quit runs. A quit that waits elsewhere came after this line, so it stops nothing.
    pub fn can_bypass(&self, line: &str) -> bool {
        !(self.quit.armed() && self.deferred.iter().any(|queued| super::limit::is_quit(queued)))
            && super::limit::independent(line, &self.deferred)
    }

    pub fn leave(&mut self) { self.leaving = true; }

    // Lets quit wait up to QUIT_WAIT for the reads ahead of it before giving them up.
    pub fn arm_quit(&mut self) {
        self.leaving = true;
        if let Some(cap) = &self.reading_cap { cap.arm(); }
        self.quit.arm(&self.answers);
    }

    // True while a write asked before quit waits for a sort or a window, whose own limit ends the read. The grace starts
    // again, so a folder scan that follows, which has no such limit, still ends within one.
    pub fn quit_lets_write_land(&mut self) -> bool {
        let lands = self.reading() && super::limit::write_waits(&self.deferred);
        if lands {
            self.quit = super::limit::QuitGrace::default();
            self.arm_quit();
        }
        lands
    }

    // Gives up the scan, sort or window out after quit waited out its grace.
    pub fn abandon(&mut self) {
        self.quit = super::limit::QuitGrace::default();
        if self
            .fate
            .compare_exchange(READING, LET_GO, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
            && let Some(scanner) = &self.scanner
        {
            scanner.abandon();
        }
        self.job = None;
        self.clear_read();
        self.deferred.clear();
        self.held.clear();
        self.changes.clear();
        self.unmounts.clear();
    }

    // Runs the scan on the kept thread; it answers exactly once, a panic included, or the gate would hold for good.
    pub(super) fn scan(
        &mut self,
        path: String,
        mount: PathBuf,
        work: impl FnOnce(crate::backend::events::Sender<Event>) -> Result<ListOut, ListErr>
            + Send
            + 'static,
    ) {
        let (answers, loop_tx) = (self.answers.clone(), self.answers.clone());
        let fate = Arc::new(AtomicU8::new(READING));
        self.fate = Arc::clone(&fate);
        let failed_path = path.clone();
        let failure = |path: &str| ListErr {
            error: internal_failure("scan", &flea::bytename::view(path)),
            mode: 0,
            watch_wd: -1,
        };
        let run: Work = Box::new(move || {
            // A queued scan replaced before it started never touches the old device.
            if fate.load(Ordering::SeqCst) == LET_GO {
                return;
            }
            let result = catch_unwind(AssertUnwindSafe(|| work(loop_tx))).unwrap_or_else(|_| Err(failure(&path)));
            if fate
                .compare_exchange(READING, ANSWERED, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
            {
                let _ = answers.send(Event::List(Done { result }));
                return;
            }
            if let Ok(listed) = &result {
                for &wd in &listed.listing.outline_watches {
                    let _ = answers.send(Event::AbandonWatch(wd));
                }
            }
            // Let go for a newer list: nothing is answered, and the watch this scan armed goes back to the loop.
            let wd = match &result {
                Ok(listed) => listed.watch_wd,
                Err(failed) => failed.watch_wd,
            };
            if wd >= 0 {
                let _ = answers.send(Event::AbandonWatch(wd));
            }
        });
        if !self.scanner.get_or_insert_with(Scanner::default).send(mount, run) {
            self.fate.store(ANSWERED, Ordering::SeqCst);
            let result = Err(failure(&failed_path));
            let _ = self.answers.send(Event::List(Done { result }));
        }
    }

    pub fn take(&mut self) -> Option<Job> { self.job.take() }
    pub fn defer(&mut self, line: String) { self.deferred.push_back(line); }
    pub fn prepend(&mut self, mut lines: VecDeque<String>) {
        lines.append(&mut self.deferred);
        self.deferred = lines;
    }
    pub fn next(&mut self) -> Option<String> { self.deferred.pop_front() }
    pub fn note_change(&mut self, wd: i32) { self.changes.push(wd); }
    pub fn take_changes(&mut self) -> Vec<i32> { std::mem::take(&mut self.changes) }
    // An unmount waits like a change does, but is replayed one by one, in the order it arrived.
    pub fn note_unmount(&mut self, wd: i32) { self.unmounts.push(wd); }
    pub fn take_unmounts(&mut self) -> Vec<i32> { std::mem::take(&mut self.unmounts) }

    pub fn hold(&mut self, event: Event) {
        // A walk reports many times and one landing reads them all.
        let walked = |event: &Event| matches!(event, Event::SearchWalked);
        if walked(&event) && self.held.iter().any(walked) {
            return;
        }
        self.held.push(event);
    }

    pub fn take_held(&mut self) -> Vec<Event> {
        let (wait, go) = super::limit::split_held(&self.deferred, std::mem::take(&mut self.held));
        self.held = wait;
        go
    }

    // A late descriptor comes back at once with the ones that waited, or waits while a scan is out that may have armed the same one.
    pub fn park_late(&mut self, wd: i32) -> Vec<i32> {
        self.late.push(wd);
        self.release_late()
    }

    // The descriptors that waited, once no scan is out.
    pub fn release_late(&mut self) -> Vec<i32> {
        if self.holds() {
            Vec::new()
        } else {
            std::mem::take(&mut self.late)
        }
    }

    pub fn close(&mut self) {
        self.closed = true;
        if let Some(cap) = &self.reading_cap { cap.arm(); }
    }
    pub fn closed(&self) -> bool { self.closed }
    // Nothing outstanding and nothing queued: the point at which a closed stdin can leave.
    pub fn idle(&self) -> bool { !self.holds() && self.deferred.is_empty() }
}

#[cfg(test)]
#[path = "listgate_tests.rs"]
mod tests;
