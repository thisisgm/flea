//! Bounded row reads and recovery after a server has stopped answering.
use super::super::{remote, statx, NameBuffer, StatDirectory, SLOW_PASS_MS};
use super::recovery::{Fact, Pending, Recovery, Row};
use crate::backend::events::{Event, Sender};
use crate::backend::iomount::{self, CALL_DEADLINE};
use crate::backend::mountinfo::MountTable;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

#[cfg(test)]
pub(super) use super::slots::{servers, wait_for_readers, FIRST_WAIT, SILENT_WAIT};
use super::slots::{went_without, Reader};

static LOOP: OnceLock<Sender<Event>> = OnceLock::new();

pub(in crate::backend) fn tell(events: Sender<Event>) {
    let _ = LOOP.set(events);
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

fn second_look<T: Send>(
    mount: &Path,
    count: usize,
    table: impl FnOnce() -> Option<Arc<MountTable>>,
    row: impl Fn(usize, &mut NameBuffer) -> T + Sync,
) -> Option<(Duration, Vec<Option<T>>)> {
    let table = table()?;
    let path = answer_path(mount, &table)?;
    let progress = Mutex::new(Progress::new());
    let again = |k: usize, buf: &mut NameBuffer| {
        if progress
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .timed_out()
        {
            return None;
        }
        let value = row(k, buf);
        progress
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .beat();
        Some(value)
    };
    let (values, _) = remote::stat_pass_paced(0, count, SLOW_PASS_MS, true, None, again);
    let mut progress = progress
        .into_inner()
        .unwrap_or_else(PoisonError::into_inner);
    if progress.timed_out() || !statx::answers(path) {
        return None;
    }
    progress.beat();
    (!progress.timed_out()).then_some((progress.longest, values))
}

#[cfg(test)]
thread_local! {
    pub(super) static TEST_NOTICES: std::cell::RefCell<Option<Sender<Event>>> = const { std::cell::RefCell::new(None) };
}

pub(super) type Table = Arc<dyn Fn() -> Option<Arc<MountTable>> + Send + Sync>;
type ReadFact = dyn Fn(&StatDirectory<'_>, &mut NameBuffer) -> Fact + Send + Sync;

pub(super) struct Work {
    base: Arc<PathBuf>,
    defer_links: bool,
    read: Box<ReadFact>,
}

pub(super) struct Deferred {
    pub(super) rows: Vec<(Row, Work)>,
    pub(super) events: Sender<Event>,
    pub(super) table: Table,
}

pub(super) fn recover_refused(
    reader: Reader,
    pending: Arc<Pending>,
    jobs: Vec<Option<Work>>,
    table: Table,
) {
    if pending.listing.strong_count() == 0 {
        return;
    }
    let mut dirs = BTreeMap::new();
    for job in jobs.iter().flatten() {
        dirs.entry((job.base.as_path(), job.defer_links))
            .or_insert_with(|| {
                let mut dir = StatDirectory::new(&job.base);
                dir.defer_links = job.defer_links;
                dir
            });
    }
    let read = |k: usize, buf: &mut NameBuffer| {
        let job = jobs[k].as_ref()?;
        Some((job.read)(&dirs[&(job.base.as_path(), job.defer_links)], buf))
    };
    if let Some((gap, values)) = second_look(&reader.mount, jobs.len(), || table(), read) {
        reader.recovered(gap);
        pending.recovered(values.into_iter().map(Option::flatten).collect());
    }
}

type Jobs<J, T> = Vec<(PathBuf, J, T)>;
type MountJobs<J, T> = (Vec<usize>, Vec<(J, T)>);

struct Batch<J, T, F> {
    base: PathBuf,
    defer_links: bool,
    jobs: Vec<(J, T)>,
    one: Arc<F>,
}

impl<J, T, F> Batch<J, T, F>
where
    J: Sync,
    T: Default + PartialEq + Send + Sync + 'static,
    F: Fn(&StatDirectory<'_>, &J, &mut NameBuffer) -> T + Send + Sync,
{
    fn with_rows<R>(
        &self,
        run: impl FnOnce(&(dyn Fn(usize, &mut NameBuffer) -> T + Sync)) -> R,
    ) -> R {
        let mut dir = StatDirectory::new(&self.base);
        dir.defer_links = self.defer_links;
        run(&|k, buf| (self.one)(&dir, &self.jobs[k].0, buf))
    }

    fn pass(&self, pace: &iomount::Pace) -> Vec<T> {
        self.with_rows(|row| {
            remote::stat_pass_paced(0, self.jobs.len(), SLOW_PASS_MS, true, Some(pace), row).0
        })
    }

    fn recover(
        &self,
        reader: Reader,
        pending: Option<&Arc<Pending>>,
        table: impl FnOnce() -> Option<Arc<MountTable>>,
    ) {
        let result = self.with_rows(|row| second_look(&reader.mount, self.jobs.len(), table, row));
        if let Some((gap, values)) = result {
            reader.recovered(gap);
            if let Some(pending) = pending {
                let values = values.into_iter().map(|value| value.map(Fact::new));
                pending.recovered(values.collect());
            }
        }
    }
}

// Each requested row carries the facts the client receives if its server misses the wait.
pub(in crate::backend) fn read<
    J: Send + Sync + 'static,
    T: Clone + Default + PartialEq + Send + Sync + 'static,
>(
    base: &Path,
    listing: Option<&Arc<Recovery>>,
    defer_links: bool,
    jobs: Jobs<J, T>,
    one: impl Fn(&StatDirectory<'_>, &J, &mut NameBuffer) -> T + Send + Sync + 'static,
    path: impl Fn(&J) -> PathBuf + Sync,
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
        let pending = listing.zip(events.as_ref()).map(|(listing, events)| {
            let rows = jobs
                .iter()
                .map(|(job, _)| Row::new::<T>(path(job), defer_links))
                .collect();
            Arc::new(Pending::new(listing, mount.clone(), rows, events.clone()))
        });
        #[cfg(test)]
        let (table, retry_table) = {
            let fixture = fixture.clone();
            let retry = fixture.clone();
            (move || fixture, move || retry.clone())
        };
        #[cfg(not(test))]
        let (table, retry_table) = (|| iomount::mount_table().ok(), || iomount::mount_table().ok());
        let mut jobs = jobs;
        let (reader, wait) = Reader::open(&mount, || {
            let (pending, listing) = pending.as_ref().zip(listing)?;
            pending.deferred(listing, jobs.iter().map(|(_, fallback)| fallback));
            let base = Arc::new(base.to_path_buf());
            let rows = pending.rows.iter().cloned()
                .zip(std::mem::take(&mut jobs))
                .map(|(key, (job, _))| {
                    let one = Arc::clone(&one);
                    let work = Work {
                        base: Arc::clone(&base),
                        defer_links,
                        read: Box::new(move |dir, buf| Fact::new(one(dir, &job, buf))),
                    };
                    (key, work)
                })
                .collect();
            Some((
                listing,
                Deferred {
                    rows,
                    events: events.as_ref()?.clone(),
                    table: Arc::new(retry_table),
                },
            ))
        })?;
        let batch = Arc::new(Batch {
            base: base.to_path_buf(),
            defer_links,
            jobs,
            one: Arc::clone(&one),
        });
        // The late callback waits until the caller has recorded the miss before clearing it.
        let (recorded, missed) = mpsc::channel::<()>();
        let asked = Instant::now();
        let work = Arc::clone(&batch);
        let notice = pending.clone();
        let result = iomount::call_on_mount(
            &mount,
            wait,
            move |pace| (work.pass(pace), reader, work),
            move |(_, reader, work)| {
                let _ = missed.recv();
                work.recover(reader, notice.as_ref(), table);
            },
        );
        match result {
            Ok((rows, reader, _)) => {
                if let Some((pending, listing)) = pending.as_deref().zip(listing) {
                    pending.answered(listing, &rows);
                }
                reader.answered(asked.elapsed(), || {
                    rows.iter()
                        .zip(&batch.jobs)
                        .any(|(row, (_, fallback))| row != fallback)
                });
                Some(rows)
            }
            Err(_) => {
                if let Some((pending, listing)) = pending.as_deref().zip(listing) {
                    pending.missed(listing, batch.jobs.iter().map(|(_, fallback)| fallback));
                }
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
