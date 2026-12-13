use super::*;
use crate::backend::{iomount, run::mailbox::Worker};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{mpsc, LazyLock, Mutex},
    time::Duration,
};

const QUEUE: usize = 8;
const PROBES_PER_KEY: usize = 2;
const MOUNT_KEYS: usize = 32;

#[derive(Default)]
pub(in crate::backend) struct Workers {
    local: Option<Worker<Job>>,
    remote: Option<Worker<Job>>,
}

impl Workers {
    pub(in crate::backend) fn submit(&mut self, slot: Option<&'static str>, job: Job) {
        let Some(body) = job.mountinfo() else {
            job.unavailable();
            return;
        };
        let lane = if iomount::is_remote(&job.path, &body) {
            &mut self.remote
        } else {
            &mut self.local
        };
        let worker = lane.get_or_insert_with(|| Worker::start(QUEUE, Job::run));
        if let Ok(Some(job)) | Err(job) = worker.submit(slot, job) {
            job.unavailable();
        }
    }

    #[cfg(test)]
    pub(in crate::backend) fn test_park_local(&mut self, park: impl Fn() + Send + 'static) {
        self.local = Some(Worker::start(QUEUE, move |job: Job| {
            park();
            job.run();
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

    pub(in crate::backend) fn run(self) {
        let Some(body) = self.mountinfo() else {
            self.unavailable();
            return;
        };
        self.run_with(body, iomount::CALL_DEADLINE, read);
    }

    fn run_with(
        self,
        body: Arc<str>,
        deadline: Duration,
        read: impl FnOnce(&Path, bool, bool, Option<&Formats>) -> Meta + Send + 'static,
    ) {
        let job = self;
        let key = if iomount::is_remote(&job.path, &body) {
            Some(ProbeKey::Mount(iomount::mount_key(&job.path, &body)))
        } else if std::fs::symlink_metadata(&job.path).is_ok_and(|meta| meta.is_symlink()) {
            Some(ProbeKey::Link)
        } else {
            None
        };
        let path = job.path.clone();
        let archive = job.archive.clone();
        let (text, media) = (job.text, job.media);
        let read = move || read(&path, text, media, archive.as_deref());
        let Some(key) = key else {
            match std::panic::catch_unwind(std::panic::AssertUnwindSafe(read)) {
                Ok(meta) => job.reply(&meta),
                Err(_) => job.unavailable(),
            }
            return;
        };
        let Some(permit) = ProbePermit::take(key) else {
            job.unavailable();
            return;
        };
        // Keep the mailbox free while this probe waits for its own deadline.
        let failed_tx = job.tx.clone();
        let (row, token) = (job.row, job.token);
        if std::thread::Builder::new()
            .spawn(move || {
                let is_link = permit.0 == ProbeKey::Link;
                let read = move || permit.read(read);
                let meta = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    if is_link {
                        follow_link(deadline, read)
                    } else {
                        iomount::call_with(
                            &job.path,
                            &body,
                            "meta",
                            deadline,
                            iomount::STUCK_TTL,
                            read,
                        )
                        .ok()
                    }
                }))
                .ok()
                .flatten();
                match meta {
                    Some(meta) => job.reply(&meta),
                    None => job.unavailable(),
                }
            })
            .is_err()
        {
            unavailable_reply(&failed_tx, row, token);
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

fn follow_link(deadline: Duration, read: impl FnOnce() -> Meta + Send + 'static) -> Option<Meta> {
    let (send, receive) = mpsc::channel();
    std::thread::Builder::new()
        .spawn(move || {
            let _ = send.send(read());
        })
        .ok()?;
    receive.recv_timeout(deadline).ok()
}

#[derive(Clone, Eq, Hash, PartialEq)]
enum ProbeKey {
    Mount(PathBuf),
    Link,
}

static PROBES: LazyLock<Mutex<HashMap<ProbeKey, usize>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

// A permit stays with the syscall after its waiter times out.
struct ProbePermit(ProbeKey);

impl ProbePermit {
    fn take(key: ProbeKey) -> Option<Self> {
        let mut probes = PROBES.lock().ok()?;
        if !probes.contains_key(&key)
            && matches!(key, ProbeKey::Mount(_))
            && probes
                .keys()
                .filter(|key| matches!(key, ProbeKey::Mount(_)))
                .count()
                >= MOUNT_KEYS
        {
            return None;
        }
        let active = probes.entry(key.clone()).or_default();
        if *active >= PROBES_PER_KEY {
            return None;
        }
        *active += 1;
        Some(Self(key))
    }

    fn read(self, read: impl FnOnce() -> Meta) -> Meta {
        read()
    }
}

impl Drop for ProbePermit {
    fn drop(&mut self) {
        if let Ok(mut probes) = PROBES.lock() {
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
