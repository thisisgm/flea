// Link targets can block even when their entries and parents are local.
use super::super::{
    listing::Listing,
    meta::{Meta, S_IFLNK, S_IFMT},
    statx,
};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc, Arc, Mutex,
    },
    time::{Duration, Instant},
};

const DEADLINE: Duration = Duration::from_millis(50);
const WORKERS: usize = 4;
static ACTIVE: AtomicUsize = AtomicUsize::new(0);
static PATHS: std::sync::LazyLock<Mutex<HashSet<PathBuf>>> =
    std::sync::LazyLock::new(Mutex::default);

struct Worker;

impl Worker {
    fn take() -> Option<Self> {
        ACTIVE
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                (n < WORKERS).then_some(n + 1)
            })
            .ok()
            .map(|_| Self)
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        ACTIVE.fetch_sub(1, Ordering::Relaxed);
    }
}

struct Target(PathBuf);

impl Target {
    fn take(path: PathBuf) -> Option<Self> {
        let mut paths = PATHS.lock().ok()?;
        paths.insert(path.clone()).then(|| Self(path))
    }
}

impl Drop for Target {
    fn drop(&mut self) {
        if let Ok(mut paths) = PATHS.lock() {
            paths.remove(&self.0);
        }
    }
}

type Probe = Arc<dyn Fn(&Path) -> bool + Send + Sync>;

pub(super) fn resolve(base: &Path, listing: &Listing, start: usize, metas: &mut [Meta]) {
    let pending: Vec<_> = metas
        .iter()
        .enumerate()
        .filter(|(_, meta)| meta.mode & S_IFMT == S_IFLNK)
        .map(|(offset, _)| (offset, listing.path(base, start + offset)))
        .collect();
    if pending.is_empty() {
        return;
    }

    let workers = pending.len().min(WORKERS);
    let pending = Arc::new(Mutex::new(pending.into_iter()));
    let probe: Probe = Arc::new(|path| statx::target(path).is_some_and(|facts| facts.is_dir()));
    #[cfg(test)]
    let probe = TEST_PROBE
        .with(|test| test.borrow().clone())
        .unwrap_or(probe);
    let deadline = Instant::now() + DEADLINE;
    let (send, receive) = mpsc::channel();
    for _ in 0..workers {
        let Some(worker) = Worker::take() else {
            break;
        };
        let pending = Arc::clone(&pending);
        let send = send.clone();
        let probe = Arc::clone(&probe);
        let _ = std::thread::Builder::new()
            .name("search-link".into())
            .spawn(move || {
                let _worker = worker;
                while Instant::now() < deadline {
                    let Some((offset, path)) = pending.lock().ok().and_then(|mut jobs| jobs.next())
                    else {
                        break;
                    };
                    if let Some(path) = Target::take(path)
                        && send.send((offset, probe(&path.0))).is_err()
                    {
                        break;
                    }
                }
            });
    }
    drop(send);
    while let Some(remaining) = deadline.checked_duration_since(Instant::now()) {
        let Ok((offset, directory)) = receive.recv_timeout(remaining) else {
            break;
        };
        metas[offset].target_is_dir = directory;
    }
}

#[cfg(test)]
thread_local! {
    static TEST_PROBE: std::cell::RefCell<Option<Probe>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub(crate) fn with_probe<T>(probe: Probe, run: impl FnOnce() -> T) -> T {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            TEST_PROBE.with(|test| test.take());
        }
    }
    TEST_PROBE.with(|test| test.replace(Some(probe)));
    let _reset = Reset;
    run()
}
