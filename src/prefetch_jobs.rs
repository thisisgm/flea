// Readahead shared by several threads: on a cold btrfs each request waits for its own metadata, and one thread takes those waits in turn.
use super::{advise_range, open_regular};
use std::collections::{HashSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

// Eight threads reached the shortest map on a six core machine, and 24 were no better.
const THREADS: usize = 8;
// One launch opens about 250 files and reads about 60 MB; past these a damaged list or a crowded folder is cut short.
const MAX_FILES: usize = 1024;
const MAX_TOTAL_BYTES: u64 = 256 * 1024 * 1024;
// One job's share of a large file, so several threads work on it together.
const PART_BYTES: u64 = 1024 * 1024;

type Job = Box<dyn FnOnce(&Queue) + Send>;

#[derive(Default)]
struct State {
    first: VecDeque<Job>,
    later: VecDeque<Job>,
    running: usize,
    claimed: HashSet<PathBuf>,
    bytes: u64,
}

/// Jobs in two ranks: what the window maps first, then the files it only reads. A job may add more jobs.
#[derive(Default)]
pub(super) struct Queue {
    state: Mutex<State>,
    changed: Condvar,
}

impl Queue {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn first(&self, job: impl FnOnce(&Queue) + Send + 'static) {
        self.lock().first.push_back(Box::new(job));
        self.changed.notify_one();
    }

    // Ahead of every waiting job, in the order given: the rest of a file whose turn has come.
    fn next_up(&self, jobs: Vec<Job>) {
        let mut state = self.lock();
        for job in jobs.into_iter().rev() {
            state.first.push_front(job);
        }
        drop(state);
        self.changed.notify_all();
    }

    pub(super) fn later(&self, job: impl FnOnce(&Queue) + Send + 'static) {
        self.lock().later.push_back(Box::new(job));
        self.changed.notify_one();
    }

    /// True once per file, and never past the file limit.
    pub(super) fn claim(&self, path: &Path) -> bool {
        let mut state = self.lock();
        state.claimed.len() < MAX_FILES && state.claimed.insert(path.to_path_buf())
    }

    /// The part of `bytes` that still fits this launch's total.
    pub(super) fn grant(&self, bytes: u64) -> u64 {
        let mut state = self.lock();
        let granted = bytes.min(MAX_TOTAL_BYTES - state.bytes);
        state.bytes += granted;
        granted
    }

    /// Returns when every job has run, the ones added on the way included.
    pub(super) fn run(&self) {
        std::thread::scope(|scope| {
            for _ in 1..THREADS {
                let _ = std::thread::Builder::new()
                    .name("flea-readahead".into())
                    .spawn_scoped(scope, || self.work());
            }
            self.work();
        });
    }

    fn work(&self) {
        while let Some(job) = self.next() {
            job(self);
            self.lock().running -= 1;
            self.changed.notify_all();
        }
    }

    // None only once nothing waits and nothing runs, since a running job can still add one.
    fn next(&self) -> Option<Job> {
        let mut state = self.lock();
        loop {
            let job = state.first.pop_front().or_else(|| state.later.pop_front());
            if job.is_some() {
                state.running += 1;
                return job;
            }
            if state.running == 0 {
                return None;
            }
            state = self
                .changed
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    #[cfg(test)]
    pub(super) fn claimed(&self) -> Vec<PathBuf> {
        let mut paths: Vec<_> = self.lock().claimed.iter().cloned().collect();
        paths.sort();
        paths
    }
}

/// Opens a regular file this launch has not read yet, by its real path, so several links to one file read it once.
pub(super) fn claim_file(queue: &Queue, path: &Path) -> Option<fs::File> {
    let real = fs::canonicalize(path).ok()?;
    if !queue.claim(&real) {
        return None;
    }
    open_regular(real.to_str()?)
}

/// Queues ranges of one open file, given as offset and length, split so several threads share a long one.
pub(super) fn advise_parts(queue: &Queue, file: fs::File, ranges: Vec<(u64, u64)>) {
    let file = Arc::new(file);
    let mut jobs: Vec<Job> = Vec::new();
    for (offset, length) in ranges {
        let length = queue.grant(length);
        for start in (0..length).step_by(PART_BYTES as usize) {
            let file = Arc::clone(&file);
            let part = (length - start).min(PART_BYTES);
            jobs.push(Box::new(move |_| {
                advise_range(&file, offset.saturating_add(start), part)
            }));
        }
    }
    queue.next_up(jobs);
}

/// Queues the first `cap` bytes of a file.
pub(super) fn advise_file(queue: &Queue, path: &Path, cap: u64) {
    let Some(file) = claim_file(queue, path) else {
        return;
    };
    if let Ok(meta) = file.metadata() {
        advise_range(&file, 0, queue.grant(meta.len().min(cap)));
    }
}

/// Queues a file's `head` first bytes and `tail` last ones, which is all a font or an archive with an index is read for.
pub(super) fn advise_ends(queue: &Queue, path: &Path, head: u64, tail: u64) {
    let Some(file) = claim_file(queue, path) else {
        return;
    };
    let Ok(meta) = file.metadata() else { return };
    let head = meta.len().min(head);
    let tail = (meta.len() - head).min(tail);
    advise_range(&file, 0, queue.grant(head));
    advise_range(&file, meta.len() - tail, queue.grant(tail));
}

#[cfg(test)]
#[path = "prefetch_jobs_tests.rs"]
mod tests;
