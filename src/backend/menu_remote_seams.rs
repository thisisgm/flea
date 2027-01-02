// Test-only seams for holding remote menu stats, shortening silence bounds, and driving a virtual clock.
#[path = "menu_remote_probe_seams.rs"]
mod probe_seams;

pub(super) use probe_seams::{
    answered, note_answered_mount, probe_wait, set_answering, ProbeDelayGuard, ProbeHoldGuard,
};

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Condvar, LazyLock, Mutex};
use std::time::Duration;

enum Hold {
    Once {
        hits: Arc<AtomicUsize>,
        started: Option<mpsc::Sender<()>>,
        release: Option<mpsc::Receiver<()>>,
    },
    Multi(Arc<MultiGate>),
}

struct MultiGate {
    state: Mutex<(usize, bool)>,
    wake: Condvar,
}

impl MultiGate {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new((0, false)),
            wake: Condvar::new(),
        })
    }

    fn enter(&self) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.0 += 1;
        self.wake.notify_all();
        while !st.1 {
            st = self.wake.wait(st).unwrap_or_else(|e| e.into_inner());
        }
    }

    fn count(&self) -> usize {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).0
    }

    fn wait_for(&self, want: usize, limit: Duration, label: &str) {
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let (st, _) = self
            .wake
            .wait_timeout_while(st, limit, |st| st.0 < want)
            .unwrap_or_else(|e| e.into_inner());
        assert!(st.0 >= want, "expected {want} {label}, saw {}", st.0);
    }

    fn release(&self) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.1 = true;
        self.wake.notify_all();
    }
}

struct ClockEntry {
    ms: Arc<AtomicU64>,
    observed: Arc<(Mutex<u64>, Condvar)>,
}

static HOLDS: LazyLock<Mutex<HashMap<PathBuf, Hold>>> = LazyLock::new(Default::default);
static DEADLINES: LazyLock<Mutex<HashMap<PathBuf, Duration>>> = LazyLock::new(Default::default);
static CLOCKS: LazyLock<Mutex<HashMap<PathBuf, ClockEntry>>> = LazyLock::new(Default::default);

pub(super) fn deadline(mounts: &[PathBuf]) -> Option<Duration> {
    let map = DEADLINES.lock().unwrap_or_else(|e| e.into_inner());
    mounts.iter().find_map(|m| map.get(m).copied())
}

pub(super) fn clock(mounts: &[PathBuf]) -> Option<Arc<AtomicU64>> {
    let map = CLOCKS.lock().unwrap_or_else(|e| e.into_inner());
    mounts
        .iter()
        .find_map(|m| map.get(m).map(|e| Arc::clone(&e.ms)))
}

pub(super) fn note_observed(mounts: &[PathBuf], seen: u64) {
    let target = {
        let map = CLOCKS.lock().unwrap_or_else(|e| e.into_inner());
        mounts
            .iter()
            .find_map(|m| map.get(m).map(|e| Arc::clone(&e.observed)))
    };
    if let Some(pair) = target {
        let mut guard = pair.0.lock().unwrap_or_else(|e| e.into_inner());
        *guard = seen;
        pair.1.notify_all();
    }
}

pub(in crate::backend) fn hold_path(path: &Path) {
    enum Step {
        Once(Option<mpsc::Sender<()>>, Option<mpsc::Receiver<()>>),
        Multi(Arc<MultiGate>),
    }
    let step = {
        let mut map = HOLDS.lock().unwrap_or_else(|e| e.into_inner());
        match map.get_mut(path) {
            Some(Hold::Once {
                hits,
                started,
                release,
            }) => {
                hits.fetch_add(1, Ordering::SeqCst);
                Some(Step::Once(started.take(), release.take()))
            }
            Some(Hold::Multi(gate)) => Some(Step::Multi(Arc::clone(gate))),
            None => None,
        }
    };
    match step {
        Some(Step::Once(started, release)) => {
            if let Some(tx) = started {
                let _ = tx.send(());
            }
            if let Some(rx) = release {
                let _ = rx.recv();
            }
        }
        Some(Step::Multi(gate)) => gate.enter(),
        None => {}
    }
}

pub(in crate::backend) struct HoldGuard {
    path: PathBuf,
    mount: Option<PathBuf>,
    release: Option<mpsc::Sender<()>>,
}

impl HoldGuard {
    pub(in crate::backend) fn install(
        path: PathBuf,
        mount: Option<PathBuf>,
    ) -> (Self, Arc<AtomicUsize>, mpsc::Receiver<()>, mpsc::Sender<()>) {
        let hits = Arc::new(AtomicUsize::new(0));
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        HOLDS.lock().unwrap_or_else(|e| e.into_inner()).insert(
            path.clone(),
            Hold::Once {
                hits: Arc::clone(&hits),
                started: Some(started_tx),
                release: Some(release_rx),
            },
        );
        (
            Self {
                path,
                mount,
                release: Some(release_tx.clone()),
            },
            hits,
            started_rx,
            release_tx,
        )
    }
}

impl Drop for HoldGuard {
    fn drop(&mut self) {
        HOLDS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.path);
        if let Some(tx) = self.release.take() {
            let _ = tx.send(());
        }
        if let Some(mount) = &self.mount {
            crate::backend::iomount::clear_stuck(mount);
        }
    }
}

pub(in crate::backend) struct MultiHoldGuard {
    path: PathBuf,
    mount: Option<PathBuf>,
    gate: Arc<MultiGate>,
}

impl MultiHoldGuard {
    pub(in crate::backend) fn install(path: PathBuf, mount: Option<PathBuf>) -> Self {
        let gate = MultiGate::new();
        HOLDS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(path.clone(), Hold::Multi(Arc::clone(&gate)));
        Self { path, mount, gate }
    }

    pub(in crate::backend) fn entries(&self) -> usize {
        self.gate.count()
    }

    pub(in crate::backend) fn wait_entries(&self, want: usize, limit: Duration) {
        self.gate.wait_for(want, limit, "worker entries");
    }

    pub(in crate::backend) fn release(&self) {
        self.gate.release();
    }
}

impl Drop for MultiHoldGuard {
    fn drop(&mut self) {
        HOLDS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.path);
        self.gate.release();
        if let Some(mount) = &self.mount {
            crate::backend::iomount::clear_stuck(mount);
        }
    }
}

pub(super) struct DeadlineGuard(PathBuf);

impl DeadlineGuard {
    pub(super) fn set(mount: PathBuf, bound: Duration) -> Self {
        DEADLINES
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(mount.clone(), bound);
        Self(mount)
    }
}

impl Drop for DeadlineGuard {
    fn drop(&mut self) {
        DEADLINES
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.0);
    }
}

pub(super) struct ClockGuard {
    mount: PathBuf,
    ms: Arc<AtomicU64>,
    tick: Arc<(Mutex<u64>, Condvar)>,
    observed: Arc<(Mutex<u64>, Condvar)>,
}

impl ClockGuard {
    pub(super) fn install(mount: PathBuf) -> Self {
        let ms = Arc::new(AtomicU64::new(0));
        let tick = Arc::new((Mutex::new(0), Condvar::new()));
        let observed = Arc::new((Mutex::new(0), Condvar::new()));
        CLOCKS.lock().unwrap_or_else(|e| e.into_inner()).insert(
            mount.clone(),
            ClockEntry {
                ms: Arc::clone(&ms),
                observed: Arc::clone(&observed),
            },
        );
        Self {
            mount,
            ms,
            tick,
            observed,
        }
    }

    pub(super) fn set_ms(&self, value: u64) {
        self.ms.store(value, Ordering::SeqCst);
        let mut guard = self.tick.0.lock().unwrap_or_else(|e| e.into_inner());
        *guard = value;
        self.tick.1.notify_all();
    }

    pub(super) fn wait_observed(&self, want: u64, limit: Duration) {
        let guard = self.observed.0.lock().unwrap_or_else(|e| e.into_inner());
        let (guard, _) = self
            .observed
            .1
            .wait_timeout_while(guard, limit, |seen| *seen < want)
            .unwrap_or_else(|e| e.into_inner());
        assert!(
            *guard >= want,
            "supervisor did not observe progress {want} (saw {})",
            *guard
        );
    }
}

impl Drop for ClockGuard {
    fn drop(&mut self) {
        CLOCKS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.mount);
        crate::backend::iomount::clear_stuck(&self.mount);
    }
}
