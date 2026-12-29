// Mount-aware tag reads: short-circuits uniform no-xattr remote mounts, bounds remote readers by silence, and marks transport errors unread.
use crate::backend::{extclass, iomount, mountinfo, tags};
use foldhash::quality::RandomState;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

// Smaller remote groups keep cancellations snappy while bounded readers overlap network RTTs.
pub(crate) const TAG_CHUNK: usize = 32;
pub(super) const REMOTE_READERS: usize = 8;
// Process-wide ceiling on in-flight remote tag reader threads so stuck mounts cannot accumulate threads.
const MAX_LIVE_WORKERS: usize = 16;
const STOP_POLL: Duration = Duration::from_millis(50);

pub(super) type ReadFn = Arc<dyn Fn(&Path) -> Result<Vec<String>, i32> + Send + Sync>;

static LIVE_WORKERS: AtomicUsize = AtomicUsize::new(0);

struct WorkerSlot;

impl WorkerSlot {
    fn try_acquire() -> Option<Self> {
        LIVE_WORKERS.try_update(Ordering::AcqRel, Ordering::Acquire, |n| (n < MAX_LIVE_WORKERS).then_some(n + 1)).ok().map(|_| WorkerSlot)
    }
}
impl Drop for WorkerSlot {
    fn drop(&mut self) { LIVE_WORKERS.fetch_sub(1, Ordering::AcqRel); }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ChunkOutcome {
    Done,
    Partial,
    Unsupported,
    Failed,
    Stopped,
}

struct MountSpec {
    path: PathBuf,
    remote: bool,
    // True only for remote filesystem types whose driver or protocol has no per-file user xattr support.
    uniform_enotsup: bool,
}

// Remote filesystem types known to refuse user xattrs across the whole mount, so one ENOTSUP settles it.
// Local mounts (btrfs, overlay, ext4, tmpfs) and pooled or mixed remotes (mergerfs, nfs4, cifs, s3fs) never short-circuit.
const UNIFORM_ENOTSUP_REMOTE: &[&str] = &[
    "fuse.sshfs", "fuse.rclone", "fuse.curlftpfs", "fuse.davfs2", "davfs",
    "fuse.gvfsd-fuse", "fuse.smbnetfs", "fuse.gcsfuse", "fuse.protondrive",
];

fn mount_is_uniform_enotsup(path: &Path, body: &str) -> bool {
    mountinfo::mount_type_in(path, body).is_some_and(|fs| fstype_is_uniform_enotsup(&fs))
}

fn fstype_is_uniform_enotsup(fs: &str) -> bool {
    UNIFORM_ENOTSUP_REMOTE.iter().any(|kind| kind.eq_ignore_ascii_case(fs))
}

// The same for the mount a file's device names; a device the mount table does not know settles nothing.
pub(crate) fn dev_is_uniform_enotsup(dev: u64) -> bool {
    #[cfg(test)]
    mountinfo::DEV_LOOKUPS.with(|lookups| lookups.set(lookups.get() + 1));
    iomount::mount_table().is_ok_and(|table| table.by_dev(dev).is_some_and(|m| fstype_is_uniform_enotsup(m.fstype())))
}

// Mount-wide disconnects where every further file on this mount will fail the same way.
fn is_mount_dead_error(code: i32) -> bool {
    matches!(
        code,
        libc::ENOTCONN | libc::ETIMEDOUT | libc::EHOSTDOWN | libc::EHOSTUNREACH
            | libc::ENETDOWN | libc::ENETUNREACH | libc::ECONNRESET | libc::ECONNABORTED | libc::ESHUTDOWN
    )
}

// Transport and mount errors mean tags could not be read, so the row stays unread (partial), never untagged.
fn is_transport_error(code: i32) -> bool {
    is_mount_dead_error(code) || matches!(code, libc::EIO | libc::ESTALE)
}

// Where the tags of a scope's rows are read: a row under any nested mount follows that mount's own remote/xattr state.
pub(crate) struct Bound {
    scope: PathBuf,
    // Index 0 is the scope's enclosing mount; indices 1.. are unique mounts strictly below `scope`.
    mounts: Vec<MountSpec>,
    // Relative path bytes below `scope` -> index into `mounts` for O(depth) folder classification.
    by_rel: HashMap<Vec<u8>, usize, RandomState>,
    // Parent folder bytes of each key in `by_rel`, so folders with no direct child mounts skip per-row lookups.
    mount_parents: HashSet<Vec<u8>, RandomState>,
    has_remote: bool,
    any_unsupported: AtomicBool,
    unsupported: Mutex<HashSet<PathBuf, RandomState>>,
    probed: Mutex<HashSet<PathBuf, RandomState>>,
    #[cfg(test)]
    test_reader: Option<ReadFn>,
}

impl Bound {
    pub(crate) fn new(scope: &Path, body: &str) -> Bound {
        let scope_remote = iomount::is_remote(scope, body);
        let scope_mount = if body.is_empty() { scope.to_path_buf() } else { iomount::mount_key(scope, body) };
        let scope_uniform = scope_remote && mount_is_uniform_enotsup(scope, body);
        let mut mounts = vec![MountSpec { path: scope_mount, remote: scope_remote, uniform_enotsup: scope_uniform }];
        let mut by_rel = HashMap::default();
        let mut mount_parents = HashSet::default();
        let mut has_remote = scope_remote;
        for (mount, _) in mountinfo::mounts_in(body) {
            if mount == scope { continue; }
            let Ok(rel) = mount.strip_prefix(scope) else { continue; };
            let rel_bytes = rel.as_os_str().as_bytes();
            if rel_bytes.is_empty() || by_rel.contains_key(rel_bytes) { continue; }
            let idx = mounts.len();
            let remote = iomount::is_remote(&mount, body);
            let uniform_enotsup = remote && mount_is_uniform_enotsup(&mount, body);
            has_remote |= remote;
            mount_parents.insert(parent_dir(rel_bytes).to_vec());
            by_rel.insert(rel_bytes.to_vec(), idx);
            mounts.push(MountSpec { path: mount, remote, uniform_enotsup });
        }
        Bound {
            scope: scope.to_path_buf(), mounts, by_rel, mount_parents, has_remote,
            any_unsupported: AtomicBool::new(false),
            unsupported: Mutex::new(HashSet::default()),
            probed: Mutex::new(HashSet::default()),
            #[cfg(test)] test_reader: None,
        }
    }

    #[cfg(test)]
    pub(super) fn with_reader(mut self, reader: ReadFn) -> Self {
        self.test_reader = Some(reader);
        self
    }

    #[cfg(test)]
    pub(super) fn is_pure_local(&self) -> bool {
        !self.mounts[0].remote && self.by_rel.is_empty()
    }

    // Local rows read direct, remote rows read in bounded silence-watched groups, and uniform no-xattr remote mounts short-circuit.
    pub(crate) fn read(&self, rels: &[Vec<u8>], stop: &Arc<AtomicBool>) -> Vec<Option<Vec<String>>> {
        #[cfg(test)]
        if let Some(reader) = &self.test_reader {
            return self.read_with(rels, stop, Arc::clone(reader), iomount::CALL_DEADLINE);
        }
        self.read_with(rels, stop, Arc::new(tags::read_names), iomount::CALL_DEADLINE)
    }

    pub(crate) fn read_with(
        &self,
        rels: &[Vec<u8>],
        stop: &Arc<AtomicBool>,
        read_one: ReadFn,
        deadline: Duration,
    ) -> Vec<Option<Vec<String>>> {
        let mut out: Vec<Option<Vec<String>>> = vec![None; rels.len()];
        if stop.load(Ordering::Relaxed) || rels.is_empty() {
            return out;
        }
        if !self.has_remote {
            for (at, rel) in rels.iter().enumerate() {
                if stop.load(Ordering::Relaxed) { return out; }
                let path = self.scope.join(OsStr::from_bytes(rel));
                let res = read_one(&path);
                if stop.load(Ordering::Relaxed) { return out; }
                out[at] = local_slot(res);
            }
            return out;
        }
        let mut remote: BTreeMap<PathBuf, (bool, Vec<usize>)> = BTreeMap::new();
        let mut last_dir: Option<&[u8]> = None;
        let mut dir_idx = 0usize;
        let mut dir_has_child = false;
        for (at, rel) in rels.iter().enumerate() {
            if stop.load(Ordering::Relaxed) { return out; }
            let dir = parent_dir(rel);
            if last_dir != Some(dir) {
                dir_idx = self.mount_for_dir(dir);
                dir_has_child = self.mount_parents.contains(dir);
                last_dir = Some(dir);
            }
            let idx = if dir_has_child {
                self.by_rel.get(rel.as_slice()).copied().unwrap_or(dir_idx)
            } else {
                dir_idx
            };
            let spec = &self.mounts[idx];
            if spec.remote {
                let path = self.scope.join(OsStr::from_bytes(rel));
                let key = extclass::gvfs_root(&path).unwrap_or_else(|| spec.path.clone());
                let entry = remote.entry(key).or_insert_with(|| (spec.uniform_enotsup, Vec::new()));
                entry.0 &= spec.uniform_enotsup;
                entry.1.push(at);
            } else {
                let path = self.scope.join(OsStr::from_bytes(rel));
                let res = read_one(&path);
                if stop.load(Ordering::Relaxed) { return out; }
                out[at] = local_slot(res);
            }
        }
        for (mount, (uniform_enotsup, rows)) in remote {
            if stop.load(Ordering::Relaxed) { return out; }
            self.read_remote_mount(&mount, uniform_enotsup, &rows, rels, &mut out, stop, &read_one, deadline);
        }
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn read_remote_mount(
        &self,
        mount: &Path,
        uniform_enotsup: bool,
        rows: &[usize],
        rels: &[Vec<u8>],
        out: &mut [Option<Vec<String>>],
        stop: &Arc<AtomicBool>,
        read_one: &ReadFn,
        deadline: Duration,
    ) {
        if uniform_enotsup && self.is_unsupported(mount) { fill_empty(rows, out); return; }
        for chunk in rows.chunks(TAG_CHUNK) {
            if stop.load(Ordering::Relaxed) { return; }
            if uniform_enotsup && self.is_unsupported(mount) { fill_empty(rows, out); return; }
            #[cfg(test)]
            iomount::note_call();
            if iomount::is_stuck(mount, iomount::STUCK_TTL) { return; }
            let rest = if !self.is_probed(mount) {
                match self.run_remote_group(mount, uniform_enotsup, &chunk[..1], rels, out, stop, read_one, 1, deadline) {
                    ChunkOutcome::Done => { self.mark_probed(mount); &chunk[1..] }
                    ChunkOutcome::Partial => &chunk[1..],
                    ChunkOutcome::Unsupported => { fill_empty(rows, out); return; }
                    ChunkOutcome::Failed => { self.clear_probed(mount); return; }
                    ChunkOutcome::Stopped => return,
                }
            } else {
                chunk
            };
            if rest.is_empty() { continue; }
            let workers = if self.is_probed(mount) { rest.len().min(REMOTE_READERS) } else { 1 };
            match self.run_remote_group(mount, uniform_enotsup, rest, rels, out, stop, read_one, workers, deadline) {
                ChunkOutcome::Done => { self.mark_probed(mount); }
                ChunkOutcome::Unsupported => { fill_empty(rows, out); return; }
                ChunkOutcome::Partial | ChunkOutcome::Failed => { self.clear_probed(mount); return; }
                ChunkOutcome::Stopped => return,
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn run_remote_group(
        &self,
        mount: &Path,
        uniform_enotsup: bool,
        chunk: &[usize],
        rels: &[Vec<u8>],
        out: &mut [Option<Vec<String>>],
        stop: &Arc<AtomicBool>,
        read_one: &ReadFn,
        max_workers: usize,
        deadline: Duration,
    ) -> ChunkOutcome {
        if stop.load(Ordering::Relaxed) { return ChunkOutcome::Stopped; }
        let paths: Arc<Vec<(usize, PathBuf)>> = Arc::new(
            chunk.iter().map(|&at| (at, self.scope.join(OsStr::from_bytes(&rels[at])))).collect(),
        );
        let (next, local_stop) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicBool::new(false)));
        let (tx, rx) = mpsc::channel();
        let mut spawned = 0usize;
        for _ in 0..max_workers {
            let Some(slot) = WorkerSlot::try_acquire() else { break };
            let (paths, next, stop, lstop, read_one, tx) = (
                Arc::clone(&paths), Arc::clone(&next), Arc::clone(stop),
                Arc::clone(&local_stop), Arc::clone(read_one), tx.clone(),
            );
            if std::thread::Builder::new().name("search-tags".into()).spawn(move || {
                let _slot = slot;
                while !stop.load(Ordering::Relaxed) && !lstop.load(Ordering::Relaxed) {
                    let Some((at, path)) = paths.get(next.fetch_add(1, Ordering::Relaxed)) else { break };
                    let res = read_one(path);
                    if stop.load(Ordering::Relaxed) || lstop.load(Ordering::Relaxed) { break; }
                    let stop_group = (uniform_enotsup && matches!(res, Err(code) if code == tags::ENOTSUP))
                        || matches!(res, Err(code) if is_mount_dead_error(code));
                    if stop_group { lstop.store(true, Ordering::Relaxed); }
                    if tx.send((*at, res)).is_err() || stop_group { break; }
                }
            }).is_ok() {
                spawned += 1;
            }
        }
        drop(tx);
        if spawned == 0 { return ChunkOutcome::Failed; }
        let (mut remaining, mut last_answer, mut any_answered) = (paths.len(), Instant::now(), false);
        while remaining > 0 {
            if stop.load(Ordering::Relaxed) {
                local_stop.store(true, Ordering::Relaxed);
                return ChunkOutcome::Stopped;
            }
            let elapsed = last_answer.elapsed();
            if elapsed >= deadline {
                local_stop.store(true, Ordering::Relaxed);
                iomount::mark_stuck(mount);
                return ChunkOutcome::Failed;
            }
            match rx.recv_timeout((deadline - elapsed).min(STOP_POLL)) {
                Ok((at, Ok(have))) => {
                    last_answer = Instant::now();
                    iomount::clear_stuck(mount);
                    out[at] = Some(have);
                    any_answered = true;
                    remaining -= 1;
                }
                Ok((at, Err(code))) if uniform_enotsup && code == tags::ENOTSUP => {
                    local_stop.store(true, Ordering::Relaxed);
                    iomount::clear_stuck(mount);
                    self.mark_unsupported(mount);
                    out[at] = Some(Vec::new());
                    return ChunkOutcome::Unsupported;
                }
                Ok((_, Err(code))) if is_mount_dead_error(code) => {
                    local_stop.store(true, Ordering::Relaxed);
                    return ChunkOutcome::Failed;
                }
                Ok((_, Err(code))) if is_transport_error(code) => {
                    last_answer = Instant::now();
                    remaining -= 1;
                }
                Ok((at, Err(_))) => {
                    last_answer = Instant::now();
                    iomount::clear_stuck(mount);
                    out[at] = Some(Vec::new());
                    any_answered = true;
                    remaining -= 1;
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return if stop.load(Ordering::Relaxed) { ChunkOutcome::Stopped } else { ChunkOutcome::Failed };
                }
            }
        }
        if any_answered { ChunkOutcome::Done } else { ChunkOutcome::Partial }
    }

    fn mount_for_dir(&self, dir: &[u8]) -> usize {
        if self.by_rel.is_empty() { return 0; }
        let mut cur = dir;
        while !cur.is_empty() {
            if let Some(&idx) = self.by_rel.get(cur) {
                return idx;
            }
            match cur.iter().rposition(|&b| b == b'/') {
                Some(pos) => cur = &cur[..pos],
                None => break,
            }
        }
        0
    }

    fn is_unsupported(&self, mount: &Path) -> bool {
        self.any_unsupported.load(Ordering::Acquire) && self.unsupported.lock().unwrap_or_else(|p| p.into_inner()).contains(mount)
    }
    fn mark_unsupported(&self, mount: &Path) {
        self.unsupported.lock().unwrap_or_else(|p| p.into_inner()).insert(mount.to_path_buf());
        self.any_unsupported.store(true, Ordering::Release);
    }
    fn is_probed(&self, mount: &Path) -> bool { self.probed.lock().unwrap_or_else(|p| p.into_inner()).contains(mount) }
    fn mark_probed(&self, mount: &Path) { self.probed.lock().unwrap_or_else(|p| p.into_inner()).insert(mount.to_path_buf()); }
    fn clear_probed(&self, mount: &Path) { self.probed.lock().unwrap_or_else(|p| p.into_inner()).remove(mount); }
}

fn local_slot(res: Result<Vec<String>, i32>) -> Option<Vec<String>> {
    match res {
        Ok(have) => Some(have),
        Err(code) if is_transport_error(code) => None,
        Err(_) => Some(Vec::new()),
    }
}

fn parent_dir(rel: &[u8]) -> &[u8] {
    match rel.iter().rposition(|&b| b == b'/') {
        Some(pos) => &rel[..pos],
        None => b"",
    }
}

fn fill_empty(rows: &[usize], out: &mut [Option<Vec<String>>]) {
    for &at in rows {
        if out[at].is_none() { out[at] = Some(Vec::new()); }
    }
}

#[cfg(test)]
pub(super) fn live_workers() -> usize {
    LIVE_WORKERS.load(Ordering::Acquire)
}
