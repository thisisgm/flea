// Per-mount RAII caps on remote menu worker and probe threads so a silent server cannot exhaust threads.
use super::CancelWake;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

pub(in crate::backend) const MAX_WORKERS_PER_MOUNT: usize = 2;
#[cfg(test)]
pub(super) const MAX_PROBES_PER_MOUNT: usize = 1;
const MAX_WAITERS: usize = 16;

struct ActiveProbe {
    done: Arc<AtomicBool>,
    wakes: Vec<CancelWake>,
}

#[derive(Default)]
struct PermitTable {
    workers: HashMap<PathBuf, usize>,
    probes: HashMap<PathBuf, ActiveProbe>,
}

static PERMITS: LazyLock<Mutex<PermitTable>> = LazyLock::new(|| Mutex::new(PermitTable::default()));

// Held inside the spawned remote menu worker closure until the thread exits.
pub(in crate::backend) struct WorkerPermit {
    mounts: Vec<PathBuf>,
}

impl Drop for WorkerPermit {
    fn drop(&mut self) {
        let mut table = PERMITS.lock().unwrap_or_else(|e| e.into_inner());
        for mount in &self.mounts {
            if let Some(count) = table.workers.get_mut(mount) {
                *count = count.saturating_sub(1);
                if *count == 0 {
                    table.workers.remove(mount);
                }
            }
        }
    }
}

pub(in crate::backend) fn acquire_worker(mounts: &[PathBuf]) -> Result<WorkerPermit, PathBuf> {
    let mut unique = Vec::with_capacity(mounts.len());
    for mount in mounts {
        if !unique.contains(mount) {
            unique.push(mount.clone());
        }
    }
    let mut table = PERMITS.lock().unwrap_or_else(|e| e.into_inner());
    for mount in &unique {
        if table.workers.get(mount).copied().unwrap_or(0) >= MAX_WORKERS_PER_MOUNT {
            return Err(mount.clone());
        }
    }
    for mount in &unique {
        *table.workers.entry(mount.clone()).or_insert(0) += 1;
    }
    Ok(WorkerPermit { mounts: unique })
}

// Held inside a spawned mount probe thread until the probe exits.
struct ProbePermit {
    mount: PathBuf,
}

impl Drop for ProbePermit {
    fn drop(&mut self) {
        let mut table = PERMITS.lock().unwrap_or_else(|e| e.into_inner());
        table.probes.remove(&self.mount);
    }
}

pub(super) struct ProbeHandle {
    done: Arc<AtomicBool>,
}

impl ProbeHandle {
    pub(super) fn is_answered(&self) -> bool {
        self.done.load(Ordering::Acquire)
    }
}

// Reuses an in-flight probe on the same mount (cap 1 per mount) or spawns one holding a ProbePermit.
pub(super) fn ask_mount(mount: &Path, wake: &CancelWake) -> ProbeHandle {
    let spawn = {
        let mut table = PERMITS.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(active) = table.probes.get_mut(mount) {
            if active.wakes.len() < MAX_WAITERS {
                active.wakes.push(wake.clone());
            }
            return ProbeHandle {
                done: Arc::clone(&active.done),
            };
        }
        let done = Arc::new(AtomicBool::new(false));
        table.probes.insert(
            mount.to_path_buf(),
            ActiveProbe {
                done: Arc::clone(&done),
                wakes: vec![wake.clone()],
            },
        );
        (
            done,
            ProbePermit {
                mount: mount.to_path_buf(),
            },
        )
    };
    let (done, permit) = spawn;
    let worker_done = Arc::clone(&done);
    std::thread::spawn(move || {
        let _permit = permit;
        #[cfg(test)]
        if !super::test_seams::probe_wait(&_permit.mount) {
            return;
        }
        // An error is an answer too; only a silent server never comes back from here.
        let _ = crate::backend::fsinfo::read(&_permit.mount);
        worker_done.store(true, Ordering::Release);
        let wakes = {
            let mut table = PERMITS.lock().unwrap_or_else(|e| e.into_inner());
            table
                .probes
                .get_mut(&_permit.mount)
                .map(|active| std::mem::take(&mut active.wakes))
                .unwrap_or_default()
        };
        for waiter in wakes {
            waiter.notify();
        }
    });
    ProbeHandle { done }
}

#[cfg(test)]
pub(in crate::backend) fn active_counts(mount: &Path) -> (usize, usize) {
    let table = PERMITS.lock().unwrap_or_else(|e| e.into_inner());
    let workers = table.workers.get(mount).copied().unwrap_or(0);
    let probes = usize::from(table.probes.contains_key(mount));
    (workers, probes)
}
