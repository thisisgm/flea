use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc, Arc, Mutex, Weak,
    },
    time::{Duration, Instant},
};

const MOUNT_TTL: Duration = Duration::from_secs(1);
const PROBE_DEADLINE: Duration = Duration::from_secs(1);
const MAX_LIVE_WORKERS: usize = 16;

struct Mount {
    point: PathBuf,
    local: bool,
}

type Snapshot = (Instant, Arc<[Mount]>);
static MOUNTS: Mutex<Option<Snapshot>> = Mutex::new(None);

#[derive(Clone)]
pub struct LocalMounts(Arc<[Mount]>);

impl LocalMounts {
    pub fn cached() -> Option<Self> {
        let mut cached = MOUNTS.lock().ok()?;
        if let Some((at, mounts)) = cached.as_ref() {
            if at.elapsed() < MOUNT_TTL {
                return Some(Self(mounts.clone()));
            }
        }
        let body = fs::read_to_string("/proc/self/mountinfo").ok()?;
        let mounts = Self::parse(&body);
        *cached = Some((Instant::now(), mounts.0.clone()));
        Some(mounts)
    }

    pub(super) fn parse(body: &str) -> Self {
        let mounts = body
            .lines()
            .filter_map(crate::mount_fields::parse_line)
            .map(|(point, kind, _, _)| Mount {
                point,
                local: !crate::backend::netfs::can_wedge(&kind),
            })
            .collect();
        Self(mounts)
    }

    pub fn for_path(&self, path: &Path) -> Option<&Path> {
        if !path.is_absolute()
            || path
                .components()
                .any(|part| part == std::path::Component::ParentDir)
            || crate::ui_logic_device_rail::mounts::under_gvfs(&crate::bytename::path_text(path))
        {
            return None;
        }
        let mount = self
            .0
            .iter()
            .filter(|mount| path.starts_with(&mount.point))
            .max_by_key(|mount| mount.point.components().count())?;
        mount.local.then_some(mount.point.as_path())
    }
}

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
pub(super) enum Probe {
    Icon,
    WriteAccess,
}

type Blocked = HashMap<(PathBuf, Probe), Vec<Weak<()>>>;

// Quarantine only this folder and operation until its timed-out worker exits.
static BLOCKED: std::sync::LazyLock<Mutex<Blocked>> =
    std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));
static LIVE_WORKERS: AtomicUsize = AtomicUsize::new(0);

struct WorkerPermit;

impl WorkerPermit {
    fn acquire(limit: usize) -> Option<Self> {
        LIVE_WORKERS
            .try_update(Ordering::AcqRel, Ordering::Acquire, |live| {
                (live < limit).then_some(live + 1)
            })
            .ok()?;
        Some(Self)
    }
}

impl Drop for WorkerPermit {
    fn drop(&mut self) {
        LIVE_WORKERS.fetch_sub(1, Ordering::AcqRel);
    }
}

pub(super) fn bounded<T: Send + 'static>(
    path: &Path,
    operation: Probe,
    read: impl FnOnce(PathBuf, LocalMounts) -> Option<T> + Send + 'static,
) -> Option<T> {
    bounded_with(path, operation, PROBE_DEADLINE, MAX_LIVE_WORKERS, read)
}

fn bounded_with<T: Send + 'static>(
    path: &Path,
    operation: Probe,
    deadline: Duration,
    limit: usize,
    read: impl FnOnce(PathBuf, LocalMounts) -> Option<T> + Send + 'static,
) -> Option<T> {
    let mounts = LocalMounts::cached()?;
    mounts.for_path(path)?;
    let path: PathBuf = path.components().collect();
    let key = (path.clone(), operation);
    {
        let mut blocked = BLOCKED.lock().ok()?;
        blocked.retain(|_, workers| {
            workers.retain(|worker| worker.strong_count() != 0);
            !workers.is_empty()
        });
        if blocked.contains_key(&key) {
            return None;
        }
    }
    let permit = WorkerPermit::acquire(limit)?;
    let live = Arc::new(());
    let worker = Arc::downgrade(&live);
    let (send, recv) = mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("flea-folder-icon".into())
        .spawn(move || {
            let _permit = permit;
            let icon = read(path, mounts);
            let _ = send.send(icon);
            drop(live);
        })
        .ok()?;
    match recv.recv_timeout(deadline) {
        Ok(result) => result,
        Err(mpsc::RecvTimeoutError::Timeout) => {
            BLOCKED.lock().ok()?.entry(key).or_default().push(worker);
            None
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_worker_cap_bounds_stalled_probes_and_recovers_after_release() {
        let dir = std::env::temp_dir().canonicalize().unwrap();
        let (tx, rx) = mpsc::channel::<()>();
        let rx = Arc::new(Mutex::new(rx));
        let deadline = Duration::from_millis(25);
        let limit = LIVE_WORKERS.load(Ordering::Acquire) + 2;
        for i in 0..2 {
            let gate = rx.clone();
            let path = dir.join(format!("flea-probe-cap-a-{}-{i}", std::process::id()));
            assert_eq!(
                bounded_with(&path, Probe::Icon, deadline, limit, move |_, _| {
                    let _ = gate.lock().unwrap().recv();
                    Some(1)
                }),
                None
            );
        }
        let ran = Arc::new(AtomicUsize::new(0));
        let ran_flag = ran.clone();
        let blocked_path = dir.join(format!("flea-probe-cap-b-{}", std::process::id()));
        assert_eq!(
            bounded_with(&blocked_path, Probe::Icon, deadline, limit, move |_, _| {
                ran_flag.fetch_add(1, Ordering::Relaxed);
                Some(2)
            }),
            None
        );
        assert_eq!(ran.load(Ordering::Relaxed), 0);
        drop(tx);
        let until = Instant::now() + Duration::from_secs(2);
        let mut recovered = None;
        while Instant::now() < until {
            recovered = bounded_with(
                &blocked_path,
                Probe::Icon,
                Duration::from_secs(1),
                limit,
                |_, _| Some(3),
            );
            if recovered.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(recovered, Some(3));
    }
}
