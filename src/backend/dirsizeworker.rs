// A bounded viewport pool. Retire overdue walks without invalidating other rows.
#[path = "dirsizepool.rs"]
mod pool;
use super::dirsizewatch::{Pins, TreeWatch};
use super::proto::dircount::{CachedCount, CountStamp, DirSizeMode};
use super::{dirsize, events::Event};
use pool::{Job, Pool, Walk};
use foldhash::{HashMap, HashMapExt};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
#[cfg(test)]
use std::sync::mpsc::channel;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::{Duration, Instant};

pub struct Done {
    id: u64,
    pub row: usize,
    pub mode: DirSizeMode,
    pub result: dirsize::DirSize,
    pub ms: f64,
    // The watches the walk armed; only a whole, unchanged set lets the loop keep this size by path.
    pub pins: Pins,
    pub count_stamp: Option<CountStamp>,
}

impl Done {
    // Internal watchdog wake; accept() handles id == 0 by retiring overdue walks and returns false.
    pub(super) fn wake() -> Self {
        Self {
            id: 0,
            row: 0,
            mode: DirSizeMode::Size,
            result: dirsize::DirSize {
                bytes: 0,
                partial: true,
            },
            ms: 0.0,
            pins: Pins::default(),
            count_stamp: None,
        }
    }

    #[cfg(test)]
    pub(super) fn is_wake(&self) -> bool {
        self.id == 0
    }
}

struct Pending {
    id: u64,
    stopped: Arc<AtomicBool>,
}

struct Stuck {
    since: Instant,
    walks: usize,
}

const STUCK_TTL_SECS: u64 = 60;
// A filesystem call may finish just past the walk deadline.
const STUCK_GRACE_MS: u64 = 1000;

pub struct Worker {
    pool: Pool,
    threads: Option<usize>,
    stuck_after: Duration,
    walk: Arc<Walk>,
    // Shared with a size-ordered re-list's own walks, so one cap covers both.
    pub watch: TreeWatch,
    events: super::events::Sender<Event>,
    next_id: u64,
    pending: HashMap<(usize, DirSizeMode), Pending>,
    queued: VecDeque<Job>,
    running: HashMap<u64, (usize, DirSizeMode, PathBuf)>,
    abandoned: HashMap<u64, PathBuf>,
    stuck: HashMap<PathBuf, Stuck>,
}

impl Worker {
    pub fn new(events: super::events::Sender<Event>) -> Self {
        let watch = TreeWatch::new();
        let armed = watch.clone();
        let walk = Arc::new(
            move |path: &Path, seed: Option<Pins>, cancelled: &(dyn Fn() -> bool + Sync)| {
                let deadline = Instant::now() + Duration::from_millis(dirsize::DEADLINE_MS);
                if let Some(mut pins) = seed {
                    let stop = || cancelled() || Instant::now() >= deadline;
                    let mounts = super::iomount::mount_body();
                    if let Some(bytes) = pins.refresh(path, dirsize::Stop::Shared(&stop), &mounts) {
                        return (
                            dirsize::DirSize {
                                bytes,
                                partial: false,
                            },
                            pins,
                        );
                    }
                    drop(pins);
                }
                super::dirsizewatch::walk_watched(path, deadline, cancelled, &armed)
            },
        );
        let mut worker = Self::with_pool(events, None, walk);
        worker.watch = watch;
        worker
    }

    #[cfg(test)]
    pub(super) fn with_walk<F>(events: super::events::Sender<Event>, walk: F) -> Self
    where
        F: Fn(&Path, &dyn Fn() -> bool) -> dirsize::DirSize + Send + 'static,
    {
        let walk = std::sync::Mutex::new(walk);
        let walk = Arc::new(
            move |path: &Path, _seed: Option<Pins>, cancelled: &(dyn Fn() -> bool + Sync)| {
                let walk = walk.lock().unwrap_or_else(|p| p.into_inner());
                (walk(path, cancelled), Pins::default())
            },
        );
        Self::with_pool(events, Some(1), walk)
    }

    fn with_pool(
        events: super::events::Sender<Event>,
        threads: Option<usize>,
        walk: Arc<Walk>,
    ) -> Self {
        Self {
            pool: Pool::new(),
            threads,
            stuck_after: Duration::from_millis(dirsize::DEADLINE_MS + STUCK_GRACE_MS),
            walk,
            watch: TreeWatch::new(),
            events,
            next_id: 0,
            pending: HashMap::new(),
            queued: VecDeque::new(),
            running: HashMap::new(),
            abandoned: HashMap::new(),
            stuck: HashMap::new(),
        }
    }

    #[cfg(test)]
    pub fn busy(&self) -> bool {
        !self.pending.is_empty()
    }

    pub fn contains(&self, row: usize, mode: DirSizeMode) -> bool {
        self.pending
            .get(&(row, mode))
            .is_some_and(|job| !job.stopped.load(Ordering::Relaxed))
    }

    fn thread_limit(&mut self) -> usize {
        *self.threads.get_or_insert_with(|| {
            std::thread::available_parallelism().map_or(1, |n| n.get().min(8))
        })
    }

    fn local_mount_limit(&mut self) -> usize {
        self.thread_limit().div_ceil(2)
    }

    fn allocate_id(&mut self) -> u64 {
        self.next_id = self.next_id.wrapping_add(1).max(1);
        self.next_id
    }

    fn prune_stuck(&mut self) {
        self.stuck.retain(|_, mark| {
            mark.walks > 0 || mark.since.elapsed() < Duration::from_secs(STUCK_TTL_SECS)
        });
    }

    fn retire_overdue(&mut self) {
        for id in self.pool.take_overdue(self.stuck_after) {
            let Some((row, mode, mount)) = self.running.remove(&id) else {
                continue;
            };
            let mark = self.stuck.entry(mount.clone()).or_insert_with(|| Stuck {
                since: Instant::now(),
                walks: 0,
            });
            mark.walks += 1;
            self.abandoned.insert(id, mount);
            // The floor gets its own identity so a late completion cannot race it.
            let floor_id = self.allocate_id();
            if let Some(pending) = self
                .pending
                .get_mut(&(row, mode))
                .filter(|job| job.id == id)
            {
                let cancelled = pending.stopped.swap(true, Ordering::Relaxed);
                pending.id = floor_id;
                pending.stopped = Arc::new(AtomicBool::new(cancelled));
                self.reply_floor(row, floor_id, mode);
            }
        }
    }

    #[cfg(test)]
    fn start(&mut self, rows: Vec<(usize, PathBuf)>) {
        self.submit(rows);
    }

    #[cfg(test)]
    pub fn submit(&mut self, rows: Vec<(usize, PathBuf)>) {
        self.submit_mode(rows, DirSizeMode::Size);
    }

    #[cfg(test)]
    pub fn submit_mode(&mut self, rows: Vec<(usize, PathBuf)>, mode: DirSizeMode) {
        self.submit_jobs(rows.into_iter().map(|(r, p)| (r, p, None, None)).collect(), mode);
    }

    pub fn submit_counts(&mut self, rows: Vec<(usize, PathBuf, Option<CachedCount>)>, mode: DirSizeMode) {
        self.submit_jobs(rows.into_iter().map(|(r, p, c)| (r, p, None, c)).collect(), mode);
    }

    pub fn submit_seeded(&mut self, rows: Vec<(usize, PathBuf, Option<Pins>)>, mode: DirSizeMode) {
        self.submit_jobs(rows.into_iter().map(|(r, p, s)| (r, p, s, None)).collect(), mode);
    }

    fn submit_jobs(
        &mut self,
        rows: Vec<(usize, PathBuf, Option<Pins>, Option<CachedCount>)>,
        mode: DirSizeMode,
    ) {
        self.retire_overdue();
        self.prune_stuck();
        let table = super::iomount::mount_table()
            .unwrap_or_else(|_| super::mountinfo::MountTable::empty());
        let unknown_mounts = table.is_empty();
        let local_limit = if rows.is_empty() {
            1
        } else {
            self.local_mount_limit()
        };
        let mut mounts = super::mountinfo::ByParent::new(table);
        for (row, path, seed, cached_count) in rows {
            if self.contains(row, mode) {
                continue;
            }
            let seed = seed.filter(|_| !mode.is_items());
            let cached_count = cached_count.filter(|_| mode.is_items());
            let (mount, can_wedge) = mounts.classify(&path);
            let limit = if can_wedge || unknown_mounts { 1 } else { local_limit };
            let id = self.allocate_id();
            let stopped = Arc::new(AtomicBool::new(false));
            self.pending.insert((row, mode), Pending { id, stopped: stopped.clone() });
            self.queued.push_back(Job {
                id,
                row,
                mode,
                path,
                mount,
                limit,
                stopped,
                seed,
                cached_count,
            });
        }
        self.dispatch();
    }

    fn dispatch(&mut self) {
        if self.queued.is_empty() {
            return;
        }
        // Reserve room for replacements after two mounts each lose their entire allowance.
        let threads = self.thread_limit();
        let cap = threads + 2 * threads.div_ceil(2);
        for _ in 0..self.queued.len() {
            let Some(job) = self.queued.pop_front() else {
                break;
            };
            if job.stopped.load(Ordering::Relaxed) || self.stuck.contains_key(&job.mount) {
                self.reply_floor(job.row, job.id, job.mode);
                continue;
            }
            let used = self.running.len() + self.abandoned.len();
            if used == cap && self.running.is_empty() {
                self.reply_floor(job.row, job.id, job.mode);
                continue;
            }
            let on_mount = self
                .running
                .values()
                .filter(|(_, _, mount)| *mount == job.mount)
                .count();
            // Let a new mount use a reserve slot even before the blocked walks time out.
            if used == cap
                || on_mount >= job.limit
                || (self.running.len() >= threads && on_mount != 0)
            {
                self.queued.push_back(job);
                continue;
            }
            if self
                .pool
                .ensure(used + 1, self.stuck_after, &self.events, &self.walk)
            {
                self.running
                    .insert(job.id, (job.row, job.mode, job.mount.clone()));
                self.pool.send(job);
            } else {
                self.reply_floor(job.row, job.id, job.mode);
            }
        }
    }

    fn reply_floor(&self, row: usize, id: u64, mode: DirSizeMode) {
        let _ = self.events.send(Event::DirSize(Done {
            id,
            row,
            mode,
            result: dirsize::DirSize {
                bytes: 0,
                partial: true,
            },
            ms: 0.0,
            pins: Pins::default(),
            count_stamp: None,
        }));
    }

    pub fn cancel(&mut self) {
        for job in self.pending.values() {
            job.stopped.store(true, Ordering::Relaxed);
        }
    }

    pub fn cancel_rows(&mut self, rows: &[usize]) {
        for ((row, _), job) in &self.pending {
            if rows.contains(row) {
                job.stopped.store(true, Ordering::Relaxed);
            }
        }
    }

    pub fn cancel_mode(&mut self, mode: DirSizeMode) {
        for ((_, job_mode), job) in &self.pending {
            if *job_mode == mode {
                job.stopped.store(true, Ordering::Relaxed);
            }
        }
    }

    pub fn accept(&mut self, done: &Done) -> bool {
        if done.id == 0 {
            self.retire_overdue();
            self.prune_stuck();
            self.dispatch();
            return false;
        }
        self.running.remove(&done.id);
        if let Some(mount) = self.abandoned.remove(&done.id) {
            self.stuck
                .get_mut(&mount)
                .expect("abandoned walk keeps its mark")
                .walks -= 1;
        }
        let key = (done.row, done.mode);
        let current = self.pending.get(&key).is_some_and(|job| job.id == done.id);
        let publish = current
            && self
                .pending
                .remove(&key)
                .is_some_and(|job| !job.stopped.load(Ordering::Relaxed));
        self.retire_overdue();
        self.prune_stuck();
        self.dispatch();
        publish
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.cancel();
    }
}

#[cfg(test)]
#[path = "dirsizeworker_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "dirsize_selective_tests.rs"]
mod selective_tests;
