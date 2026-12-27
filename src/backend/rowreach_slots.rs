//! Row reader permits and deferred work for each mount.
use super::recovery::{Pending, Recovery, Row};
use crate::backend::iomount::CALL_DEADLINE;
use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant};

pub(in crate::backend) const FIRST_WAIT: Duration = Duration::from_millis(500);
pub(super) const SILENT_WAIT: Duration = Duration::from_millis(50);
const LATE_KEPT: Duration = Duration::from_secs(60);
const READERS: usize = 2;

pub(super) struct Server {
    pub(super) readers: usize,
    pub(super) wait: Duration,
    late: Option<Instant>,
    pub(super) silent: bool,
    refused: Vec<Weak<Recovery>>,
}

static SERVERS: Mutex<BTreeMap<PathBuf, Server>> = Mutex::new(BTreeMap::new());
static FREED: Condvar = Condvar::new();

type Servers = MutexGuard<'static, BTreeMap<PathBuf, Server>>;

pub(super) fn servers() -> Servers {
    SERVERS.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
pub(super) fn wait_for_readers(mount: &Path) {
    let active = |servers: &mut BTreeMap<PathBuf, Server>| {
        servers.get(mount).is_some_and(|server| server.readers > 0)
    };
    let (mut servers, _) = FREED
        .wait_timeout_while(servers(), Duration::from_secs(20), active)
        .unwrap_or_else(PoisonError::into_inner);
    assert!(!active(&mut servers), "reader did not return for {mount:?}");
}

fn known<'a>(servers: &'a mut Servers, mount: &Path) -> &'a mut Server {
    servers.entry(mount.to_path_buf()).or_insert(Server {
        readers: 0,
        wait: FIRST_WAIT,
        late: None,
        silent: false,
        refused: Vec::new(),
    })
}

// Held until the syscall and its recovery pass return.
pub(super) struct Reader {
    pub(super) mount: PathBuf,
}

impl Reader {
    pub(super) fn open<'a>(
        mount: &Path,
        refuse: impl FnOnce() -> Option<(&'a Arc<Recovery>, Retry)>,
    ) -> Option<(Reader, Duration)> {
        let mut servers = servers();
        let server = known(&mut servers, mount);
        if server.late.is_none_or(|late| late.elapsed() > LATE_KEPT) {
            server.wait = FIRST_WAIT;
        }
        let wait = server.wait;
        let (mut servers, _) = FREED
            .wait_timeout_while(servers, wait, |servers| {
                servers
                    .get(mount)
                    .is_some_and(|server| server.readers >= READERS && !server.silent)
            })
            .unwrap_or_else(PoisonError::into_inner);
        let server = known(&mut servers, mount);
        if server.readers >= READERS {
            if let Some((listing, retry)) = refuse() {
                server.defer(mount, listing, retry);
            }
            mark_miss(server);
            return None;
        }
        server.readers += 1;
        let wait = if server.silent {
            SILENT_WAIT
        } else {
            server.wait
        };
        Some((
            Reader {
                mount: mount.to_path_buf(),
            },
            wait,
        ))
    }

    pub(super) fn answered(&self, elapsed: Duration, changed: impl FnOnce() -> bool) {
        let mut servers = servers();
        let server = known(&mut servers, &self.mount);
        if elapsed > FIRST_WAIT {
            server.late = Some(Instant::now());
        }
        // A quick answer beside an outstanding read can come from a cache.
        if server.silent && server.readers == 1 && changed() {
            server.silent = false;
        }
    }

    pub(super) fn recovered(&self, gap: Duration) {
        let mut servers = servers();
        let server = known(&mut servers, &self.mount);
        server.silent = false;
        server.late = Some(Instant::now());
        server.wait = server.wait.max((gap * 2).min(CALL_DEADLINE));
    }
}

impl Server {
    fn defer(&mut self, mount: &Path, listing: &Arc<Recovery>, retry: Retry) {
        // The listing owns the jobs. Leaving it releases their memory even if the mount never answers.
        let lease = Arc::downgrade(listing);
        self.refused.retain(|queued| queued.strong_count() > 0);
        if !self
            .refused
            .iter()
            .any(|queued| Weak::ptr_eq(queued, &lease))
        {
            self.refused.push(lease);
        }
        listing
            .deferred
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(mount.to_path_buf())
            .or_default()
            .push(retry);
    }

    fn retry(&mut self, mount: &Path) -> Option<Retry> {
        while let Some(queued) = self.refused.last() {
            if let Some(listing) = queued.upgrade() {
                let mut deferred = listing
                    .deferred
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                if let Some(jobs) = deferred.get_mut(mount) {
                    let retry = jobs.next();
                    if jobs.jobs.is_empty() {
                        deferred.remove(mount);
                        self.refused.pop();
                    }
                    if retry.is_some() {
                        return retry;
                    }
                    continue;
                }
            }
            self.refused.pop();
        }
        None
    }
}

pub(super) struct Retry {
    pub(super) pending: Arc<Pending>,
    pub(super) run: Box<dyn FnOnce(Reader, Arc<Pending>) + Send>,
}

#[derive(Default)]
pub(super) struct Refused {
    rows: BTreeMap<Row, usize>,
    jobs: VecDeque<Retry>,
}

impl fmt::Debug for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Refused")
            .field("jobs", &self.jobs.len())
            .finish_non_exhaustive()
    }
}

impl Refused {
    fn push(&mut self, job: Retry) {
        if job
            .pending
            .rows
            .iter()
            .any(|row| !self.rows.contains_key(row))
        {
            for row in &job.pending.rows {
                *self.rows.entry(row.clone()).or_default() += 1;
            }
            self.jobs.push_back(job);
        }
    }

    fn next(&mut self) -> Option<Retry> {
        while let Some(job) = self.jobs.pop_front() {
            for row in &job.pending.rows {
                if let std::collections::btree_map::Entry::Occupied(mut count) =
                    self.rows.entry(row.clone())
                {
                    *count.get_mut() -= 1;
                    if *count.get() == 0 {
                        count.remove();
                    }
                }
            }
            if job.pending.needed() {
                return Some(job);
            }
        }
        None
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        let retry = {
            let mut servers = servers();
            let server = known(&mut servers, &self.mount);
            // Transfer a slot with refused work before a concurrent request can take it.
            let retry = server.retry(&self.mount);
            if retry.is_none() {
                server.readers -= 1;
                FREED.notify_all();
            }
            retry
        };
        if let Some(retry) = retry {
            let reader = Reader {
                mount: self.mount.clone(),
            };
            let _ = std::thread::Builder::new().spawn(move || (retry.run)(reader, retry.pending));
        }
    }
}

pub(super) fn went_without(mount: &Path) {
    mark_miss(known(&mut servers(), mount));
}

fn mark_miss(server: &mut Server) {
    // A worker that failed to start or panicked says nothing about the server.
    if server.readers == 0 {
        return;
    }
    if !server.silent {
        server.wait = (server.wait * 2).min(CALL_DEADLINE);
    }
    server.late = Some(Instant::now());
    server.silent = true;
    FREED.notify_all();
}
