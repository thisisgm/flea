use super::*;
use crate::backend::{iomount, run::mailbox::Worker};
use std::{
    collections::HashMap,
    path::{Component, PathBuf},
    sync::{mpsc, LazyLock, Mutex},
    time::{Duration, Instant},
};

const QUEUE: usize = 8;
const PROBES_PER_KEY: usize = 2;
const PROBE_KEYS: usize = 32;
type Probe = (Job, ProbeKey);

#[derive(Default)]
pub(in crate::backend) struct Workers {
    local: Option<Worker<Probe>>,
    remote: Option<Worker<Probe>>,
}

impl Workers {
    pub(in crate::backend) fn submit(&mut self, slot: Option<&'static str>, job: Job) {
        let Some(body) = job.mountinfo() else {
            job.unavailable();
            return;
        };
        let key = ProbeKey::for_path(&job.path, &body);
        let lane = match &key {
            ProbeKey::Mount(_) => &mut self.remote,
            ProbeKey::Local(_) | ProbeKey::LinkTarget(_) => &mut self.local,
        };
        let worker = lane.get_or_insert_with(|| {
            Worker::start(QUEUE, |(job, key): Probe| {
                job.run_with(key, iomount::CALL_DEADLINE, read);
            })
        });
        if let Ok(Some((job, _))) | Err((job, _)) = worker.submit(slot, (job, key)) {
            job.unavailable();
        }
    }

    #[cfg(test)]
    pub(in crate::backend) fn test_park_local(&mut self, park: impl Fn() + Send + 'static) {
        self.local = Some(Worker::start(QUEUE, move |(job, key): Probe| {
            park();
            job.run_with(key, iomount::CALL_DEADLINE, read);
        }));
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
        let key = ProbeKey::for_path(&self.path, &body);
        self.run_with(key, iomount::CALL_DEADLINE, read);
    }

    fn run_with(
        self,
        key: ProbeKey,
        deadline: Duration,
        read: impl FnOnce(&Path, bool, bool, Option<&Formats>) -> Meta + Send + 'static,
    ) {
        if key.is_stuck() {
            self.unavailable();
            return;
        }
        let Some(permit) = ProbePermit::take(key.clone()) else {
            self.unavailable();
            return;
        };
        let path = self.path.clone();
        let archive = self.archive.clone();
        let (text, media) = (self.text, self.media);
        let (send, receive) = mpsc::channel();
        // Only the mailbox waiter can reply, even if a timed-out syscall eventually returns.
        let started = std::thread::Builder::new().spawn(move || {
            let meta = read(&path, text, media, archive.as_deref());
            drop(permit);
            let _ = send.send(meta);
        });
        if started.is_err() {
            self.unavailable();
            return;
        }
        let result = receive.recv_timeout(deadline);
        drop(receive);
        match result {
            Ok(meta) => {
                if let ProbeKey::Mount(mount) = &key {
                    iomount::clear_stuck(mount);
                }
                self.reply(&meta);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                key.mark_stuck();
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
    LinkTarget(PathBuf),
}

type ProbeTable = Mutex<HashMap<ProbeKey, usize>>;
type StuckTable = Mutex<HashMap<PathBuf, Instant>>;
static LOCAL_PROBES: LazyLock<ProbeTable> = LazyLock::new(|| Mutex::new(HashMap::new()));
static REMOTE_PROBES: LazyLock<ProbeTable> = LazyLock::new(|| Mutex::new(HashMap::new()));
static STUCK_LOCAL: LazyLock<StuckTable> = LazyLock::new(|| Mutex::new(HashMap::new()));
static STUCK_LINK_TARGETS: LazyLock<StuckTable> = LazyLock::new(|| Mutex::new(HashMap::new()));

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

fn lexical_parent(path: &Path) -> PathBuf {
    let parent = lexical(path.parent().unwrap_or(path));
    if parent.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        parent
    }
}

impl ProbeKey {
    fn for_path(path: &Path, body: &str) -> Self {
        if iomount::is_remote(path, body) {
            return Self::Mount(iomount::mount_key(path, body));
        }
        // Read the local link itself and classify its target without following it.
        let Ok(target) = std::fs::read_link(path) else {
            return Self::Local(lexical_parent(path));
        };
        let resolved = lexical(&path.parent().unwrap_or(Path::new(".")).join(target));
        if iomount::is_remote(&resolved, body) {
            Self::Mount(iomount::mount_key(&resolved, body))
        } else {
            Self::LinkTarget(lexical_parent(&resolved))
        }
    }

    fn probes(&self) -> &'static ProbeTable {
        match self {
            Self::Mount(_) => &REMOTE_PROBES,
            Self::Local(_) | Self::LinkTarget(_) => &LOCAL_PROBES,
        }
    }

    fn stuck_table(&self) -> (&Path, Option<&'static StuckTable>) {
        match self {
            Self::Mount(mount) => (mount, None),
            Self::Local(parent) => (parent, Some(&STUCK_LOCAL)),
            Self::LinkTarget(parent) => (parent, Some(&STUCK_LINK_TARGETS)),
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
