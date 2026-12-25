// Test-only probe seams for delaying, holding, or answering per-mount liveness probes.
use super::{ClockGuard, MultiGate};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex};
use std::time::Duration;

enum ProbeRule {
    Delay {
        delay_ms: u64,
        clock_ms: Arc<AtomicU64>,
        tick: Arc<(Mutex<u64>, Condvar)>,
        cancelled: Arc<AtomicBool>,
        spawns: Arc<AtomicUsize>,
    },
    Hold(Arc<MultiGate>),
}

static ANSWERING: LazyLock<Mutex<HashMap<PathBuf, usize>>> = LazyLock::new(Default::default);
static PROBES: LazyLock<Mutex<HashMap<PathBuf, ProbeRule>>> = LazyLock::new(Default::default);

pub(in super::super) fn set_answering(mount: &Path) {
    ANSWERING
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(mount.to_path_buf(), 0);
}

pub(in super::super) fn note_answered_mount(mount: &Path) {
    let mut map = ANSWERING.lock().unwrap_or_else(|e| e.into_inner());
    *map.entry(mount.to_path_buf()).or_insert(0) += 1;
}

pub(in super::super) fn answered(mount: &Path) -> usize {
    ANSWERING
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(mount)
        .copied()
        .unwrap_or(0)
}

pub(in super::super) fn probe_wait(mount: &Path) -> bool {
    enum Action {
        Answer,
        Silent,
        Delay(
            u64,
            Arc<AtomicU64>,
            Arc<(Mutex<u64>, Condvar)>,
            Arc<AtomicBool>,
            Arc<AtomicUsize>,
        ),
        Hold(Arc<MultiGate>),
    }
    let action = {
        let probes = PROBES.lock().unwrap_or_else(|e| e.into_inner());
        match probes.get(mount) {
            Some(ProbeRule::Delay {
                delay_ms,
                clock_ms,
                tick,
                cancelled,
                spawns,
            }) => Action::Delay(
                *delay_ms,
                Arc::clone(clock_ms),
                Arc::clone(tick),
                Arc::clone(cancelled),
                Arc::clone(spawns),
            ),
            Some(ProbeRule::Hold(gate)) => Action::Hold(Arc::clone(gate)),
            None => {
                if ANSWERING
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .contains_key(mount)
                {
                    Action::Answer
                } else {
                    Action::Silent
                }
            }
        }
    };
    match action {
        Action::Answer => true,
        Action::Silent => false,
        Action::Delay(delay_ms, clock_ms, tick, cancelled, spawns) => {
            let started_at = clock_ms.load(Ordering::SeqCst);
            spawns.fetch_add(1, Ordering::SeqCst);
            let mut guard = tick.0.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if cancelled.load(Ordering::SeqCst) {
                    return false;
                }
                if clock_ms.load(Ordering::SeqCst) >= started_at.saturating_add(delay_ms) {
                    return true;
                }
                guard = tick.1.wait(guard).unwrap_or_else(|e| e.into_inner());
            }
        }
        Action::Hold(gate) => {
            gate.enter();
            false
        }
    }
}

pub(in super::super) struct ProbeHoldGuard {
    mount: PathBuf,
    gate: Arc<MultiGate>,
}

impl ProbeHoldGuard {
    pub(in super::super) fn install(mount: PathBuf) -> Self {
        let gate = MultiGate::new();
        PROBES
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(mount.clone(), ProbeRule::Hold(Arc::clone(&gate)));
        Self { mount, gate }
    }

    pub(in super::super) fn spawns(&self) -> usize {
        self.gate.count()
    }

    pub(in super::super) fn wait_spawns(&self, want: usize, limit: Duration) {
        self.gate.wait_for(want, limit, "probe spawns");
    }

    pub(in super::super) fn release(&self) {
        self.gate.release();
    }
}

impl Drop for ProbeHoldGuard {
    fn drop(&mut self) {
        PROBES
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.mount);
        self.gate.release();
        crate::backend::iomount::clear_stuck(&self.mount);
    }
}

pub(in super::super) struct ProbeDelayGuard {
    mount: PathBuf,
    tick: Arc<(Mutex<u64>, Condvar)>,
    cancelled: Arc<AtomicBool>,
    spawns: Arc<AtomicUsize>,
}

impl ProbeDelayGuard {
    pub(in super::super) fn install(mount: PathBuf, clock: &ClockGuard, delay_ms: u64) -> Self {
        let cancelled = Arc::new(AtomicBool::new(false));
        let spawns = Arc::new(AtomicUsize::new(0));
        ANSWERING
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(mount.clone(), 0);
        PROBES.lock().unwrap_or_else(|e| e.into_inner()).insert(
            mount.clone(),
            ProbeRule::Delay {
                delay_ms,
                clock_ms: Arc::clone(&clock.ms),
                tick: Arc::clone(&clock.tick),
                cancelled: Arc::clone(&cancelled),
                spawns: Arc::clone(&spawns),
            },
        );
        Self {
            mount,
            tick: Arc::clone(&clock.tick),
            cancelled,
            spawns,
        }
    }

    pub(in super::super) fn spawns(&self) -> usize {
        self.spawns.load(Ordering::SeqCst)
    }
}

impl Drop for ProbeDelayGuard {
    fn drop(&mut self) {
        PROBES
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.mount);
        ANSWERING
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.mount);
        self.cancelled.store(true, Ordering::SeqCst);
        let _guard = self.tick.0.lock().unwrap_or_else(|e| e.into_inner());
        self.tick.1.notify_all();
        crate::backend::iomount::clear_stuck(&self.mount);
    }
}
