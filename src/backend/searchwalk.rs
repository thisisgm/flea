// The session walk: bounded parallel threads over a shared queue locally, one bounded worker per directory remotely.
use super::searchindex::{index_bytes, is_hidden, Index, WALK_THREADS};
use super::searchreq::Cancelled;
use super::searchsession::Session;
use super::searchwalkread::Class;
#[cfg(test)]
use super::searchsession::Counters;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Instant;

#[path = "searchwalk_probes.rs"]
mod probes;
#[path = "searchwalk_progress.rs"]
mod progress;
#[path = "searchwalk_queue.rs"]
mod queue;
pub(crate) use probes::WalkProbes;
use queue::next_dir;

#[cfg(test)]
pub(crate) fn walk(
    root: &Path,
    hidden: bool,
    remote: bool,
    body: &str,
    probes: &WalkProbes,
) -> (Index, usize) {
    let out = Mutex::new(Index::new());
    let dirs = fill(&out, root, hidden, remote, body, probes);
    (out.into_inner().unwrap_or_else(|poisoned| poisoned.into_inner()), dirs)
}

// Fills a shared index, so a background walk publishes while queries score the partial one.
pub(crate) fn fill(
    out: &Mutex<Index>,
    root: &Path,
    hidden: bool,
    mut remote: bool,
    body: &str,
    probes: &WalkProbes,
) -> usize {
    let reader = super::searchwalkread::Reader::new(body);
    let mut refreshed = None;
    let (mut pending, roots_opened) = if reader.is_autofs(root) {
        let children = open_directory(out, root, root, None, hidden, !remote, &reader, probes, || {
            // Publish the new mount before any answer can see rows from it.
            let body = probes.refresh_mountinfo();
            if !body.is_empty() {
                *probes.refreshed_body.lock().unwrap() = Some(body.clone());
                refreshed = Some(body);
            }
        });
        let opened = usize::from(children.is_some());
        (children.unwrap_or_default(), opened)
    } else {
        (vec![(root.to_path_buf(), None)], 0)
    };
    let reader = if let Some(body) = refreshed.as_deref() {
        let reader = reader.with_refreshed_mounts(body);
        let class = reader.class(root, None);
        remote |= class.is_some();
        for (_, parent) in &mut pending {
            *parent = Some(class.clone());
        }
        reader
    } else {
        reader
    };
    let dirs = roots_opened + if pending.is_empty() {
        0
    } else if remote {
        walk_remote(out, root, hidden, &reader, probes, pending)
    } else {
        walk_local(out, root, hidden, &reader, probes, pending)
    };
    let mut index = out.lock().unwrap();
    if probes.cancel.load(Ordering::Relaxed) { index.mark_partial("cancelled"); }
    index.finish();
    dirs
}

// Local scopes walk with bounded worker threads over a shared directory queue.
fn walk_local(out: &Mutex<Index>, root: &Path, hidden: bool, reader: &super::searchwalkread::Reader<'_>, probes: &WalkProbes, pending: Vec<Queued>) -> usize {
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1).clamp(1, WALK_THREADS);
    // The queue beside how many threads hold a popped directory; a thread ends only when both are empty.
    let work = Mutex::new((VecDeque::from(pending), 0));
    let ready = Condvar::new();
    let dirs = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                while let Some((dir, parent)) = next_dir(&work, &ready, &probes.cancel) {
                    let subdirs = open_directory(out, root, &dir, parent.as_ref(), hidden, true, reader, probes, || {});
                    if subdirs.is_some() {
                        dirs.fetch_add(1, Ordering::Relaxed);
                    }
                    let mut state = work.lock().unwrap();
                    state.0.extend(subdirs.unwrap_or_default());
                    state.1 -= 1;
                    drop(state);
                    ready.notify_all();
                }
            });
        }
    });
    // No reorder after the walk: a query may already hold row ids, and ranking is total on its own.
    dirs.load(Ordering::Relaxed)
}

// A queued directory and its parent's mount class; the scope has none, so it is classified in full.
type Queued = (PathBuf, Option<Class>);

// Opens one directory, pushes its rows, and returns its subdirectories; None once the walk is cancelled.
#[allow(clippy::too_many_arguments)]
fn open_directory(out: &Mutex<Index>, root: &Path, dir: &Path, parent: Option<&Class>, hidden: bool, local_walk: bool, reader: &super::searchwalkread::Reader<'_>, probes: &WalkProbes, before_push: impl FnOnce()) -> Option<Vec<Queued>> {
    // A close cancels the walk at once: no directory opens after close.
    if probes.cancel.load(Ordering::Relaxed) || (dir != root && reader.skip_mount(dir)) {
        return None;
    }
    let rel = rel_of(root, dir);
    let class = reader.class(dir, parent);
    let remote = class.is_some();
    let watch = if local_walk && !remote { probes.watch.lock().unwrap().clone() } else { None };
    let watch_rel = rel.clone();
    let opened = probes.opened.fetch_add(1, Ordering::Relaxed) + 1;
    #[cfg(not(test))]
    let _ = opened;
    #[cfg(test)]
    let (hold, held_dir) = (Arc::clone(&probes.hold), dir.to_path_buf());
    let arm = move || {
        let failed = watch.is_some_and(|watch| !watch.arm(&watch_rel));
        #[cfg(test)]
        super::searchwalkhold::hold_walk_if_due(&hold, opened, &held_dir, false);
        failed
    };
    let read = match reader.read_classed(dir, class.clone(), dir == root, !local_walk, probes, arm) {
        Ok(read) if read.skipped => return None,
        Ok(read) => read,
        Err(error) if dir != root && !remote && matches!(error.raw_os_error(), Some(2 | 20 | 40)) => return None,
        Err(_) => {
            out.lock().unwrap().mark_partial("unreadable");
            return None;
        }
    };
    let mut rows = Vec::new();
    let mut subdirs = Vec::new();
    let partial = read.partial;
    for (name, is_dir) in read.entries {
        // A dot-prefixed name is dropped before it is counted, matching scan.rs's own hidden rule.
        if !hidden && is_hidden(&name) {
            continue;
        }
        // A symlink reports its own type, so a link to a directory is never descended.
        if is_dir {
            subdirs.push((dir.join(&name), Some(class.clone())));
        }
        rows.push((name, is_dir));
    }
    #[cfg(test)]
    super::searchwalkhold::hold_walk_if_due(&probes.hold, probes.opened.load(Ordering::Relaxed), dir, true);
    before_push();
    // Rows land before their subdirectories queue, so a directory's rows always precede its children's.
    let mut index = out.lock().unwrap();
    // A cancel stored before this lock was taken is seen here, so a patch taken after the cancel is never pushed over; see src/backend/searchpatch.rs.
    if probes.cancel.load(Ordering::Relaxed) {
        return None;
    }
    if let Some(reason) = partial { index.mark_partial(reason); }
    if read.watch_failed { index.mark_partial("watch_failed"); }
    let pushed = index.push_directory(rel.as_os_str(), &rows);
    probes.indexed.store(index.len(), Ordering::Relaxed);
    pushed.then_some(subdirs)
}

// A remote scope keeps today's single bounded worker, so one dead server costs one deadline, never the walk.
fn walk_remote(out: &Mutex<Index>, root: &Path, hidden: bool, reader: &super::searchwalkread::Reader<'_>, probes: &WalkProbes, mut pending: Vec<Queued>) -> usize {
    let mut dirs = 0;
    while let Some((dir, parent)) = pending.pop() {
        // A close cancels the walk at once: no directory opens after close.
        if probes.cancel.load(Ordering::Relaxed) {
            break;
        }
        if let Some(subdirs) = open_directory(out, root, &dir, parent.as_ref(), hidden, false, reader, probes, || {}) {
            pending.extend(subdirs);
            dirs += 1;
        }
    }
    dirs
}

// The path relative to the scope; the empty path is the scope itself.
fn rel_of(root: &Path, dir: &Path) -> PathBuf {
    dir.strip_prefix(root).map(Path::to_path_buf).unwrap_or_default()
}

// The walk-thread lifecycle of a session: spawn, landing poll, stop and close; the query side is searchsession.rs.
impl Session {
    pub(crate) fn open_async_inner(
        scope: &str,
        folder: &str,
        hidden: bool,
        walked: crate::backend::events::Sender<crate::backend::events::Event>,
        probes: Arc<WalkProbes>,
    ) -> Session {
        #[cfg(test)]
        let body = probes.body.lock().unwrap().take().unwrap_or_else(crate::backend::mountinfo::read_body);
        #[cfg(not(test))]
        let body = crate::backend::mountinfo::read_body();
        let scope_buf = flea::bytename::exact(scope);
        let remote = crate::backend::iomount::is_remote(&scope_buf, &body);
        // The root's figures go through the bound, so a dead server answers 0 and read-only instead of hanging the loop.
        let root = scope_buf.clone();
        let (dev, writable) = crate::backend::iomount::call(&scope_buf, &body, "search", move || {
            (crate::backend::fsinfo::dev_of(&root), crate::backend::ops::dir_writable(&root))
        }).unwrap_or((0, false));
        let index = Arc::new(Mutex::new(Index::new()));
        let walk_done = Arc::new(AtomicBool::new(false));
        let thread_index = Arc::clone(&index);
        let thread_probes = Arc::clone(&probes);
        let thread_done = Arc::clone(&walk_done);
        let thread_scope = scope_buf.clone();
        let thread_body = body.clone();
        let opened_at = Instant::now();
        let watch = (!remote).then(|| super::searchwatch::Watch::new(&scope_buf, hidden, walked.clone()));
        *probes.watch.lock().unwrap() = watch.as_ref().map(|watch| Arc::clone(&watch.core));
        let tags = crate::backend::searchtags::Tags::new(walked.clone());
        let progress = progress::Progress::start(Arc::clone(&probes), walked.clone());
        let handle = std::thread::spawn(move || {
            let dirs = fill(&thread_index, &thread_scope, hidden, remote, &thread_body, &thread_probes);
            progress.stop();
            thread_done.store(true, Ordering::Release);
            let _ = walked.send(crate::backend::events::Event::SearchWalked);
            #[cfg(test)]
            thread_probes.landing_sent.store(true, Ordering::Release);
            dirs
        });
        #[cfg(test)]
        let counters = Counters { walks_started: 1, ..Counters::default() };
        // A search before any listing starts the priors load; this open ranks without them.
        crate::backend::searchprior::start();
        #[cfg(test)]
        let priors = probes.prior_load.lock().unwrap().map_or_else(crate::backend::searchprior::loaded, |load| load.loaded());
        #[cfg(not(test))]
        let priors = crate::backend::searchprior::loaded();
        Session {
            scope: scope_buf,
            folder: flea::bytename::exact(folder),
            hidden,
            dev,
            writable,
            body,
            index,
            walk_done,
            opened_at,
            walk_dirs: 0,
            walk_ms: 0.0,
            probes,
            handle: Some(handle),
            watch,
            unmounted: false,
            last_query: String::new(),
            matched_index_len: 0,
            scored_len: 0,
            walk_scores: None,
            cancel_pending: false,
            last_matches: Vec::new(),
            last_typos: true,
            score_scratch: crate::backend::searchindex::QueryScratch::default(),
            pending_rest: None,
            pending_patches: Default::default(),
            folder_n: 0,
            last_answered_gen: 0,
            standing: None,
            standing_while_walking: false,
            held: None,
            hold_until: None,
            announced: false,
            last_batch: Instant::now(),
            sizes: crate::backend::answersizes::AnswerSizes::new(remote),
            tags,
            row_cache: Default::default(),
            priors,
            #[cfg(test)]
            counters,
        }
    }

    // Joins a finished walk and stamps it landed; tests use this, the loop polls.
    #[cfg(test)]
    pub(crate) fn join_walk(&mut self) {
        if let Some(handle) = self.handle.take() {
            self.walk_dirs = handle.join().unwrap_or(0);
        }
        self.walk_done.store(true, Ordering::Relaxed);
        self.sync_refreshed_body();
        self.land_changes();
        self.announced = true;
        self.walk_ms = self.opened_at.elapsed().as_secs_f64() * 1000.0;
    }

    // One wake can carry both a tag scan and a walk landing, as well as in-progress updates.
    pub(crate) fn poll_walked(&mut self) -> bool {
        self.probes.progress_pending.swap(false, Ordering::AcqRel);
        let done = self.walk_done.load(Ordering::Acquire);
        self.sync_refreshed_body();
        let tags_landed = self.tags.poll_read();
        if !done {
            return tags_landed || (self.standing_while_walking && self.held.is_none() && self.batch_due()
                && self.index.lock().unwrap().len() != self.matched_index_len);
        }
        if self.announced { return tags_landed; }
        self.announced = true;
        if let Some(handle) = self.handle.take() {
            // The walker stopped progress before publishing completion and has only its final send left.
            self.walk_dirs = handle.join().unwrap_or(0);
        }
        self.walk_ms = self.opened_at.elapsed().as_secs_f64() * 1000.0;
        self.land_changes();
        true
    }

    // A standing answer given once the walk finished predates what the landing applies, so a change re-runs it like one given while walking.
    fn land_changes(&mut self) {
        let changed = self.apply_watch_deltas() | self.flush_patches();
        if changed && self.standing.as_ref().is_some_and(|(_, query, _)| !query.is_empty()) {
            self.standing_while_walking = true;
        }
    }

    // Keeps the session with its partial index; None unless a walk was running when cancellation was requested.
    pub(crate) fn cancel_walk(&mut self) -> Option<Cancelled> {
        // The gate may have signalled the walker before this queued request could run.
        if !std::mem::take(&mut self.cancel_pending) && !self.walking() {
            return None;
        }
        self.probes.cancel.store(true, Ordering::Relaxed);
        self.watch.take();
        self.index.lock().unwrap().mark_partial("cancelled");
        self.flush_patches();
        self.stand_held();
        // The landing event still arrives; swallowing it here stops the re-run it would fire.
        self.announced = true;
        self.standing_while_walking = false;
        // A landed join is quick, a running walk detaches like close: the loop never waits on it.
        drop(self.handle.take());
        let gen = self.standing.as_ref().map(|standing| standing.0).unwrap_or(self.last_answered_gen);
        let indexed = self.index.lock().unwrap().len();
        let answer = match self.standing.clone() {
            Some((_, query, count)) if !query.is_empty() => {
                let mut answer = self.answer(&query, count);
                answer.gen = gen;
                answer.walking = false;
                self.last_query = query;
                self.last_matches = std::mem::take(&mut answer.all);
                self.last_typos = answer.typos;
                self.last_batch = Instant::now();
                Some(answer)
            }
            _ => None,
        };
        Some(Cancelled { answer, gen, indexed })
    }

    // Close cancels a running walk at once; a landed walk frees its arena bytes, a running one detaches and frees none yet.
    pub(crate) fn close(mut self) -> usize {
        self.probes.cancel.store(true, Ordering::Relaxed);
        self.watch.take();
        // A landed walk's thread is already gone, so joining ends at once; a running one detaches behind cancel.
        if self.walk_done.load(Ordering::Relaxed) {
            if let Some(handle) = self.handle.take() {
                let _ = handle.join();
            }
            index_bytes(&self.index.lock().unwrap())
        } else {
            0
        }
    }
}

#[cfg(test)]
#[path = "searchwalk_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "searchmount_tests.rs"]
mod mount_tests;

#[cfg(test)]
#[path = "searchmountprobe_tests.rs"]
mod mount_probe;

#[cfg(test)]
#[path = "search510_walk_tests.rs"]
mod walk_regressions;
