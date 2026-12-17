use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{mpsc, Arc, Mutex, Weak},
    time::{Duration, Instant},
};

const MOUNT_TTL: Duration = Duration::from_secs(1);
const PROBE_DEADLINE: Duration = Duration::from_secs(1);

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

// Quarantine a timed-out mount until its worker exits. The waiting caller releases its slot at the deadline.
fn blocked() -> &'static Mutex<HashMap<PathBuf, Vec<Weak<()>>>> {
    static BLOCKED: std::sync::LazyLock<Mutex<HashMap<PathBuf, Vec<Weak<()>>>>> =
        std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));
    &BLOCKED
}

pub(super) fn bounded<T: Send + 'static>(
    path: &Path,
    read: impl FnOnce(PathBuf, LocalMounts) -> Option<T> + Send + 'static,
) -> Option<T> {
    let mounts = LocalMounts::cached()?;
    let mount = mounts.for_path(path)?.to_owned();
    {
        let mut blocked = blocked().lock().ok()?;
        blocked.retain(|_, workers| {
            workers.retain(|worker| worker.strong_count() != 0);
            !workers.is_empty()
        });
        if blocked.contains_key(&mount) {
            return None;
        }
    }
    let path = path.to_owned();
    let live = Arc::new(());
    let worker = Arc::downgrade(&live);
    let (send, recv) = mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("flea-folder-icon".into())
        .spawn(move || {
            let icon = read(path, mounts);
            let _ = send.send(icon);
            drop(live);
        })
        .ok()?;
    match recv.recv_timeout(PROBE_DEADLINE) {
        Ok(result) => result,
        Err(mpsc::RecvTimeoutError::Timeout) => {
            // Several workers may time out on the same mount. Keep each live one in the quarantine.
            blocked()
                .lock()
                .ok()?
                .entry(mount)
                .or_default()
                .push(worker);
            None
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => None,
    }
}
