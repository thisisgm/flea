use super::*;
use crate::backend::{iomount, run::mailbox::Worker};
use std::{
    collections::HashMap,
    io,
    path::PathBuf,
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc, Mutex,
    },
    time::Duration,
};

#[path = "metareq_worker_probe.rs"]
mod probe;
pub(in crate::backend) use probe::{bounded, ProbeKey};
use probe::{bounded_with, Cancel};

#[path = "metareq_worker_resolve.rs"]
mod resolve;
pub(in crate::backend) use resolve::resolve_key;

const QUEUE: usize = 8;
type Probe = (Job, ProbeKey, Option<Cancel>);
type LocalProbe = (Submission, ProbeKey, Arc<str>);

#[cfg_attr(not(test), derive(Default))]
pub(in crate::backend) struct Workers {
    routing: Option<Worker<Submission>>,
    next_order: u64,
    slot_epochs: HashMap<&'static str, Arc<AtomicU64>>,
    #[cfg(test)]
    fixtures: Option<Fixtures>,
}

#[cfg(test)]
impl Default for Workers {
    fn default() -> Self {
        Self::with_fixtures(Fixtures::snapshot())
    }
}

#[cfg(test)]
type MountInfo = Box<dyn Fn() -> io::Result<Arc<str>> + Send>;
#[cfg(test)]
type ReadLink = Arc<dyn Fn(&Path) -> io::Result<PathBuf> + Send + Sync>;

#[cfg(test)]
struct Fixtures {
    local_read: Option<Box<dyn Fn(Probe) + Send>>,
    local_available: bool,
    remote: Option<Worker<Probe>>,
    mountinfo: MountInfo,
    read_link: ReadLink,
    classify_deadline: Duration,
    failed_snapshot: bool,
}

#[cfg(test)]
impl Fixtures {
    fn live() -> Self {
        Self {
            local_read: None,
            local_available: true,
            remote: None,
            mountinfo: Box::new(iomount::mountinfo),
            read_link: Arc::new(|path| std::fs::read_link(path)),
            classify_deadline: iomount::CALL_DEADLINE,
            failed_snapshot: false,
        }
    }

    fn snapshot() -> Self {
        // Existing integration tests set thread-local mount fixtures before creating workers.
        let snapshot = iomount::mountinfo().map_err(|err| err.kind());
        let failed_snapshot = snapshot.is_err();
        Self {
            local_read: None,
            local_available: true,
            remote: None,
            mountinfo: Box::new(move || snapshot.clone().map_err(io::Error::from)),
            read_link: Arc::new(|path| std::fs::read_link(path)),
            classify_deadline: iomount::CALL_DEADLINE,
            failed_snapshot,
        }
    }
}

struct Submission {
    slot: Option<&'static str>,
    job: Job,
    order: u64,
    cancel: Option<Cancel>,
}

#[derive(Default)]
struct RemoteLane {
    worker: Option<Worker<Probe>>,
    newest: HashMap<&'static str, u64>,
}

impl Workers {
    pub(in crate::backend) fn submit(&mut self, slot: Option<&'static str>, job: Job) {
        #[cfg(test)]
        if self.fixtures.as_ref().is_some_and(|f| f.failed_snapshot) {
            // The legacy thread-local failure fixture drops its temporary Workers immediately.
            job.unavailable();
            return;
        }
        let routing = self.routing.get_or_insert_with(|| {
            #[cfg(not(test))]
            let (mountinfo, deadline, remote_fixture) =
                (iomount::mountinfo, iomount::CALL_DEADLINE, None);
            #[cfg(test)]
            let Fixtures {
                local_read,
                local_available,
                remote: remote_fixture,
                mountinfo,
                read_link,
                classify_deadline: deadline,
                ..
            } = self.fixtures.take().unwrap_or_else(Fixtures::live);
            let remote = Arc::new(Mutex::new(RemoteLane {
                worker: remote_fixture,
                ..RemoteLane::default()
            }));
            let local_remote = remote.clone();
            let run_local = move |(submission, key, body): LocalProbe| {
                #[cfg(test)]
                let read_link = {
                    let read_link = read_link.clone();
                    move |path: &Path| read_link(path)
                };
                #[cfg(not(test))]
                let read_link = |path: &Path| std::fs::read_link(path);
                match resolve::classify(submission.job.path.clone(), key, body, deadline, read_link)
                {
                    Some(key @ ProbeKey::Mount(_)) => submit_remote(&local_remote, submission, key),
                    Some(key @ (ProbeKey::Local(_) | ProbeKey::Isolated(_))) => {
                        let probe = (submission.job, key, submission.cancel);
                        #[cfg(test)]
                        if let Some(read) = &local_read {
                            read(probe);
                            return;
                        }
                        read_metadata(probe);
                    }
                    None => submission.job.unavailable(),
                }
            };
            #[cfg(not(test))]
            let local = Worker::start(QUEUE, run_local);
            #[cfg(test)]
            let local = if local_available {
                Worker::start(QUEUE, run_local)
            } else {
                Worker::unavailable(QUEUE)
            };
            Worker::start(2 * QUEUE, move |submission| {
                route(submission, mountinfo(), &local, &remote);
            })
        });
        let order = self.next_order;
        self.next_order += 1;
        let cancel = slot.map(|slot| {
            let latest = Arc::clone(
                self.slot_epochs
                    .entry(slot)
                    .or_insert_with(|| Arc::new(AtomicU64::new(0))),
            );
            latest.store(order, Ordering::Release);
            Cancel::new(latest, order)
        });
        if let Ok(Some(previous)) | Err(previous) = routing.submit(
            slot,
            Submission {
                slot,
                job,
                order,
                cancel,
            },
        ) {
            previous.job.unavailable();
        }
    }

    #[cfg(test)]
    fn with_fixtures(fixtures: Fixtures) -> Self {
        Self {
            routing: None,
            next_order: 0,
            slot_epochs: HashMap::new(),
            fixtures: Some(fixtures),
        }
    }

    #[cfg(test)]
    pub(in crate::backend) fn test_park_local(&mut self, park: impl Fn() + Send + 'static) {
        self.fixtures.get_or_insert_with(Fixtures::live).local_read =
            Some(Box::new(move |probe| {
                park();
                read_metadata(probe);
            }));
    }
}

fn route(
    submission: Submission,
    body: io::Result<Arc<str>>,
    local: &Worker<LocalProbe>,
    remote: &Mutex<RemoteLane>,
) {
    let body = match body {
        Ok(body) => body,
        Err(err) => {
            eprintln!(
                "flea: /proc/self/mountinfo: {err} while reading metadata for {}",
                submission.job.path.display()
            );
            submission.job.unavailable();
            return;
        }
    };
    if let Some(key) = resolve::remote_key(&submission.job.path, &body) {
        submit_remote(remote, submission, key);
        return;
    }
    let key = resolve::local_key(&submission.job.path, &body);
    if let Ok(Some((previous, _, _))) | Err((previous, _, _)) =
        local.submit(submission.slot, (submission, key, body))
    {
        previous.job.unavailable();
    }
}

fn submit_remote(
    remote: &Mutex<RemoteLane>,
    Submission {
        slot,
        job,
        order,
        cancel,
    }: Submission,
    key: ProbeKey,
) {
    let Ok(mut remote) = remote.lock() else {
        job.unavailable();
        return;
    };
    if let Some(slot) = slot {
        // A local classifier can finish after a newer request reaches the remote lane.
        let newest = remote.newest.entry(slot).or_default();
        if order < *newest {
            job.unavailable();
            return;
        }
        *newest = order;
    }
    let worker = remote
        .worker
        .get_or_insert_with(|| Worker::start(QUEUE, read_metadata));
    if let Ok(Some((job, _, _))) | Err((job, _, _)) = worker.submit(slot, (job, key, cancel)) {
        job.unavailable();
    }
}

fn read_metadata((job, key, cancel): Probe) {
    job.run_with_progress(
        key,
        iomount::CALL_DEADLINE,
        iomount::BULK_DEADLINE,
        cancel,
        read_with_progress,
    );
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
        let meta = Meta {
            archive_failed: true,
            lines_failed: true,
            ..Meta::empty()
        };
        self.reply(&meta);
    }

    fn reply(&self, meta: &Meta) {
        let _ = self.tx.send(OpMsg::Meta {
            line: meta_reply(self.row, meta, self.token),
        });
    }

    #[cfg(test)]
    pub(in crate::backend) fn run(self) {
        let deadline = iomount::CALL_DEADLINE;
        let key = iomount::mountinfo().ok().and_then(|body| {
            resolve::remote_key(&self.path, &body).or_else(|| {
                let key = resolve::local_key(&self.path, &body);
                resolve::classify(self.path.clone(), key, body, deadline, |path| {
                    std::fs::read_link(path)
                })
            })
        });
        if let Some(key) = key {
            self.run_with(key, deadline, read);
        } else {
            self.unavailable();
        }
    }

    #[cfg(test)]
    fn run_with(
        self,
        key: ProbeKey,
        deadline: Duration,
        read: impl FnOnce(&Path, bool, bool, Option<&Formats>) -> Meta + Send + 'static,
    ) {
        self.run_with_progress(
            key,
            deadline,
            deadline,
            None,
            move |path, text, media, archive, _| read(path, text, media, archive),
        );
    }

    fn run_with_progress(
        self,
        key: ProbeKey,
        silence: Duration,
        total: Duration,
        cancel: Option<Cancel>,
        read: impl FnOnce(&Path, bool, bool, Option<&Formats>, &mut dyn FnMut() -> bool) -> Meta
            + Send
            + 'static,
    ) {
        let path = self.path.clone();
        let archive = self.archive.clone();
        let (text, media) = (self.text, self.media);
        let meta = bounded_with(key.clone(), silence, total, cancel, move |active| {
            active.check_deadline()?;
            let meta = read(&path, text, media, archive.as_deref(), &mut || {
                active.beat()
            });
            if active.was_aborted() {
                return Ok(None);
            }
            Ok(Some(meta))
        });
        if let Some(meta) = meta {
            if let ProbeKey::Mount(mount) = &key {
                iomount::clear_stuck(mount);
            }
            self.reply(&meta);
        } else {
            self.unavailable();
        }
    }
}

#[cfg(test)]
#[path = "metareq_worker_tests.rs"]
mod tests;
