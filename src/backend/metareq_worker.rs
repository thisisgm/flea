use super::*;
use crate::backend::{iomount, run::mailbox::Worker};
use std::{
    cell::RefCell,
    collections::HashMap,
    path::{Component, PathBuf},
    sync::{mpsc, LazyLock, Mutex, OnceLock},
    time::{Duration, Instant},
};

const QUEUE: usize = 8;
const PROBES_PER_KEY: usize = 2;
const PROBE_KEYS: usize = 32;
const MAX_LINK_HOPS: usize = 8;
type Probe = (Job, ProbeKey, Arc<str>);

#[cfg_attr(not(test), derive(Default))]
pub(in crate::backend) struct Workers {
    routing: Option<Worker<Submission>>,
    #[cfg(test)]
    lanes: Lanes,
    #[cfg(test)]
    body: Option<Arc<str>>,
}

#[cfg(test)]
impl Default for Workers {
    fn default() -> Self {
        Self {
            routing: None,
            lanes: Lanes::default(),
            // Capture the thread-local mount fixtures before leaving the test thread.
            body: iomount::mountinfo().ok(),
        }
    }
}

struct Submission {
    slot: Option<&'static str>,
    job: Job,
}

#[derive(Default)]
struct Lanes {
    local: Option<Worker<Probe>>,
    remote: Option<Worker<Probe>>,
}

impl Workers {
    pub(in crate::backend) fn submit(&mut self, slot: Option<&'static str>, job: Job) {
        #[cfg(test)]
        if self.body.is_none() {
            job.unavailable();
            return;
        }
        let routing = self.routing.get_or_insert_with(|| {
            #[cfg(not(test))]
            let lanes = Lanes::default();
            #[cfg(test)]
            let lanes = std::mem::take(&mut self.lanes);
            #[cfg(test)]
            let body = self.body.clone();
            let lanes = RefCell::new(lanes);
            Worker::start(2 * QUEUE, move |submission: Submission| {
                #[cfg(not(test))]
                let body = submission.job.mountinfo();
                #[cfg(test)]
                let body = body.clone();
                lanes.borrow_mut().route(submission, body);
            })
        });
        // Consumer slots coalesce within each lane after the mount snapshot is available.
        if let Err(submission) = routing.submit(None, Submission { slot, job }) {
            submission.job.unavailable();
        }
    }

    #[cfg(test)]
    pub(in crate::backend) fn test_park_local(&mut self, park: impl Fn() + Send + 'static) {
        self.lanes.local = Some(Worker::start(QUEUE, move |(job, key, body): Probe| {
            park();
            job.run_with((key, body), iomount::CALL_DEADLINE, || {}, read);
        }));
    }
}

impl Lanes {
    fn route(&mut self, Submission { slot, job }: Submission, body: Option<Arc<str>>) {
        let Some(body) = body else {
            job.unavailable();
            return;
        };
        let key = ProbeKey::lexical(&job.path, &body);
        let lane = match &key {
            ProbeKey::Mount(_) => &mut self.remote,
            ProbeKey::Local(_) => &mut self.local,
        };
        let worker = lane.get_or_insert_with(|| {
            Worker::start(QUEUE, |(job, key, body): Probe| {
                job.run_with((key, body), iomount::CALL_DEADLINE, || {}, read);
            })
        });
        if let Ok(Some((job, _, _))) | Err((job, _, _)) = worker.submit(slot, (job, key, body)) {
            job.unavailable();
        }
    }
}

pub(in crate::backend) struct Job {
    pub path: PathBuf,
    pub row: usize,
    pub text: bool,
    pub media: bool,
    pub archive: Option<Arc<Formats>>,
    pub token: usize,
    pub tx: mpsc::Sender<OpMsg>,
}

impl Job {
    fn unavailable(self) {
        unavailable_reply(&self.tx, self.row, self.token);
    }

    fn reply(&self, meta: &Meta) {
        let _ = self.tx.send(OpMsg::Meta {
            line: meta_reply(self.row, meta, self.token),
        });
    }
    fn mountinfo(&self) -> Option<Arc<str>> {
        match iomount::mountinfo() {
            Ok(body) => Some(body),
            Err(err) => {
                eprintln!(
                    "flea: /proc/self/mountinfo: {err} while reading metadata for {}",
                    self.path.display()
                );
                None
            }
        }
    }

    #[cfg(test)]
    pub(in crate::backend) fn run(self) {
        let Some(body) = self.mountinfo() else {
            self.unavailable();
            return;
        };
        let key = ProbeKey::lexical(&self.path, &body);
        self.run_with((key, body), iomount::CALL_DEADLINE, || {}, read);
    }

    fn run_with(
        self,
        (key, body): (ProbeKey, Arc<str>),
        deadline: Duration,
        before_classify: impl FnOnce() + Send + 'static,
        read: impl FnOnce(&Path, bool, bool, Option<&Formats>) -> Meta + Send + 'static,
    ) {
        if key.is_stuck() {
            self.unavailable();
            return;
        }
        let Some(mut permit) = ProbePermit::take(key.clone()) else {
            self.unavailable();
            return;
        };
        let path = self.path.clone();
        let archive = self.archive.clone();
        let (text, media) = (self.text, self.media);
        let (send, receive) = mpsc::channel();
        let expires = Instant::now() + deadline;
        let resolved_key = Arc::new(OnceLock::new());
        let resolved = Arc::clone(&resolved_key);
        // Only the mailbox waiter can reply, even if a timed-out syscall eventually returns.
        let started = std::thread::Builder::new().spawn(move || {
            if matches!(permit.0, ProbeKey::Local(_)) {
                before_classify();
                let Some(target) = classify(&path, &body, expires) else {
                    let _ = send.send(None);
                    return;
                };
                if target != permit.0 {
                    if target.is_stuck() {
                        return;
                    }
                    let Some(target_permit) = ProbePermit::take(target) else {
                        return;
                    };
                    permit = target_permit;
                }
            }
            // The waiter seals the key on timeout, preventing a late transition to read.
            if Instant::now() >= expires {
                let _ = send.send(None);
                return;
            }
            if resolved.set(permit.0.clone()).is_err() {
                return;
            }
            let meta = read(&path, text, media, archive.as_deref());
            drop(permit);
            let _ = send.send(Some(meta));
        });
        if started.is_err() {
            self.unavailable();
            return;
        }
        let result = receive.recv_timeout(expires.saturating_duration_since(Instant::now()));
        drop(receive);
        match result {
            Ok(Some(meta)) => {
                if let Some(ProbeKey::Mount(mount)) = resolved_key.get() {
                    iomount::clear_stuck(mount);
                }
                self.reply(&meta);
            }
            Ok(None) | Err(mpsc::RecvTimeoutError::Timeout) => {
                resolved_key.get_or_init(|| key).mark_stuck();
                self.unavailable();
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => self.unavailable(),
        }
    }
}

fn unavailable_reply(tx: &mpsc::Sender<OpMsg>, row: usize, token: usize) {
    let meta = Meta {
        archive_failed: true,
        lines_failed: true,
        ..Meta::empty()
    };
    let _ = tx.send(OpMsg::Meta {
        line: meta_reply(row, &meta, token),
    });
}

#[derive(Clone, Eq, Hash, PartialEq)]
enum ProbeKey {
    Mount(PathBuf),
    Local(PathBuf),
}

type ProbeTable = Mutex<HashMap<ProbeKey, usize>>;
type StuckTable = Mutex<HashMap<PathBuf, Instant>>;
static LOCAL_PROBES: LazyLock<ProbeTable> = LazyLock::new(|| Mutex::new(HashMap::new()));
static REMOTE_PROBES: LazyLock<ProbeTable> = LazyLock::new(|| Mutex::new(HashMap::new()));
static STUCK_LOCAL: LazyLock<StuckTable> = LazyLock::new(|| Mutex::new(HashMap::new()));

fn lexical(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => match normalized.components().next_back() {
                Some(Component::Normal(_)) => {
                    normalized.pop();
                }
                Some(Component::RootDir) => {}
                _ => normalized.push(part),
            },
            _ => normalized.push(part),
        }
    }
    normalized
}

fn local_directory(path: &Path) -> PathBuf {
    let parent = path.parent().unwrap_or(path);
    if parent.as_os_str().is_empty() {
        PathBuf::from(".")
    } else if matches!(
        parent.to_str(),
        Some("/" | "/mnt" | "/media" | "/run/media")
    ) {
        path.to_owned()
    } else {
        parent.to_owned()
    }
}

fn classify(path: &Path, body: &str, expires: Instant) -> Option<ProbeKey> {
    let mut path = lexical(path);
    for hops in 0..=MAX_LINK_HOPS {
        let key = ProbeKey::lexical(&path, body);
        if matches!(key, ProbeKey::Mount(_))
            || hops == MAX_LINK_HOPS
            || (hops > 0 && key.is_stuck())
        {
            return Some(key);
        }
        // Inspect parents first so read_link never traverses an unclassified link.
        let ancestors: Vec<_> = path
            .ancestors()
            .filter(|p| p.file_name().is_some())
            .collect();
        let mut next = None;
        for prefix in ancestors.into_iter().rev() {
            if Instant::now() >= expires {
                return None;
            }
            if let Ok(target) = std::fs::read_link(prefix) {
                let suffix = path.strip_prefix(prefix).ok()?;
                let parent = prefix.parent().unwrap_or(Path::new(""));
                next = Some(lexical(&parent.join(target).join(suffix)));
                break;
            }
        }
        let Some(next) = next else { return Some(key) };
        path = next;
    }
    None
}

impl ProbeKey {
    fn lexical(path: &Path, body: &str) -> Self {
        if iomount::is_remote(path, body) {
            return Self::Mount(iomount::mount_key(path, body));
        }
        Self::Local(local_directory(&lexical(path)))
    }

    fn probes(&self) -> &'static ProbeTable {
        match self {
            Self::Mount(_) => &REMOTE_PROBES,
            Self::Local(_) => &LOCAL_PROBES,
        }
    }

    fn stuck_table(&self) -> (&Path, Option<&'static StuckTable>) {
        match self {
            Self::Mount(mount) => (mount, None),
            Self::Local(parent) => (parent, Some(&STUCK_LOCAL)),
        }
    }

    fn is_stuck(&self) -> bool {
        let (path, table) = self.stuck_table();
        match table {
            None => iomount::is_stuck(path, iomount::STUCK_TTL),
            Some(table) => table.lock().is_ok_and(|stuck| {
                stuck
                    .get(path)
                    .is_some_and(|marked| marked.elapsed() < iomount::STUCK_TTL)
            }),
        }
    }

    fn mark_stuck(&self) {
        let (path, table) = self.stuck_table();
        match table {
            None => iomount::mark_stuck(path),
            Some(table) => {
                if let Ok(mut stuck) = table.lock() {
                    stuck.retain(|_, marked| marked.elapsed() < iomount::STUCK_TTL);
                    stuck.insert(path.to_owned(), Instant::now());
                }
            }
        }
    }
}

// A permit stays with the syscall after its waiter times out.
struct ProbePermit(ProbeKey);

impl ProbePermit {
    fn take(key: ProbeKey) -> Option<Self> {
        let mut probes = key.probes().lock().ok()?;
        if !probes.contains_key(&key) && probes.len() >= PROBE_KEYS {
            return None;
        }
        let active = probes.entry(key.clone()).or_default();
        if *active >= PROBES_PER_KEY {
            return None;
        }
        *active += 1;
        Some(Self(key))
    }
}

impl Drop for ProbePermit {
    fn drop(&mut self) {
        if let Ok(mut probes) = self.0.probes().lock() {
            if let Some(active) = probes.get_mut(&self.0) {
                *active -= 1;
                if *active == 0 {
                    probes.remove(&self.0);
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "metareq_worker_tests.rs"]
mod tests;
