//! Row reader permits and deferred work for each mount.
use super::reader::{recover_refused, Deferred, Table, Work};
use super::recovery::{Pending, Recovery, Row};
use crate::backend::iomount::CALL_DEADLINE;
use crate::backend::events::{Event, Sender};
use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant};

pub(in crate::backend) const FIRST_WAIT: Duration = Duration::from_millis(500);
pub(super) const SILENT_WAIT: Duration = Duration::from_millis(50);
const LATE_KEPT: Duration = Duration::from_secs(60);
const READERS: usize = 2;
const RETRY_ROWS: usize = 350;

pub(super) struct Server {
    pub(super) readers: usize,
    pub(super) wait: Duration,
    late: Option<Instant>,
    pub(super) silent: bool,
    refused: Vec<Weak<Recovery>>,
    waiting: usize,
    retrying: bool,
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
        waiting: 0,
        retrying: false,
    })
}

// Held until the syscall and its recovery pass return.
pub(super) struct Reader {
    pub(super) mount: PathBuf,
    background: bool,
}

impl Reader {
    pub(super) fn open<'a>(
        mount: &Path,
        refuse: impl FnOnce() -> Option<(&'a Arc<Recovery>, Deferred)>,
    ) -> Option<(Reader, Duration)> {
        let mut servers = servers();
        let server = known(&mut servers, mount);
        if server.late.is_none_or(|late| late.elapsed() > LATE_KEPT) {
            server.wait = FIRST_WAIT;
        }
        let wait = if server.silent { SILENT_WAIT } else { server.wait };
        server.waiting += 1;
        let (mut servers, _) = FREED
            .wait_timeout_while(servers, wait, |servers| {
                servers.get(mount).is_some_and(|server| {
                    server.readers >= READERS && (!server.silent || server.retrying)
                })
            })
            .unwrap_or_else(PoisonError::into_inner);
        let server = known(&mut servers, mount);
        server.waiting -= 1;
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
                background: false,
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
    fn defer(&mut self, mount: &Path, listing: &Arc<Recovery>, retry: Deferred) {
        // The listing owns the jobs. Leaving it releases their memory even if the mount never answers.
        let lease = Arc::downgrade(listing);
        self.refused.retain(|queued| queued.strong_count() > 0);
        self.refused.retain(|queued| !Weak::ptr_eq(queued, &lease));
        self.refused.push(lease);
        listing
            .deferred
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(mount.to_path_buf())
            .or_insert_with(|| Refused::new(retry.events, retry.table))
            .push(retry.rows);
    }

    fn retry(&mut self, mount: &Path) -> Option<Retry> {
        while let Some(queued) = self.refused.last() {
            if let Some(listing) = queued.upgrade() {
                let mut deferred = listing
                    .deferred
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                if let Some(jobs) = deferred.get_mut(mount) {
                    let retry = jobs.next(&listing, mount);
                    if jobs.rows.is_empty() {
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

struct Retry {
    pending: Arc<Pending>,
    jobs: Vec<Option<Work>>,
    table: Table,
}

pub(super) struct Refused {
    rows: BTreeMap<Row, Work>,
    latest: Vec<Row>,
    events: Sender<Event>,
    table: Table,
}

impl fmt::Debug for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Refused")
            .field("rows", &self.rows.len())
            .finish_non_exhaustive()
    }
}

impl Refused {
    fn new(events: Sender<Event>, table: Table) -> Self {
        Self {
            rows: BTreeMap::new(),
            latest: Vec::new(),
            events,
            table,
        }
    }

    fn push(&mut self, rows: Vec<(Row, Work)>) {
        self.latest.clear();
        for (key, job) in rows {
            self.latest.push(key.clone());
            self.rows.insert(key, job);
        }
    }

    fn next(&mut self, listing: &Arc<Recovery>, mount: &Path) -> Option<Retry> {
        while !self.rows.is_empty() {
            let (keys, jobs): (Vec<_>, Vec<_>) = if self.latest.is_empty() {
                std::iter::from_fn(|| self.rows.pop_first()).take(RETRY_ROWS).unzip()
            } else {
                self.latest
                    .drain(..)
                    .rev()
                    .filter_map(|key| self.rows.remove_entry(&key))
                    .unzip()
            };
            let pending = Pending::new(listing, mount.to_path_buf(), keys, self.events.clone());
            let jobs: Vec<_> = pending
                .resume(listing)
                .into_iter()
                .zip(jobs)
                .map(|(needed, work)| needed.then_some(work))
                .collect();
            if jobs.iter().any(Option::is_some) {
                return Some(Retry {
                    pending: Arc::new(pending),
                    jobs,
                    table: Arc::clone(&self.table),
                });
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
            server.readers -= 1;
            server.retrying &= !self.background;
            // Waiters get the released slot. One background reader leaves room as live reads finish.
            let retry = if server.waiting == 0 && !server.retrying {
                server.retry(&self.mount)
            } else {
                None
            };
            if retry.is_some() {
                server.readers += 1;
                server.retrying = true;
            }
            FREED.notify_all();
            retry
        };
        if let Some(retry) = retry {
            let reader = Reader {
                mount: self.mount.clone(),
                background: true,
            };
            let _ = std::thread::Builder::new().spawn(move || {
                recover_refused(reader, retry.pending, retry.jobs, retry.table);
            });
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
