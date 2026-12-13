use super::*;
use crate::backend::{iomount, run::mailbox::Worker};
use std::{cell::RefCell, io, path::PathBuf, sync::mpsc, time::Duration};

#[path = "metareq_worker_probe.rs"]
mod probe;
use probe::{bounded, ProbeKey};

#[path = "metareq_worker_resolve.rs"]
mod resolve;

const QUEUE: usize = 8;
type Probe = (Job, ProbeKey);

#[cfg_attr(not(test), derive(Default))]
pub(in crate::backend) struct Workers {
    routing: Option<Worker<Submission>>,
    #[cfg(test)]
    fixtures: Option<Fixtures>,
}

#[cfg(test)]
impl Default for Workers {
    fn default() -> Self {
        Self {
            routing: None,
            fixtures: Some(Fixtures::snapshot()),
        }
    }
}

#[cfg(test)]
type MountInfo = Box<dyn Fn() -> io::Result<Arc<str>> + Send>;
#[cfg(test)]
type ReadLink = Arc<dyn Fn(&Path) -> io::Result<PathBuf> + Send + Sync>;

#[cfg(test)]
struct Fixtures {
    lanes: Lanes,
    mountinfo: MountInfo,
    read_link: ReadLink,
    classify_deadline: Duration,
    failed_snapshot: bool,
}

#[cfg(test)]
impl Fixtures {
    fn live() -> Self {
        Self {
            lanes: Lanes::default(),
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
            lanes: Lanes::default(),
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
}

#[derive(Default)]
struct Lanes {
    local: Option<Worker<Probe>>,
    remote: Option<Worker<Probe>>,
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
            let (lanes, mountinfo, deadline) =
                (Lanes::default(), iomount::mountinfo, iomount::CALL_DEADLINE);
            #[cfg(test)]
            let Fixtures {
                lanes,
                mountinfo,
                read_link,
                classify_deadline: deadline,
                ..
            } = self.fixtures.take().unwrap_or_else(Fixtures::live);
            let lanes = RefCell::new(lanes);
            Worker::start(2 * QUEUE, move |submission| {
                #[cfg(test)]
                let read_link = {
                    let read_link = read_link.clone();
                    move |path: &Path| read_link(path)
                };
                #[cfg(not(test))]
                let read_link = |path: &Path| std::fs::read_link(path);
                lanes
                    .borrow_mut()
                    .route(submission, mountinfo(), deadline, read_link);
            })
        });
        if let Ok(Some(previous)) | Err(previous) = routing.submit(slot, Submission { slot, job }) {
            previous.job.unavailable();
        }
    }

    #[cfg(test)]
    pub(in crate::backend) fn test_park_local(&mut self, park: impl Fn() + Send + 'static) {
        self.fixtures.get_or_insert_with(Fixtures::live).lanes.local =
            Some(Worker::start(QUEUE, move |(job, key): Probe| {
                park();
                job.run_with(key, iomount::CALL_DEADLINE, read);
            }));
    }
}

impl Lanes {
    fn route(
        &mut self,
        Submission { slot, job }: Submission,
        body: io::Result<Arc<str>>,
        deadline: Duration,
        read_link: impl Fn(&Path) -> io::Result<PathBuf> + Send + 'static,
    ) {
        let Some(key) = job.classify(body, deadline, read_link) else {
            job.unavailable();
            return;
        };
        let lane = match &key {
            ProbeKey::Mount(_) => &mut self.remote,
            ProbeKey::Local(_) => &mut self.local,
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

    fn classify(
        &self,
        body: io::Result<Arc<str>>,
        deadline: Duration,
        read_link: impl Fn(&Path) -> io::Result<PathBuf> + Send + 'static,
    ) -> Option<ProbeKey> {
        match body {
            Ok(body) => resolve::classify(self.path.clone(), body, deadline, read_link),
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
        let deadline = iomount::CALL_DEADLINE;
        if let Some(key) = self.classify(iomount::mountinfo(), deadline, |path| {
            std::fs::read_link(path)
        }) {
            self.run_with(key, deadline, read);
        } else {
            self.unavailable();
        }
    }

    fn run_with(
        self,
        key: ProbeKey,
        deadline: Duration,
        read: impl FnOnce(&Path, bool, bool, Option<&Formats>) -> Meta + Send + 'static,
    ) {
        let path = self.path.clone();
        let archive = self.archive.clone();
        let (text, media) = (self.text, self.media);
        let meta = bounded(key.clone(), deadline, move |active| {
            active.check_deadline()?;
            Ok(Some(read(&path, text, media, archive.as_deref())))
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
