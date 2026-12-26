//! Bounded row reads and recovery after a server has stopped answering.
use super::super::{remote, statx, NameBuffer, StatDirectory, SLOW_PASS_MS};
use crate::backend::events::{Event, Sender};
use crate::backend::iomount::{self, CALL_DEADLINE};
use crate::backend::mountinfo::MountTable;
use std::any::TypeId;
use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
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
    notices: BTreeMap<u64, Weak<AtomicBool>>,
}

static SERVERS: Mutex<BTreeMap<PathBuf, Server>> = Mutex::new(BTreeMap::new());
static FREED: Condvar = Condvar::new();
static LOOP: OnceLock<Sender<Event>> = OnceLock::new();

type Servers = MutexGuard<'static, BTreeMap<PathBuf, Server>>;

pub(in crate::backend) fn tell(events: Sender<Event>) {
    let _ = LOOP.set(events);
}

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
        notices: BTreeMap::new(),
    })
}

// Held until the syscall and its recovery pass return.
pub(super) struct Reader {
    mount: PathBuf,
    notice: Option<(u64, Arc<AtomicBool>)>,
}

impl Reader {
    pub(super) fn open(mount: &Path, notice_key: Option<u64>) -> Option<(Reader, Duration)> {
        let mut servers = servers();
        let server = known(&mut servers, mount);
        if server.late.is_none_or(|late| late.elapsed() > LATE_KEPT) {
            server.wait = FIRST_WAIT;
        }
        let wait = server.wait;
        let full = |server: &Server| server.readers >= READERS && !server.silent;
        let (mut servers, _) = FREED
            .wait_timeout_while(servers, wait, |servers| {
                servers.get(mount).is_some_and(full)
            })
            .unwrap_or_else(PoisonError::into_inner);
        let server = known(&mut servers, mount);
        let wait = if server.silent {
            SILENT_WAIT
        } else {
            server.wait
        };
        (server.readers < READERS).then(|| {
            server.readers += 1;
            let notice = notice_key.map(|key| {
                let shared = server.notices.entry(key).or_default();
                let sent = shared.upgrade().unwrap_or_else(|| {
                    let sent = Arc::new(AtomicBool::new(false));
                    *shared = Arc::downgrade(&sent);
                    sent
                });
                (key, sent)
            });
            (
                Reader {
                    mount: mount.to_path_buf(),
                    notice,
                },
                wait,
            )
        })
    }

    fn answered(&self, elapsed: Duration, changed: impl FnOnce() -> bool) {
        let mut servers = servers();
        let server = known(&mut servers, &self.mount);
        if elapsed > FIRST_WAIT {
            server.late = Some(Instant::now());
        }
        let overlaps = self
            .notice
            .as_ref()
            .is_some_and(|(_, sent)| Arc::strong_count(sent) > 1);
        if (overlaps || server.silent && server.readers == 1) && changed() {
            // The client is receiving the facts an overlapping late pass would announce.
            if overlaps {
                self.claim_notice();
            }
            // A quick answer beside an outstanding read can come from a cache.
            if server.readers == 1 {
                server.silent = false;
            }
        }
    }

    fn claim_notice(&self) -> bool {
        self.notice
            .as_ref()
            .is_some_and(|(_, sent)| !sent.swap(true, Ordering::AcqRel))
    }

    fn recovered(&self, gap: Duration) {
        let mut servers = servers();
        let server = known(&mut servers, &self.mount);
        server.silent = false;
        server.late = Some(Instant::now());
        // Give the refresh enough time for the latency we just observed.
        server.wait = server.wait.max((gap * 2).min(CALL_DEADLINE));
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        let mut servers = servers();
        let server = known(&mut servers, &self.mount);
        server.readers -= 1;
        if let Some((key, sent)) = self.notice.take()
            && Arc::strong_count(&sent) == 1
        {
            server.notices.remove(&key);
        }
        FREED.notify_all();
    }
}

pub(super) fn went_without(mount: &Path) {
    let mut servers = servers();
    let server = known(&mut servers, mount);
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

struct Progress {
    last: Instant,
    longest: Duration,
}

impl Progress {
    fn new() -> Self {
        Self {
            last: Instant::now(),
            longest: Duration::ZERO,
        }
    }

    fn beat(&mut self) {
        let now = Instant::now();
        self.longest = self.longest.max(now.duration_since(self.last));
        self.last = now;
    }

    fn timed_out(&self) -> bool {
        self.longest >= CALL_DEADLINE || self.last.elapsed() >= CALL_DEADLINE
    }
}

// A stat of an idle trigger answers for the autofs inode. Probe a mounted filesystem instead.
pub(super) fn answer_path<'a>(mount: &'a Path, table: &'a MountTable) -> Option<&'a Path> {
    if !table
        .enclosing_raw(mount)
        .is_some_and(|top| top.is_autofs())
    {
        return Some(mount);
    }
    table.mounts().map(|entry| entry.mount()).find(|path| {
        path.starts_with(mount)
            && table
                .enclosing_raw(path)
                .is_some_and(|top| !top.is_autofs())
    })
}

fn second_look<J: Sync, T: PartialEq + Sync>(
    mount: &Path,
    jobs: &[(J, T)],
    table: impl FnOnce() -> Option<Arc<MountTable>>,
    row: impl Fn(usize, &mut NameBuffer) -> T + Sync,
) -> Option<(Duration, bool)> {
    let table = table()?;
    let path = answer_path(mount, &table)?;
    let progress = Mutex::new(Progress::new());
    let again = |k: usize, buf: &mut NameBuffer| {
        if progress
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .timed_out()
        {
            return false;
        }
        let changed = row(k, buf) != jobs[k].1;
        progress
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .beat();
        changed
    };
    let (changed, _) = remote::stat_pass_paced(0, jobs.len(), SLOW_PASS_MS, true, None, again);
    let mut progress = progress
        .into_inner()
        .unwrap_or_else(PoisonError::into_inner);
    if progress.timed_out() || !statx::answers(path) {
        return None;
    }
    progress.beat();
    (!progress.timed_out()).then(|| (progress.longest, changed.contains(&true)))
}

#[cfg(test)]
thread_local! {
    pub(super) static TEST_NOTICES: std::cell::RefCell<Option<Sender<Event>>> = const { std::cell::RefCell::new(None) };
}

type Jobs<J, T> = Vec<(PathBuf, J, T)>;
type MountJobs<J, T> = (Vec<usize>, Vec<(J, T)>);

// Each requested row carries the facts the client receives if its server misses the wait.
pub(in crate::backend) fn read<
    J: Hash + Send + Sync + 'static,
    T: Default + PartialEq + Send + Sync + 'static,
>(
    base: &Path,
    folder: Option<&Path>,
    defer_links: bool,
    jobs: Jobs<J, T>,
    one: impl Fn(&StatDirectory<'_>, &J, &mut NameBuffer) -> T + Send + Sync + 'static,
) -> Vec<Option<T>> {
    let mut out: Vec<Option<T>> = jobs.iter().map(|_| None).collect();
    if jobs.is_empty() {
        return out;
    }
    let mut asks: BTreeMap<PathBuf, MountJobs<J, T>> = BTreeMap::new();
    for (at, (mount, job, fallback)) in jobs.into_iter().enumerate() {
        let (ats, jobs) = asks.entry(mount).or_default();
        ats.push(at);
        jobs.push((job, fallback));
    }
    let events = LOOP.get().cloned();
    #[cfg(test)]
    let events = TEST_NOTICES.with_borrow(|test| test.clone()).or(events);
    #[cfg(test)]
    let fixture = iomount::mount_table().ok();
    let one = Arc::new(one);
    let ask = |mount: PathBuf, jobs: Vec<(J, T)>| {
        let notice = folder.zip(events.as_ref());
        // Concurrent reads of the same folder and rows owe just one refresh.
        let notice_key = notice.map(|(path, _)| {
            let mut hash = DefaultHasher::new();
            (TypeId::of::<T>(), path, defer_links).hash(&mut hash);
            for (job, _) in &jobs {
                job.hash(&mut hash);
            }
            hash.finish()
        });
        let Some((reader, wait)) = Reader::open(&mount, notice_key) else {
            went_without(&mount);
            return None;
        };
        let owned = base.to_path_buf();
        let one = Arc::clone(&one);
        let notice = notice.map(|(path, events)| (path.to_path_buf(), events.clone()));
        #[cfg(test)]
        let table = {
            let fixture = fixture.clone();
            move || fixture
        };
        #[cfg(not(test))]
        let table = || iomount::mount_table().ok();
        // The late callback waits until the caller has recorded the miss before clearing it.
        let (recorded, missed) = mpsc::channel::<()>();
        let asked = Instant::now();
        let result = iomount::call_on_mount(
            &mount,
            wait,
            move |pace| {
                let mut dir = StatDirectory::new(&owned);
                dir.defer_links = defer_links;
                let row = |k: usize, buf: &mut NameBuffer| one(&dir, &jobs[k].0, buf);
                let (rows, _) =
                    remote::stat_pass_paced(0, jobs.len(), SLOW_PASS_MS, true, Some(pace), row);
                (reader, rows, owned, jobs, one)
            },
            move |(reader, _, owned, jobs, one)| {
                let _ = missed.recv();
                let mut dir = StatDirectory::new(&owned);
                dir.defer_links = defer_links;
                let row = |k: usize, buf: &mut NameBuffer| one(&dir, &jobs[k].0, buf);
                if let Some((gap, changed)) = second_look(&reader.mount, &jobs, table, row) {
                    reader.recovered(gap);
                    if changed
                        && reader.claim_notice()
                        && let Some((path, events)) = notice
                    {
                        let _ = events.send(Event::PollChanged(path));
                    }
                }
            },
        );
        match result {
            Ok((reader, rows, _, jobs, _)) => {
                reader.answered(asked.elapsed(), || {
                    rows.iter()
                        .zip(&jobs)
                        .any(|(row, (_, fallback))| row != fallback)
                });
                Some(rows)
            }
            Err(_) => {
                went_without(&mount);
                drop(recorded);
                None
            }
        }
    };
    std::thread::scope(|scope| {
        let ask = &ask;
        let asked: Vec<_> = asks
            .into_iter()
            .map(|(mount, (ats, jobs))| (ats, scope.spawn(move || ask(mount, jobs))))
            .collect();
        for (ats, asked) in asked {
            let values = asked.join().ok().flatten().into_iter().flatten();
            ats.into_iter()
                .zip(values)
                .for_each(|(at, value)| out[at] = Some(value));
        }
    });
    out
}
