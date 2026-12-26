//! Off-thread storage usage reader for mounted drive rows.
//!
//! Skips unmounted paths, network filesystems, GVFS bridges, and autofs mounts before probing.
//! Active local mounts (including local `fuseblk` drives) run off-thread behind a mount-keyed
//! coalesced guard, a 500 ms batch deadline, and the process-wide `MAX_INFLIGHT` thread cap.
use crate::backend::netfs::is_network_fstype;
use crate::fsinfo;
use crate::mount_table;
use crate::ui_logic_device_rail::usage::DriveUsage;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

const MOUNTINFO: &str = "/proc/self/mountinfo";
/// Upper bound spent waiting on any mount statfs in one refresh batch.
pub const PROBE_TIMEOUT: Duration = Duration::from_millis(500);
/// Process-wide upper bound on concurrent in-flight probe threads.
pub const MAX_INFLIGHT: usize = 16;

/// Kernel mount instance identity from `/proc/self/mountinfo` (`mount_id` and `major:minor`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MountIdentity {
    pub mount_id: String,
    pub dev: String,
}

/// Outcome of probing one mounted path within the batch deadline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProbeOutcome {
    /// Mount reported a valid storage usage share.
    Usage(DriveUsage),
    /// Path is not an active local mount or reported zero total blocks; clear cached usage.
    Unavailable,
    /// Probe did not finish before the deadline or could not start; keep any cached usage for the same mount.
    Pending,
}

/// Probe result for one requested path paired with its active local mount identity when present.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MountProbe {
    pub path: String,
    pub mount: Option<MountIdentity>,
    pub outcome: ProbeOutcome,
}

type InflightKey = (MountIdentity, PathBuf);
type Waiter = (u64, String, mpsc::Sender<(String, ProbeOutcome)>);
type InflightMap = HashMap<InflightKey, Vec<Waiter>>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum ProbeAction {
    Joined,
    Spawn,
    Capped,
}

static INFLIGHT: LazyLock<Arc<Mutex<InflightMap>>> =
    LazyLock::new(|| Arc::new(Mutex::new(HashMap::new())));
static NEXT_BATCH_ID: AtomicU64 = AtomicU64::new(1);

fn normalize_mount(path: &str) -> &Path {
    let trimmed = path.trim_end_matches('/');
    Path::new(if trimmed.is_empty() { "/" } else { trimmed })
}

// Match the topmost active local mount at `path`, refusing unmounted paths, GVFS bridges, autofs, and network mounts.
fn local_mount_identity(path: &str, mountinfo: &str) -> Option<MountIdentity> {
    if !path.starts_with('/') {
        return None;
    }
    let target = normalize_mount(path);
    let mount = mount_table::entries(mountinfo)
        .filter(|entry| entry.point == target)
        .last()?;
    if is_network_fstype(mount.kind)
        || crate::gvfs_paths::is_bridge_type(mount.kind)
        || mount.kind.eq_ignore_ascii_case("autofs")
    {
        return None;
    }
    Some(MountIdentity {
        mount_id: mount.id.to_owned(),
        dev: mount.device.to_owned(),
    })
}

struct ProbeGuard {
    inflight: Arc<Mutex<InflightMap>>,
    key: InflightKey,
    outcome: Option<ProbeOutcome>,
}

impl Drop for ProbeGuard {
    fn drop(&mut self) {
        let outcome = self.outcome.unwrap_or(ProbeOutcome::Pending);
        let waiters = self
            .inflight
            .lock()
            .ok()
            .and_then(|mut map| map.remove(&self.key))
            .unwrap_or_default();
        for (_, waiter_path, waiter_tx) in waiters {
            let _ = waiter_tx.send((waiter_path, outcome));
        }
    }
}

/// Read storage usage for active local mounted drive paths; intended strictly for off-UI-thread callers.
pub fn read_mounted_usages(paths: &[String]) -> Vec<MountProbe> {
    let Ok(mountinfo) = std::fs::read_to_string(MOUNTINFO) else {
        let mut seen = HashSet::new();
        return paths
            .iter()
            .filter(|path| seen.insert(path.as_str()))
            .map(|path| MountProbe {
                path: path.clone(),
                mount: None,
                outcome: ProbeOutcome::Pending,
            })
            .collect();
    };
    read_mounted_usages_with(
        paths,
        &mountinfo,
        PROBE_TIMEOUT,
        Arc::clone(&INFLIGHT),
        Arc::new(|path: &Path| fsinfo::read_usage_blocks(path)),
    )
}

type BlocksReader = Arc<dyn Fn(&Path) -> Option<(u64, u64)> + Send + Sync>;

fn read_mounted_usages_with(
    paths: &[String],
    mountinfo: &str,
    timeout: Duration,
    inflight: Arc<Mutex<InflightMap>>,
    reader: BlocksReader,
) -> Vec<MountProbe> {
    let mut seen = HashSet::new();
    let mut unique = Vec::with_capacity(paths.len());
    let mut local = Vec::new();
    let mut identities = HashMap::with_capacity(paths.len());
    let mut results = HashMap::with_capacity(paths.len());
    for path in paths {
        if !seen.insert(path.as_str()) {
            continue;
        }
        unique.push(path.clone());
        if let Some(identity) = local_mount_identity(path, mountinfo) {
            identities.insert(path.clone(), Some(identity.clone()));
            results.insert(path.clone(), ProbeOutcome::Pending);
            local.push((path.clone(), identity));
        } else {
            identities.insert(path.clone(), None);
            results.insert(path.clone(), ProbeOutcome::Unavailable);
        }
    }

    let batch_id = NEXT_BATCH_ID.fetch_add(1, Ordering::Relaxed);
    let mut pending: HashMap<String, InflightKey> = HashMap::with_capacity(local.len());
    let (tx, rx) = mpsc::channel();
    for (path, identity) in local {
        let key: InflightKey = (identity, normalize_mount(&path).to_path_buf());
        let action = {
            let Ok(mut map) = inflight.lock() else {
                continue;
            };
            if let Some(waiters) = map.get_mut(&key) {
                waiters.push((batch_id, path.clone(), tx.clone()));
                ProbeAction::Joined
            } else if map.len() >= MAX_INFLIGHT {
                ProbeAction::Capped
            } else {
                map.insert(key.clone(), vec![(batch_id, path.clone(), tx.clone())]);
                ProbeAction::Spawn
            }
        };
        if action == ProbeAction::Capped {
            continue;
        }
        pending.insert(path.clone(), key.clone());
        if action != ProbeAction::Spawn {
            continue;
        }
        let inflight_worker = Arc::clone(&inflight);
        let reader = Arc::clone(&reader);
        let probe_path = path.clone();
        let key_worker = key.clone();
        let spawned = std::thread::Builder::new()
            .name("flea-drive-usage".into())
            .spawn(move || {
                let mut guard = ProbeGuard {
                    inflight: inflight_worker,
                    key: key_worker,
                    outcome: None,
                };
                let outcome = match reader(Path::new(&probe_path))
                    .and_then(|(bavail, blocks)| DriveUsage::from_blocks(bavail, blocks))
                {
                    Some(usage) => ProbeOutcome::Usage(usage),
                    None => ProbeOutcome::Unavailable,
                };
                guard.outcome = Some(outcome);
            });
        if spawned.is_err() {
            let waiters = inflight
                .lock()
                .ok()
                .and_then(|mut map| map.remove(&key))
                .unwrap_or_default();
            for (_, waiter_path, waiter_tx) in waiters {
                let _ = waiter_tx.send((waiter_path, ProbeOutcome::Pending));
            }
        }
    }
    drop(tx);

    let mut remaining_pending = pending.len();
    if remaining_pending > 0 {
        let deadline = Instant::now() + timeout;
        while remaining_pending > 0 {
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                break;
            };
            match rx.recv_timeout(remaining) {
                Ok((path, outcome)) => {
                    pending.remove(&path);
                    results.insert(path, outcome);
                    remaining_pending -= 1;
                }
                Err(_) => break,
            }
        }
        while let Ok((path, outcome)) = rx.try_recv() {
            pending.remove(&path);
            results.insert(path, outcome);
        }
        if !pending.is_empty()
            && let Ok(mut map) = inflight.lock()
        {
            for key in pending.values() {
                if let Some(waiters) = map.get_mut(key) {
                    waiters.retain(|(id, _, _)| *id != batch_id);
                }
            }
        }
    }

    unique
        .into_iter()
        .map(|path| {
            let mount = identities.remove(&path).flatten();
            let outcome = results.remove(&path).unwrap_or(ProbeOutcome::Unavailable);
            MountProbe {
                path,
                mount,
                outcome,
            }
        })
        .collect()
}

#[cfg(test)]
#[path = "drive_usage_guard_tests.rs"]
mod guard_tests;
#[cfg(test)]
#[path = "drive_usage_tests.rs"]
mod tests;
