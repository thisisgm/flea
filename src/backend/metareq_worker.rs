use super::*;
use crate::backend::{iomount, run::mailbox::Worker};
use std::{path::PathBuf, sync::atomic::AtomicUsize};

const QUEUE: usize = 8;
const MAX_REMOTE_PROBES: usize = 2;
static REMOTE_PROBES: AtomicUsize = AtomicUsize::new(0);

#[derive(Default)]
pub(in crate::backend) struct Workers {
    local: Option<Worker<Job>>,
    remote: Option<Worker<Job>>,
}

impl Workers {
    pub(in crate::backend) fn submit(&mut self, slot: Option<&'static str>, job: Job) {
        let Ok(body) = iomount::mountinfo() else {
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
}

pub(in crate::backend) struct Job {
    pub path: PathBuf,
    pub row: usize,
    pub text: bool,
    pub media: bool,
    pub archive: Option<Arc<Formats>>,
    pub token: usize,
    pub tx: std::sync::mpsc::Sender<OpMsg>,
}

impl Job {
    pub(in crate::backend) fn run(self) {
        let meta = iomount::mountinfo()
            .ok()
            .and_then(|body| self.probe(&body, read));
        match meta {
            Some(meta) => self.reply(&meta),
            None => self.unavailable(),
        }
    }

    fn probe(
        &self,
        body: &str,
        read: impl FnOnce(&Path, bool, bool, Option<&Formats>) -> Meta + Send + 'static,
    ) -> Option<Meta> {
        let path = self.path.clone();
        let archive = self.archive.clone();
        let (text, media) = (self.text, self.media);
        let read = move || read(&path, text, media, archive.as_deref());
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            if iomount::is_remote(&self.path, body) {
                let permit = RemoteProbe::take()?;
                iomount::call(&self.path, body, "meta", move || {
                    let _permit = permit;
                    read()
                })
                .ok()
            } else {
                Some(read())
            }
        }));
        result.ok().flatten()
    }

    fn unavailable(self) {
        self.reply(&Meta {
            archive_failed: true,
            lines_failed: true,
            ..Meta::empty()
        });
    }

    fn reply(&self, meta: &Meta) {
        let _ = self.tx.send(OpMsg::Meta {
            line: meta_reply(self.row, meta, self.token),
        });
    }
}

// The remote syscall owns its permit even after the worker stops waiting for it.
struct RemoteProbe;

impl RemoteProbe {
    fn take() -> Option<Self> {
        REMOTE_PROBES
            .try_update(Ordering::AcqRel, Ordering::Acquire, |active| {
                (active < MAX_REMOTE_PROBES).then_some(active + 1)
            })
            .ok()
            .map(|_| Self)
    }
}

impl Drop for RemoteProbe {
    fn drop(&mut self) {
        REMOTE_PROBES.fetch_sub(1, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        backend::testdir::TestDir,
        json::{field_bool, field_usize},
    };
    use std::{
        sync::mpsc::{self, Receiver, Sender},
        time::Duration,
    };

    const WAIT: Duration = Duration::from_secs(3);

    fn job(path: &Path, token: usize, tx: &Sender<OpMsg>) -> Job {
        Job {
            path: path.to_owned(),
            token,
            row: 4,
            text: true,
            media: false,
            archive: None,
            tx: tx.clone(),
        }
    }

    fn reply(rx: &Receiver<OpMsg>) -> String {
        let OpMsg::Meta { line } = rx.recv_timeout(WAIT).expect("one meta reply") else {
            panic!("expected metadata");
        };
        line
    }

    #[test]
    fn both_preview_consumers_get_live_tokens_in_either_submit_order() {
        let dir = TestDir::new("meta-consumers");
        let file = dir.file("file.txt", "one\n");
        for slots in [["columns", "quickLook"], ["quickLook", "columns"]] {
            let (tx, rx) = mpsc::channel();
            let (started, parked) = mpsc::channel();
            let (release, blocked) = mpsc::channel();
            let mut workers = Workers {
                local: Some(Worker::start(QUEUE, move |job: Job| {
                    if job.token == 0 {
                        started.send(()).unwrap();
                        blocked.recv_timeout(WAIT).unwrap();
                    }
                    job.run();
                })),
                ..Default::default()
            };
            workers.submit(None, job(&file, 0, &tx));
            parked.recv_timeout(WAIT).unwrap();
            workers.submit(Some(slots[0]), job(&file, 1, &tx));
            workers.submit(Some(slots[1]), job(&file, 2, &tx));
            workers.submit(Some(slots[0]), job(&file, 3, &tx));
            let superseded = reply(&rx);
            assert_eq!(field_usize(&superseded, "token"), Some(1));
            assert!(field_bool(&superseded, "lfailed"));
            release.send(()).unwrap();
            for token in [0, 2, 3] {
                let line = reply(&rx);
                assert_eq!(field_usize(&line, "token"), Some(token));
                assert_eq!(field_usize(&line, "lines"), Some(1));
                assert!(!field_bool(&line, "lfailed"));
            }
        }
    }

    #[test]
    fn metadata_returns_failure_flags_if_the_worker_is_unavailable() {
        let dir = TestDir::new("meta-unavailable");
        let (tx, rx) = mpsc::channel();
        let mut workers = Workers {
            local: Some(Worker::unavailable(QUEUE)),
            ..Default::default()
        };
        workers.submit(
            Some("columns"),
            job(&dir.file("file.txt", "one\n"), 13, &tx),
        );
        let line = reply(&rx);
        assert_eq!(field_usize(&line, "row"), Some(4));
        assert_eq!(field_usize(&line, "token"), Some(13));
        assert!(field_bool(&line, "lfailed"));
        assert!(field_bool(&line, "afailed"));
    }

    #[test]
    fn a_parked_remote_probe_does_not_delay_local_metadata() {
        let dir = TestDir::new("meta-remote");
        let remote = dir.dir("remote");
        let file = dir.file("local.txt", "one\n");
        let body = format!(
            "1 0 8:1 / / rw - ext4 /dev/a rw\n2 1 0:2 / {} rw - fuse.sshfs sshfs rw\n",
            remote.display()
        );
        let (tx, rx) = mpsc::channel();
        let (started, parked) = mpsc::channel();
        let (release, blocked) = mpsc::channel();
        let fixture = std::sync::Mutex::new(Some((started, blocked)));
        let remote_body = body.clone();
        let mut workers = Workers {
            remote: Some(Worker::start(QUEUE, move |job: Job| {
                let (started, blocked) = fixture.lock().unwrap().take().unwrap();
                let meta = job
                    .probe(&remote_body, move |_, _, _, _| {
                        started.send(()).unwrap();
                        blocked.recv_timeout(WAIT).unwrap();
                        Meta::empty()
                    })
                    .unwrap();
                job.reply(&meta);
            })),
            ..Default::default()
        };
        let _table = iomount::test_hold_body(body);
        workers.submit(Some("columns"), job(&remote.join("file.txt"), 1, &tx));
        parked.recv_timeout(WAIT).unwrap();
        workers.submit(Some("columns"), job(&file, 2, &tx));
        let local = reply(&rx);
        assert_eq!(field_usize(&local, "token"), Some(2));
        assert_eq!(field_usize(&local, "lines"), Some(1));
        release.send(()).unwrap();
        assert_eq!(field_usize(&reply(&rx), "token"), Some(1));
    }
}
