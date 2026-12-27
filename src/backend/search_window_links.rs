// Link targets can block even when their entries and parents are local.
use super::super::{
    listing::Listing,
    meta::{Meta, S_IFLNK, S_IFMT},
    metarow::LinkTarget,
    statx,
};
use std::{
    path::{Path, PathBuf},
    sync::{mpsc, Arc, LazyLock, Mutex, MutexGuard, PoisonError},
    thread::JoinHandle,
    time::{Duration, Instant},
};

const DEADLINE: Duration = Duration::from_millis(50);
const MAX_ACTIVE: usize = 4;
const MAX_TOTAL_THREADS: usize = 16;
static WORKERS: LazyLock<Arc<Pool>> = LazyLock::new(Arc::default);

#[derive(Default)]
struct Pool {
    slots: Mutex<[Slot; MAX_TOTAL_THREADS]>,
}

#[derive(Default)]
struct Slot {
    worker: Option<Worker>,
    // The live probe reserves its path, including after a caller times out.
    target: Option<PathBuf>,
}

struct Worker {
    thread: JoinHandle<()>,
    batch: Arc<()>,
    stalled: bool,
}

impl Pool {
    fn lock(&self) -> MutexGuard<'_, [Slot; MAX_TOTAL_THREADS]> {
        self.slots.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Slot {
    fn active(&self) -> bool {
        self.worker.as_ref().is_some_and(|worker| !worker.stalled)
    }

    fn reap(&mut self) {
        // Keep the slot until the thread has exited, even after its last probe returns.
        if self
            .worker
            .as_ref()
            .is_some_and(|worker| worker.thread.is_finished())
            && let Some(worker) = self.worker.take()
        {
            let _ = worker.thread.join();
            self.target = None;
        }
    }
}

fn target_busy(slots: &[Slot], path: &Path) -> bool {
    slots
        .iter()
        .any(|slot| slot.target.as_deref() == Some(path))
}

type Probe = Arc<dyn Fn(&Path) -> Option<LinkTarget> + Send + Sync>;
#[cfg(test)]
type TestHook = Arc<dyn Fn(&Path) -> bool + Send + Sync>;

fn set_target(meta: &mut Meta, target: Option<LinkTarget>) {
    meta.target_is_dir = target.is_some_and(|target| target.kind == libc::S_IFDIR);
    if let Some(watch) = &mut meta.watch {
        watch.target = target;
    }
}

pub(in crate::backend) fn resolve(base: &Path, listing: &Listing, start: usize, metas: &mut [Meta]) {
    let mut pending: Vec<_> = metas
        .iter()
        .enumerate()
        .filter(|(_, meta)| meta.mode & S_IFMT == S_IFLNK)
        .map(|(offset, _)| (offset, listing.path(base, start + offset)))
        .collect();
    if pending.is_empty() {
        return;
    }

    let probe: Probe = Arc::new(|path| {
        statx::target(path).map(|stat| LinkTarget { dev: stat.dev, ino: stat.ino, kind: stat.mode & S_IFMT })
    });
    let workers = Arc::clone(&WORKERS);
    #[cfg(test)]
    let (probe, workers, window) = TEST_PROBE
        .with(|test| test.borrow().clone())
        .unwrap_or((probe, workers, DEADLINE));
    #[cfg(not(test))]
    let (probe, workers, window) = (probe, workers, DEADLINE);
    #[cfg(not(test))]
    let deadline = Instant::now() + window;
    let batch = Arc::new(());
    let (send, receive) = mpsc::channel();
    #[cfg(test)]
    let gate = Arc::new(StartGate::new());
    #[cfg(test)]
    let mut spawned = 0usize;
    {
        let mut slots = workers.lock();
        slots.iter_mut().for_each(Slot::reap);
        pending.retain(|(_, path)| !target_busy(&slots[..], path));
        let active = slots.iter().filter(|slot| slot.active()).count();
        let mut count = pending.len().min(MAX_ACTIVE - active);
        let pending = Arc::new(Mutex::new(pending.into_iter()));
        for (index, slot) in slots.iter_mut().enumerate() {
            if count == 0 {
                break;
            }
            if slot.worker.is_some() {
                continue;
            }
            let pending = Arc::clone(&pending);
            let send = send.clone();
            let probe = Arc::clone(&probe);
            let workers = Arc::clone(&workers);
            #[cfg(test)]
            let gate = Arc::clone(&gate);
            if let Ok(thread) = std::thread::Builder::new()
                .name("search-link".into())
                .spawn(move || {
                    #[cfg(test)]
                    let mut entered = Some(EnteredGuard(&gate));
                    #[cfg(test)]
                    let mut deadline = None;
                    loop {
                        #[cfg(not(test))]
                        if Instant::now() >= deadline {
                            break;
                        }
                        #[cfg(test)]
                        if entered.is_none() {
                            let d = *deadline.get_or_insert_with(|| gate.deadline());
                            if Instant::now() >= d {
                                break;
                            }
                        }
                        let Some((offset, path)) =
                            pending.lock().ok().and_then(|mut jobs| jobs.next())
                        else {
                            break;
                        };
                        {
                            let mut slots = workers.lock();
                            #[cfg(not(test))]
                            if Instant::now() >= deadline {
                                break;
                            }
                            #[cfg(test)]
                            if let Some(d) = deadline
                                && Instant::now() >= d
                            {
                                break;
                            }
                            if target_busy(&slots[..], &path) {
                                continue;
                            }
                            slots[index].target = Some(path.clone());
                        }
                        #[cfg(test)]
                        drop(entered.take());
                        let target = probe(&path);
                        workers.lock()[index].target = None;
                        if send.send((offset, target)).is_err() {
                            break;
                        }
                    }
                })
            {
                slot.worker = Some(Worker {
                    thread,
                    batch: Arc::clone(&batch),
                    stalled: false,
                });
                #[cfg(test)]
                {
                    spawned += 1;
                }
                count -= 1;
            }
        }
    }
    #[cfg(test)]
    let deadline = gate.release_after(spawned, window);
    drop(send);
    while let Some(remaining) = deadline.checked_duration_since(Instant::now()) {
        let Ok((offset, target)) = receive.recv_timeout(remaining) else {
            break;
        };
        set_target(&mut metas[offset], target);
    }
    #[cfg(test)]
    while let Ok((offset, target)) = receive.try_recv() {
        set_target(&mut metas[offset], target);
    }
    if Instant::now() >= deadline {
        for slot in workers.lock().iter_mut() {
            if slot.target.is_some()
                && let Some(worker) = &mut slot.worker
                && Arc::ptr_eq(&worker.batch, &batch)
            {
                worker.stalled = true;
            }
        }
    }
}

#[cfg(test)]
struct StartGate {
    state: Mutex<(usize, Option<Instant>)>,
    cvar: std::sync::Condvar,
}

#[cfg(test)]
struct EnteredGuard<'a>(&'a StartGate);

#[cfg(test)]
impl Drop for EnteredGuard<'_> {
    fn drop(&mut self) {
        self.0.worker_entered();
    }
}

#[cfg(test)]
impl StartGate {
    fn new() -> Self {
        Self {
            state: Mutex::new((0, None)),
            cvar: std::sync::Condvar::new(),
        }
    }

    fn worker_entered(&self) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.0 += 1;
        self.cvar.notify_all();
    }

    fn deadline(&self) -> Instant {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            if let Some(deadline) = state.1 {
                return deadline;
            }
            state = self
                .cvar
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn release_after(&self, spawned: usize, window: Duration) -> Instant {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let limit = Instant::now() + Duration::from_secs(5);
        while state.0 < spawned {
            let Some(remaining) = limit.checked_duration_since(Instant::now()) else {
                break;
            };
            let (next, _) = self
                .cvar
                .wait_timeout(state, remaining)
                .unwrap_or_else(PoisonError::into_inner);
            state = next;
        }
        let deadline = Instant::now() + window;
        state.1 = Some(deadline);
        self.cvar.notify_all();
        deadline
    }
}

#[cfg(test)]
type TestProbe = (Probe, Arc<Pool>, Duration);

#[cfg(test)]
thread_local! {
    static TEST_PROBE: std::cell::RefCell<Option<TestProbe>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub(crate) fn with_probe<T>(probe: TestHook, run: impl FnOnce() -> T) -> T {
    with_probe_and_deadline(probe, DEADLINE, run)
}

#[cfg(test)]
pub(crate) fn with_probe_and_deadline<T>(
    probe: TestHook,
    deadline: Duration,
    run: impl FnOnce() -> T,
) -> T {
    let probe: Probe = Arc::new(move |path| {
        probe(path).then_some(LinkTarget { dev: 0, ino: 0, kind: libc::S_IFDIR })
    });
    struct Reset(Option<TestProbe>);
    impl Drop for Reset {
        fn drop(&mut self) {
            TEST_PROBE.with(|test| test.replace(self.0.take()));
        }
    }
    let _reset = Reset(TEST_PROBE.with(|test| test.replace(Some((probe, Arc::default(), deadline)))));
    run()
}

#[cfg(test)]
pub(crate) fn with_deadline<T>(deadline: Duration, run: impl FnOnce() -> T) -> T {
    struct Reset(Option<Duration>);
    impl Drop for Reset {
        fn drop(&mut self) {
            if let Some(previous) = self.0.take() {
                TEST_PROBE.with(|test| {
                    if let Some(entry) = test.borrow_mut().as_mut() {
                        entry.2 = previous;
                    }
                });
            }
        }
    }
    let previous = TEST_PROBE.with(|test| {
        test.borrow_mut()
            .as_mut()
            .map(|entry| std::mem::replace(&mut entry.2, deadline))
    });
    let _reset = Reset(previous);
    run()
}

#[cfg(test)]
pub(crate) fn probe_counts() -> (usize, usize, usize) {
    TEST_PROBE.with(|test| {
        let test = test.borrow();
        let (_, workers, _) = test.as_ref().expect("with_probe is active");
        let mut slots = workers.lock();
        slots.iter_mut().for_each(Slot::reap);
        (
            slots.iter().filter(|slot| slot.active()).count(),
            slots
                .iter()
                .filter(|slot| slot.worker.is_some() && !slot.active())
                .count(),
            slots.iter().filter(|slot| slot.target.is_some()).count(),
        )
    })
}

#[cfg(test)]
mod start_gate_tests {
    use super::StartGate;
    use std::{
        sync::Arc,
        thread,
        time::{Duration, Instant},
    };

    #[test]
    fn start_gate_waits_for_a_delayed_fourth_worker_before_starting_the_deadline() {
        let gate = Arc::new(StartGate::new());
        let window = Duration::from_millis(50);
        let mut handles = Vec::new();
        for index in 0..4 {
            let gate = Arc::clone(&gate);
            handles.push(thread::spawn(move || {
                if index == 3 {
                    thread::sleep(Duration::from_millis(120));
                }
                let arrived = Instant::now();
                gate.worker_entered();
                let first = gate.deadline();
                if index == 0 {
                    // Simulate scheduler delay after release; a late read must match.
                    thread::sleep(Duration::from_millis(60));
                    assert_eq!(gate.deadline(), first);
                }
                (arrived, first)
            }));
        }
        let shared = gate.release_after(4, window);
        for handle in handles {
            let Ok((arrived, seen)) = handle.join() else {
                panic!("start gate worker panicked");
            };
            assert_eq!(seen, shared);
            assert!(seen >= arrived + window);
        }
    }
}
