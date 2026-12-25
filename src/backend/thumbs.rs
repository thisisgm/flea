use crate::backend::aliases::Aliases;
use crate::backend::sandbox;
#[cfg(test)]
use crate::backend::thumbcache::uri_for;
use crate::backend::thumbcache::Cache;
use crate::backend::thumbreq::identity;
use crate::backend::thumbspec::Thumbnailers;
use crate::backend::thumbwrite::{exclusive_temp, write_marker};
use crate::backend::workerlink::{worker_shape, WorkerLink};
#[cfg(test)]
use crate::backend::{child::Ran, imgthumb::handoff::image_route};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, LazyLock, Mutex};
use std::time::{Duration, Instant};

#[path = "thumbs_run.rs"]
mod run;
pub(crate) use run::{discard, publish, publish_if, records_marker, run_job, run_one, wrote_something};
#[cfg(test)]
pub(crate) use run::{input_for, run_one_in};

#[cfg(test)]
#[path = "thumbs_model_queue_tests.rs"]
mod model_queue_tests;

#[path = "thumbsource.rs"]
pub(crate) mod source;

#[path = "thumbs_model.rs"]
pub(crate) mod model;

const MODEL_WORKERS: usize = 2;

// A viewport holds about 35 rows, so a queue twice that absorbs one fast scroll without unbounded growth.
pub const MAX_QUEUE: usize = 70;
// The freedesktop "large" size, which is what this box's cache holds.
pub const THUMB_SIZE: u32 = 256;
// A decoder that has not answered in this long is hung, and a hung child starves the pool.
pub(crate) const JOB_TIMEOUT: Duration = Duration::from_secs(20);

pub struct Job {
    pub replies: Option<super::thumbreq::identity::Shared>,
    pub path: PathBuf,
    pub mtime: i64,
    // The submitted Reviewed identity for Trash; unknown listing and shelf identities stay None.
    pub trash_identity: Option<String>,
    pub mime: String,
    // None unless FLEA_THUMB_TRACE is set, so an untraced job carries no marks; see AGENTS.md "Thumbnail trace".
    pub trace: Option<Trace>,
}

// Every mark is a delta from the one Instant taken at submit, so the four durations sum to the job's whole life.
pub struct Trace {
    pub row: usize,
    // Jobs still queued immediately after this job is popped.
    pub depth: usize,
    pub at: Instant,
    pub popped: Duration,
    pub spawned: Duration,
    pub exited: Duration,
}

// The environment is read once for the process, because the queue path must not pay a lookup per row.
pub fn trace(row: usize) -> Option<Trace> {
    static ON: LazyLock<bool> =
        LazyLock::new(|| std::env::var_os("FLEA_THUMB_TRACE").is_some_and(|v| !v.is_empty()));
    if !*ON {
        return None;
    }
    let zero = Duration::ZERO;
    Some(Trace {
        row,
        depth: 0,
        at: Instant::now(),
        popped: zero,
        spawned: zero,
        exited: zero,
    })
}

pub enum Outcome {
    Ready(PathBuf),
    Failed,
    Cancelled,
}

pub struct Done {
    pub replies: Option<super::thumbreq::identity::Shared>,
    pub path: PathBuf,
    pub mtime: i64,
    pub trash_identity: Option<String>,
    pub result: Outcome,
    pub ms: f64,
    pub trace: Option<Trace>,
}

// Parsed once by the caller and shared from here, so no pool thread reads these files again; the shelf's single job has no pool and so no worker.
pub(crate) struct Tables {
    pub aliases: Arc<Aliases>,
    pub specs: Arc<Thumbnailers>,
    pub cache: Cache,
    pub worker: Option<WorkerLink>,
}

type Shared = Arc<(Mutex<VecDeque<Job>>, Condvar)>;

pub struct Pool {
    inner: Shared,
    // Set under the queue lock to have one idle worker start the video worker process.
    warm: Arc<AtomicBool>,
    startup: super::lazy::Lazy<()>,
}

impl Pool {
    // The cache root and both tables are the caller's, so tests share parsed tables without writing into the operator's cache.
    #[cfg(test)]
    pub fn new(
        workers: usize,
        results: Sender<Done>,
        root: PathBuf,
        aliases: Arc<Aliases>,
        specs: Arc<Thumbnailers>,
    ) -> Pool {
        Pool::start(
            workers,
            results,
            Tables {
                aliases,
                specs,
                cache: Cache::at(root),
                worker: Some(WorkerLink::new()),
            },
        )
    }

    #[cfg(test)]
    fn start(workers: usize, results: Sender<Done>, tables: Tables) -> Pool {
        Pool::sharing(workers, results, Arc::new(tables))
    }

    // Test-only: the caller keeps its own handle on the tables, so it can hold the worker link's lock while a job is taken.
    #[cfg(test)]
    pub(crate) fn sharing(workers: usize, results: Sender<Done>, tables: Arc<Tables>) -> Pool {
        let inner: Shared = Arc::new((Mutex::new(VecDeque::new()), Condvar::new()));
        let warm = Arc::default();
        Self::start_workers(&inner, &warm, workers, results, tables);
        Pool {
            inner,
            warm,
            startup: ().into(),
        }
    }

    fn start_workers(
        inner: &Shared,
        warm: &Arc<AtomicBool>,
        workers: usize,
        results: Sender<Done>,
        tables: Arc<Tables>,
    ) {
        for index in 0..workers.max(1) {
            let (inner, warm) = (Arc::clone(inner), Arc::clone(warm));
            let (tables, results) = (Arc::clone(&tables), results.clone());
            std::thread::spawn(move || {
                worker(inner, &warm, results, tables, index < MODEL_WORKERS)
            });
        }
    }

    // Tables and workers are demanded only by the first uncached thumbnail job.
    pub(crate) fn lazy(
        workers: fn() -> usize,
        tables: &super::state::Tables,
        root: PathBuf,
        events: super::events::Sender<super::events::Event>,
    ) -> Pool {
        let inner: Shared = Arc::new((Mutex::new(VecDeque::new()), Condvar::new()));
        let shared = Arc::clone(&inner);
        let warm = Arc::new(AtomicBool::new(false));
        let asked = Arc::clone(&warm);
        let (aliases, specs) = (tables.aliases.clone(), tables.thumbs.clone());
        let startup = super::lazy::Lazy::new(move || {
            let (results, done) = std::sync::mpsc::channel();
            super::events::spawn_forwarder(done, events);
            if !sandbox::available() {
                eprintln!("flea: thumbnails are disabled, bwrap or prlimit is not on PATH");
            }
            let tables = Tables {
                aliases: Arc::clone(&aliases),
                specs: Arc::clone(&specs),
                cache: Cache::at(root),
                worker: Some(WorkerLink::new()),
            };
            Self::start_workers(&shared, &asked, workers(), results, Arc::new(tables));
        });
        Pool {
            inner,
            warm,
            startup,
        }
    }

    // A pool thread starts the process, because bwrap's --die-with-parent follows the thread that spawned it.
    pub(crate) fn warm_video(&self) {
        let _ = &*self.startup;
        let (lock, cv) = &*self.inner;
        let _queue = lock.lock().unwrap();
        self.warm.store(true, Ordering::Relaxed);
        cv.notify_one();
    }

    // Returns the jobs it dropped to make room, so a caller can unmap and answer the rows that will now never report.
    pub fn submit(&self, job: Job) -> Vec<Job> {
        let _ = &*self.startup;
        let (lock, cv) = &*self.inner;
        let mut q = lock.lock().unwrap();
        let mut dropped = Vec::new();
        while q.len() >= MAX_QUEUE {
            match q.pop_front() {
                Some(j) => dropped.push(j),
                None => break,
            }
        }
        let native_model = job.mime == model::MIME;
        q.push_back(job);
        if native_model {
            cv.notify_all();
        } else {
            cv.notify_one();
        }
        dropped
    }

    // Oldest first: a client asks for the rows it shows from the top and cancels the ones that leave.
    fn take(queue: &mut VecDeque<Job>, model_worker: bool) -> Option<Job> {
        let index = queue
            .iter()
            .position(|job| model_worker || job.mime != model::MIME)?;
        queue.remove(index)
    }

    // Returns the queued jobs it removed; a job already inside a worker is never one of them and still reports.
    pub fn cancel(&self, path: &Path, trash_identity: Option<&str>) -> Vec<Job> {
        let (lock, _cv) = &*self.inner;
        let mut q = lock.lock().unwrap();
        let (dropped, kept): (Vec<Job>, Vec<Job>) = q
            .drain(..)
            .partition(|j| j.path == path && j.trash_identity.as_deref() == trash_identity);
        *q = kept.into();
        dropped
    }

    // Ordinary cancellation follows queued job identities, including jobs whose row mapping was already consumed.
    pub fn cancel_listing(&self) -> Vec<Job> {
        let (lock, _cv) = &*self.inner;
        let mut q = lock.lock().unwrap();
        let (dropped, kept): (Vec<Job>, Vec<Job>) =
            q.drain(..).partition(|j| j.trash_identity.is_none());
        *q = kept.into();
        dropped
    }

    // Taken and cleared under one lock, because a caller that read the queue first could race a worker's own pop.
    pub fn cancel_all(&self) -> Vec<Job> {
        let (lock, _cv) = &*self.inner;
        let mut q = lock.lock().unwrap();
        q.drain(..).collect()
    }

    // Test-only: a pool that starts no worker, so a request-policy test reads back exactly what it queued and a drain waits out its limit; a harness that needs jobs run attaches its own worker to `inner`.
    #[cfg(test)]
    pub(crate) fn idle() -> Pool {
        Pool {
            inner: Arc::new((Mutex::new(VecDeque::new()), Condvar::new())),
            warm: Arc::default(),
            startup: ().into(),
        }
    }

    // Jobs no worker has taken yet; the request policy reads it to see how many more the queue holds.
    pub fn pending(&self) -> usize {
        let (lock, _cv) = &*self.inner;
        lock.lock().unwrap().len()
    }
}

fn worker(
    inner: Shared,
    warm: &AtomicBool,
    results: Sender<Done>,
    tables: Arc<Tables>,
    model_worker: bool,
) {
    loop {
        let mut job = {
            let (lock, cv) = &*inner;
            let mut q = lock.lock().unwrap();
            let mut job = loop {
                if let Some(job) = Pool::take(&mut q, model_worker) {
                    break job;
                }
                if warm.swap(false, Ordering::Relaxed) {
                    drop(q);
                    if let Some(video) = &tables.worker {
                        video.warm();
                    }
                    q = lock.lock().unwrap();
                    continue;
                }
                q = cv.wait(q).unwrap();
            };
            if let Some(t) = job.trace.as_mut() {
                t.depth = q.len();
                t.popped = t.at.elapsed();
            }
            if tables.worker.as_ref().is_some_and(WorkerLink::may_accept)
                && tables
                    .specs
                    .for_mime(&job.mime, &tables.aliases)
                    .and_then(worker_shape)
                    .is_some()
                && let Some(shared) = &job.replies
            {
                identity::begin_video(shared);
            }
            job
        };
        let started = Instant::now();
        let outcome = run_job(&tables, &mut job);
        let outcome = if job.replies.as_ref().is_some_and(identity::finish_video) {
            Outcome::Cancelled
        } else {
            outcome
        };
        let ms = started.elapsed().as_secs_f64() * 1000.0;
        if results
            .send(Done {
                replies: job.replies,
                path: job.path,
                mtime: job.mtime,
                trash_identity: job.trash_identity,
                result: outcome,
                ms,
                trace: job.trace,
            })
            .is_err()
        {
            return;
        }
    }
}

pub(crate) fn record_failure(cache: &Cache, uri: &str, mtime: i64, table: &str) {
    record_failure_for(cache, uri, mtime, table, None);
}

pub(crate) fn record_failure_for(
    cache: &Cache,
    uri: &str,
    mtime: i64,
    table: &str,
    identity: Option<&str>,
) {
    record_failure_if(cache, uri, mtime, table, identity, || true);
}

pub(crate) fn record_failure_if(
    cache: &Cache,
    uri: &str,
    mtime: i64,
    table: &str,
    identity: Option<&str>,
    current: impl FnOnce() -> bool,
) {
    let path = cache.fail_path_for(uri, identity);
    if crate::cachewrite::require(&path).is_err() {
        return;
    }
    let dir = match path.parent() {
        Some(d) => d.to_path_buf(),
        None => return,
    };
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    if let Some(temp) = exclusive_temp(&dir)
        && (write_marker(&temp, uri, mtime, Some(table)).is_err()
            || !current()
            || std::fs::rename(&temp, &path).is_err())
    {
        let _ = std::fs::remove_file(&temp);
    }
}

#[cfg(test)]
#[path = "thumbs_tests.rs"]
mod tests;
