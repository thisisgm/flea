use super::*;
use crate::backend::{iomount, run::mailbox::Worker};
use std::{
    collections::HashMap,
    path::PathBuf,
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
            ProbeKey::Parent(_) => &mut self.local,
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
    Parent(PathBuf),
}

type ProbeTable = Mutex<HashMap<ProbeKey, usize>>;
static LOCAL_PROBES: LazyLock<ProbeTable> = LazyLock::new(|| Mutex::new(HashMap::new()));
static REMOTE_PROBES: LazyLock<ProbeTable> = LazyLock::new(|| Mutex::new(HashMap::new()));
static STUCK_PARENTS: LazyLock<Mutex<HashMap<PathBuf, Instant>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

impl ProbeKey {
    fn for_path(path: &Path, body: &str) -> Self {
        // Classify lexically so a symlink or a changed parent cannot block either mailbox.
        if iomount::is_remote(path, body) {
            Self::Mount(iomount::mount_key(path, body))
        } else {
            let parent = path.parent().unwrap_or(path);
            let parent = if parent.as_os_str().is_empty() {
                Path::new(".")
            } else {
                parent
            };
            Self::Parent(parent.components().collect())
        }
    }

    fn probes(&self) -> &'static ProbeTable {
        match self {
            Self::Mount(_) => &REMOTE_PROBES,
            Self::Parent(_) => &LOCAL_PROBES,
        }
    }

    fn is_stuck(&self) -> bool {
        match self {
            Self::Mount(mount) => iomount::is_stuck(mount, iomount::STUCK_TTL),
            Self::Parent(parent) => STUCK_PARENTS.lock().is_ok_and(|stuck| {
                stuck
                    .get(parent)
                    .is_some_and(|marked| marked.elapsed() < iomount::STUCK_TTL)
            }),
        }
    }

    fn mark_stuck(&self) {
        match self {
            Self::Mount(mount) => iomount::mark_stuck(mount),
            Self::Parent(parent) => {
                if let Ok(mut stuck) = STUCK_PARENTS.lock() {
                    stuck.retain(|_, marked| marked.elapsed() < iomount::STUCK_TTL);
                    stuck.insert(parent.clone(), Instant::now());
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
