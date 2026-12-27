use std::{
    collections::HashMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::{mpsc, Arc, LazyLock, Mutex, Weak},
    time::{Duration, Instant},
};

const MOUNT_TTL: Duration = Duration::from_secs(1);
const PROBE_DEADLINE: Duration = Duration::from_secs(1);
const MAX_ICON_WORKERS: usize = 5;
const MAX_WRITE_WORKERS: usize = 3;
const MAX_LIVE_WORKERS: usize = 16;
const MAX_MOUNTINFO: u64 = 1024 * 1024;

struct Mount {
    point: PathBuf,
    local: bool,
}

type Snapshot = (Instant, Arc<[Mount]>);
static MOUNTS: Mutex<Option<Snapshot>> = Mutex::new(None);

fn read_mountinfo(path: &Path) -> Option<String> {
    let file = fs::File::open(path).ok()?;
    let mut body = Vec::new();
    let read = file
        .take(MAX_MOUNTINFO + 1)
        .read_to_end(&mut body)
        .ok()? as u64;
    if read > MAX_MOUNTINFO {
        eprintln!(
            "Custom icons: {} exceeded {MAX_MOUNTINFO} bytes; skipping mount scan",
            path.display()
        );
        return None;
    }
    Some(crate::mount_table::decode(body))
}

#[derive(Clone)]
pub struct LocalMounts(Arc<[Mount]>);

impl LocalMounts {
    pub fn cached() -> Option<Self> {
        let mut cached = MOUNTS.lock().ok()?;
        if let Some((at, mounts)) = cached.as_ref()
            && at.elapsed() < MOUNT_TTL {
                return Some(Self(mounts.clone()));
            }
        let body = read_mountinfo(Path::new("/proc/self/mountinfo"))?;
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

#[derive(Debug, Eq, PartialEq)]
pub(super) enum ProbeOutcome<T> {
    Done(Option<T>),
    Deferred,
}

impl<T> ProbeOutcome<T> {
    pub(super) fn into_option(self) -> Option<T> {
        match self {
            Self::Done(value) => value,
            Self::Deferred => None,
        }
    }
}

type Blocked = HashMap<(PathBuf, Probe), Vec<Weak<()>>>;

#[derive(Default)]
struct WorkerCounts {
    total: usize,
    by_mount: HashMap<(PathBuf, Probe), usize>,
}

// Quarantine only this folder and operation until its timed-out worker exits.
static BLOCKED: LazyLock<Mutex<Blocked>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static WORKERS: LazyLock<Arc<Mutex<WorkerCounts>>> =
    LazyLock::new(|| Arc::new(Mutex::new(WorkerCounts::default())));

struct WorkerPermit {
    counts: Arc<Mutex<WorkerCounts>>,
    key: (PathBuf, Probe),
}

impl WorkerPermit {
    fn acquire(
        counts: &Arc<Mutex<WorkerCounts>>,
        key: (PathBuf, Probe),
        per_mount: usize,
        total_limit: usize,
    ) -> Option<Self> {
        let mut guard = counts.lock().ok()?;
        let on_mount = guard.by_mount.get(&key).copied().unwrap_or(0);
        if on_mount >= per_mount || guard.total >= total_limit {
            return None;
        }
        guard.total += 1;
        *guard.by_mount.entry(key.clone()).or_insert(0) += 1;
        Some(Self {
            counts: counts.clone(),
            key,
        })
    }
}

impl Drop for WorkerPermit {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.counts.lock() {
            guard.total = guard.total.saturating_sub(1);
            if let Some(count) = guard.by_mount.get_mut(&self.key) {
                *count = count.saturating_sub(1);
                if *count == 0 {
                    guard.by_mount.remove(&self.key);
                }
            }
        }
    }
}

pub(super) fn bounded<T: Send + 'static>(
    path: &Path,
    operation: Probe,
    read: impl FnOnce(PathBuf, LocalMounts) -> Option<T> + Send + 'static,
) -> Option<T> {
    bounded_outcome(path, operation, read).into_option()
}

pub(super) fn bounded_outcome<T: Send + 'static>(
    path: &Path,
    operation: Probe,
    read: impl FnOnce(PathBuf, LocalMounts) -> Option<T> + Send + 'static,
) -> ProbeOutcome<T> {
    let Some(mounts) = LocalMounts::cached() else {
        return ProbeOutcome::Done(None);
    };
    let per_mount = match operation {
        Probe::Icon => MAX_ICON_WORKERS,
        Probe::WriteAccess => MAX_WRITE_WORKERS,
    };
    bounded_with(
        path,
        operation,
        mounts,
        PROBE_DEADLINE,
        &WORKERS,
        per_mount,
        MAX_LIVE_WORKERS,
        read,
    )
}

#[allow(clippy::too_many_arguments)]
fn bounded_with<T: Send + 'static>(
    path: &Path,
    operation: Probe,
    mounts: LocalMounts,
    deadline: Duration,
    counts: &Arc<Mutex<WorkerCounts>>,
    per_mount: usize,
    total_limit: usize,
    read: impl FnOnce(PathBuf, LocalMounts) -> Option<T> + Send + 'static,
) -> ProbeOutcome<T> {
    let Some(mount) = mounts.for_path(path).map(Path::to_path_buf) else {
        return ProbeOutcome::Done(None);
    };
    let path: PathBuf = path.components().collect();
    let key = (path.clone(), operation);
    {
        let Ok(mut blocked) = BLOCKED.lock() else {
            return ProbeOutcome::Deferred;
        };
        blocked.retain(|_, workers| {
            workers.retain(|worker| worker.strong_count() != 0);
            !workers.is_empty()
        });
        if blocked.contains_key(&key) {
            return ProbeOutcome::Deferred;
        }
    }
    let Some(permit) = WorkerPermit::acquire(counts, (mount, operation), per_mount, total_limit)
    else {
        return ProbeOutcome::Deferred;
    };
    let live = Arc::new(());
    let worker = Arc::downgrade(&live);
    let (send, recv) = mpsc::sync_channel(1);
    if std::thread::Builder::new()
        .name("flea-folder-icon".into())
        .spawn(move || {
            let icon = read(path, mounts);
            // Release the slot before notifying the caller so an immediate follow-up probe cannot race Drop.
            drop(permit);
            let _ = send.send(icon);
            drop(live);
        })
        .is_err()
    {
        return ProbeOutcome::Deferred;
    }
    match recv.recv_timeout(deadline) {
        Ok(result) => ProbeOutcome::Done(result),
        Err(mpsc::RecvTimeoutError::Timeout) => {
            if let Ok(mut blocked) = BLOCKED.lock() {
                blocked.entry(key).or_default().push(worker);
            }
            ProbeOutcome::Deferred
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => ProbeOutcome::Deferred,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn per_mount_cap_isolates_wedged_mount_and_recovers_after_release() {
        let mounts = LocalMounts::parse(
            "10 1 0:1 / /mount-a rw - ext4 /dev/sda1 rw\n\
             11 1 0:2 / /mount-b rw - ext4 /dev/sdb1 rw\n",
        );
        let counts = Arc::new(Mutex::new(WorkerCounts::default()));
        let (tx, rx) = mpsc::channel::<()>();
        let rx = Arc::new(Mutex::new(rx));
        let deadline = Duration::from_millis(25);
        for i in 0..2 {
            let gate = rx.clone();
            let path = PathBuf::from(format!("/mount-a/wedged-{}-{i}", std::process::id()));
            assert_eq!(
                bounded_with(
                    &path,
                    Probe::Icon,
                    mounts.clone(),
                    deadline,
                    &counts,
                    2,
                    4,
                    move |_, _| {
                        let _ = gate.lock().unwrap().recv();
                        Some(1)
                    },
                ),
                ProbeOutcome::Deferred
            );
        }
        let ran = Arc::new(AtomicUsize::new(0));
        let ran_flag = ran.clone();
        let blocked_a = PathBuf::from(format!("/mount-a/extra-{}", std::process::id()));
        assert_eq!(
            bounded_with(
                &blocked_a,
                Probe::Icon,
                mounts.clone(),
                deadline,
                &counts,
                2,
                4,
                move |_, _| {
                    ran_flag.fetch_add(1, Ordering::Relaxed);
                    Some(2)
                },
            ),
            ProbeOutcome::Deferred
        );
        assert_eq!(ran.load(Ordering::Relaxed), 0);

        let healthy_b = PathBuf::from(format!("/mount-b/ok-{}", std::process::id()));
        assert_eq!(
            bounded_with(
                &healthy_b,
                Probe::Icon,
                mounts.clone(),
                Duration::from_secs(1),
                &counts,
                2,
                4,
                |_, _| Some(9),
            ),
            ProbeOutcome::Done(Some(9))
        );

        let write_a = PathBuf::from(format!("/mount-a/write-{}", std::process::id()));
        assert_eq!(
            bounded_with(
                &write_a,
                Probe::WriteAccess,
                mounts.clone(),
                Duration::from_secs(1),
                &counts,
                2,
                4,
                |_, _| Some(true),
            ),
            ProbeOutcome::Done(Some(true))
        );

        drop(tx);
        let until = Instant::now() + Duration::from_secs(2);
        let mut recovered = ProbeOutcome::Deferred;
        while Instant::now() < until {
            recovered = bounded_with(
                &blocked_a,
                Probe::Icon,
                mounts.clone(),
                Duration::from_secs(1),
                &counts,
                2,
                4,
                |_, _| Some(3),
            );
            if recovered != ProbeOutcome::Deferred {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(recovered, ProbeOutcome::Done(Some(3)));
    }

    #[test]
    fn permit_drops_before_probe_returns_to_caller() {
        let mounts = LocalMounts::parse("10 1 0:1 / /mount-a rw - ext4 /dev/sda1 rw\n");
        let counts = Arc::new(Mutex::new(WorkerCounts::default()));
        for i in 0..8 {
            let path = PathBuf::from(format!("/mount-a/seq-{}-{i}", std::process::id()));
            assert_eq!(
                bounded_with(
                    &path,
                    Probe::Icon,
                    mounts.clone(),
                    Duration::from_secs(1),
                    &counts,
                    1,
                    1,
                    move |_, _| Some(i),
                ),
                ProbeOutcome::Done(Some(i))
            );
        }
    }

    #[test]
    fn mountinfo_rejects_oversized_files() {
        let root = crate::backend::testdir::TestDir::new("mountinfo-cap");
        let small = root.file("small", "10 1 0:1 / / rw - ext4 /dev/sda1 rw\n");
        assert!(read_mountinfo(&small).is_some());
        let big = root.join("big");
        fs::write(&big, vec![b'a'; (MAX_MOUNTINFO + 1) as usize]).unwrap();
        assert!(read_mountinfo(&big).is_none());
    }
}
