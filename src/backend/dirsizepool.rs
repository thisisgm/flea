// Idle threads share a queue. Walk start times cover work inside the filesystem only.
use super::Done;
use crate::backend::dirsize;
use crate::backend::dirsizewatch::Pins;
use crate::backend::events::{self, Event};
use crate::backend::proto::dircount::{self, CachedCount, DirSizeMode};
use foldhash::{HashMap, HashMapExt};
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    mpsc::{channel, Receiver, Sender},
    Arc, Condvar, Mutex,
};
use std::time::{Duration, Instant};

pub(super) struct Job {
    pub id: u64,
    pub row: usize,
    pub mode: DirSizeMode,
    pub path: PathBuf,
    pub mount: PathBuf,
    pub limit: usize,
    pub stopped: Arc<AtomicBool>,
    pub seed: Option<Pins>,
    pub cached_count: Option<CachedCount>,
}

pub(super) type Walk = dyn Fn(&Path, Option<Pins>, &(dyn Fn() -> bool + Sync)) -> (dirsize::DirSize, Pins)
    + Send
    + Sync;

#[derive(Default)]
struct WatchState {
    closed: bool,
    armed: bool,
}

pub(super) struct Pool {
    tx: Sender<Job>,
    rx: Arc<Mutex<Receiver<Job>>>,
    pub(super) started: Arc<Mutex<HashMap<u64, Instant>>>,
    live: Arc<AtomicUsize>,
    watch: Arc<(Mutex<WatchState>, Condvar)>,
}

impl Pool {
    pub(super) fn new() -> Self {
        let (tx, rx) = channel();
        Self {
            tx,
            rx: Arc::new(Mutex::new(rx)),
            started: Arc::new(Mutex::new(HashMap::new())),
            live: Arc::new(AtomicUsize::new(0)),
            watch: Arc::new((Mutex::new(WatchState::default()), Condvar::new())),
        }
    }

    pub(super) fn take_overdue(&self, limit: Duration) -> Vec<u64> {
        let mut started = self.started.lock().unwrap_or_else(|p| p.into_inner());
        let overdue: Vec<u64> = started
            .iter()
            .filter_map(|(&id, start)| (start.elapsed() >= limit).then_some(id))
            .collect();
        for &id in &overdue {
            started.remove(&id);
        }
        overdue
    }

    pub(super) fn send(&self, job: Job) {
        let _ = self.tx.send(job);
    }

    fn arm_watchdog(&self, limit: Duration, events: &events::Sender<Event>) {
        let (lock, cvar) = &*self.watch;
        let mut state = lock.lock().unwrap_or_else(|p| p.into_inner());
        if state.armed || state.closed {
            cvar.notify_one();
            return;
        }
        state.armed = true;
        drop(state);
        let started = self.started.clone();
        let watch = self.watch.clone();
        let events = events.clone();
        let _ = std::thread::Builder::new()
            .name("flea-dirsize-watch".into())
            .spawn(move || {
                let (lock, cvar) = &*watch;
                let mut state = lock.lock().unwrap_or_else(|p| p.into_inner());
                loop {
                    if state.closed {
                        break;
                    }
                    let earliest = started
                        .lock()
                        .unwrap_or_else(|p| p.into_inner())
                        .values()
                        .copied()
                        .min();
                    let Some(earliest) = earliest else {
                        state = cvar.wait(state).unwrap_or_else(|p| p.into_inner());
                        continue;
                    };
                    let remaining = limit.saturating_sub(earliest.elapsed());
                    if remaining.is_zero() {
                        drop(state);
                        if events.send(Event::DirSize(Done::wake())).is_err() {
                            break;
                        }
                        state = lock.lock().unwrap_or_else(|p| p.into_inner());
                        if state.closed {
                            break;
                        }
                        let (next, _) = cvar
                            .wait_timeout(state, limit.min(Duration::from_millis(50)))
                            .unwrap_or_else(|p| p.into_inner());
                        state = next;
                    } else {
                        let (next, _) = cvar
                            .wait_timeout(state, remaining)
                            .unwrap_or_else(|p| p.into_inner());
                        state = next;
                    }
                }
            });
    }

    pub(super) fn ensure(
        &self,
        count: usize,
        limit: Duration,
        events: &events::Sender<Event>,
        walk: &Arc<Walk>,
    ) -> bool {
        self.arm_watchdog(limit, events);
        if self.live.load(Ordering::Relaxed) >= count {
            return true;
        }
        let (rx, started, watch, events, walk) = (
            self.rx.clone(),
            self.started.clone(),
            self.watch.clone(),
            events.clone(),
            walk.clone(),
        );
        self.live.fetch_add(1, Ordering::Relaxed);
        let live = Live(self.live.clone());
        std::thread::Builder::new()
            .name("flea-dirsize".into())
            .spawn(move || {
                let _live = live;
                loop {
                    let job = rx.lock().unwrap_or_else(|p| p.into_inner()).recv();
                    let Ok(job) = job else { break };
                    if events
                        .send(Event::DirSize(run(job, &*walk, &started, &watch)))
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .is_ok()
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.watch;
        lock.lock().unwrap_or_else(|p| p.into_inner()).closed = true;
        cvar.notify_all();
    }
}

struct Live(Arc<AtomicUsize>);

impl Drop for Live {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

fn notify_watch(watch: &(Mutex<WatchState>, Condvar)) {
    let _guard = watch.0.lock().unwrap_or_else(|p| p.into_inner());
    watch.1.notify_one();
}

fn run(
    job: Job,
    walk: &Walk,
    started: &Mutex<HashMap<u64, Instant>>,
    watch: &(Mutex<WatchState>, Condvar),
) -> Done {
    let stopped = || job.stopped.load(Ordering::Relaxed);
    let start = Instant::now();
    started
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .insert(job.id, start);
    notify_watch(watch);
    let (result, pins, count_stamp) = if stopped() {
        (
            dirsize::DirSize {
                bytes: 0,
                partial: true,
            },
            Pins::default(),
            None,
        )
    } else {
        match job.mode {
            DirSizeMode::Size => {
                let (result, pins) = walk(&job.path, job.seed, &stopped);
                (result, pins, None)
            }
            DirSizeMode::Items { hidden } => {
                let deadline = start + Duration::from_millis(dirsize::DEADLINE_MS);
                let (count, stamp) = dircount::count_or_verify_cached(
                    &job.path,
                    hidden,
                    job.cached_count,
                    deadline,
                    &stopped,
                );
                (count.into_dirsize(), Pins::default(), stamp)
            }
        }
    };
    started
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .remove(&job.id);
    notify_watch(watch);
    Done {
        id: job.id,
        row: job.row,
        mode: job.mode,
        result,
        ms: start.elapsed().as_secs_f64() * 1000.0,
        pins,
        count_stamp,
    }
}

#[cfg(test)]
#[path = "dirsizepool_tests.rs"]
mod tests;
