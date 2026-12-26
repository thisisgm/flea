// Per-file and per-folder fsync confirmation and filesystem syncfs policy for recovery batches.
use super::super::*;
use super::{Cleanup, Completed};
#[cfg(test)]
use super::{FAIL, NO_SYNCFS};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::os::unix::fs::MetadataExt;
use std::os::unix::io::AsRawFd;
use std::rc::Rc;

// Measured on Btrfs: below 16 items, fsync avoids stalls of many seconds behind another writer;
// from 16 items up, syncfs saves 9x to 45x of the disk flushes on a quiet disk.
pub(in crate::backend::trashdelete) const BTRFS_SYNCFS_MIN: usize = 16;

#[derive(Default)]
pub(super) struct DirSet {
    by_node: BTreeMap<(u64, u64), File>,
    extra: Vec<File>,
}

impl DirSet {
    pub(super) fn insert_owned(&mut self, dir: File) {
        match dir.metadata() {
            Ok(meta) => {
                self.by_node.entry((meta.dev(), meta.ino())).or_insert(dir);
            }
            Err(_) => self.extra.push(dir),
        }
    }

    pub(super) fn insert_cloned(&mut self, dir: &File, op: Op) -> Result<(), Refusal> {
        let meta = dir.metadata().refuse(
            Outcome::NoRecord(op),
            "Could not inspect recovery directory",
        )?;
        if let std::collections::btree_map::Entry::Vacant(entry) =
            self.by_node.entry((meta.dev(), meta.ino()))
        {
            entry.insert(
                dir.try_clone()
                    .refuse(Outcome::NoRecord(op), "Could not retain recovery directory")?,
            );
        }
        Ok(())
    }

    pub(super) fn sync_all(&self, op: Op, phase: &str) -> Result<(), Refusal> {
        for dir in self.by_node.values().chain(self.extra.iter()) {
            sync_fd(dir, op, phase)?;
        }
        Ok(())
    }

    pub(super) fn clear(&mut self) {
        self.by_node.clear();
        self.extra.clear();
    }
}

#[derive(Default)]
pub(super) struct PrepTargets {
    records: Vec<File>,
    dirs: DirSet,
    record_roots: BTreeSet<PathBuf>,
}

impl PrepTargets {
    pub(super) fn include(
        &mut self,
        recovery: &Recovery,
        files: &File,
        op: Op,
    ) -> Result<(), Refusal> {
        self.records.push(
            recovery
                .record
                .file()
                .try_clone()
                .refuse(Outcome::NoRecord(op), "Could not retain recovery record")?,
        );
        self.dirs.insert_cloned(files, op)?;
        let root = recovery.path.parent().ok_or_else(|| {
            Refusal::new(Outcome::NoRecord(op), "Missing recovery folder.")
                .because("the recovery folder is not valid")
        })?;
        if self.record_roots.insert(root.to_path_buf()) {
            let dir = open_dir(root).map_err(|refusal| refusal.wrap(Outcome::NoRecord(op)))?;
            self.dirs.insert_owned(dir);
        }
        Ok(())
    }

    pub(super) fn sync_all(&mut self, op: Op, phase: &str) -> Result<(), Refusal> {
        kick_writeback(self.records.iter());
        for file in &self.records {
            sync_fd(file, op, phase)?;
        }
        self.dirs.sync_all(op, phase)?;
        self.records.clear();
        self.dirs.clear();
        self.record_roots.clear();
        Ok(())
    }
}

pub(super) fn sync_moved(
    moved_dirs: Option<&Rc<RefCell<DirSet>>>,
    completed: &Completed,
    op: Op,
) -> Result<(), Refusal> {
    if let Some(dirs) = moved_dirs {
        let mut dirs = dirs.borrow_mut();
        for (_, _, recovery) in completed {
            if let Some(cleanup) = &recovery.cleanup {
                dirs.insert_cloned(&cleanup.parent, op)
                    .map_err(|e| e.wrap(Outcome::RecordLeft(None)))?;
            }
        }
        dirs.sync_all(op, "completed moves")?;
        dirs.clear();
    }
    for (_, _, recovery) in completed {
        if let Some(cleanup) = &recovery.cleanup {
            sync_fd(&cleanup.quarantine, op, "completed moves")?;
        }
    }
    Ok(())
}

pub(super) fn sync_empty(
    emptied: &[(usize, Option<Op>, Recovery, Cleanup)],
    op: Op,
) -> Result<(), Refusal> {
    for (_, _, _, cleanup) in emptied {
        sync_fd(&cleanup.quarantine, op, "empty quarantines")?;
    }
    Ok(())
}

pub(super) fn sync_markers(
    ready: &[(usize, Option<Op>, Recovery, Cleanup)],
    op: Op,
) -> Result<(), Refusal> {
    kick_writeback(
        ready
            .iter()
            .map(|(_, _, recovery, _)| recovery.record.file()),
    );
    for (_, _, recovery, _) in ready {
        sync_fd(recovery.record.file(), op, "completion markers")?;
    }
    Ok(())
}

fn kick_writeback<'a>(files: impl IntoIterator<Item = &'a File>) {
    // Advisory writeback lets ext4 allocate and submit every record in one shared journal transaction before the first fsync.
    for file in files {
        // SAFETY: `file` stays open for the call; `sync_all` below is the durability barrier.
        unsafe {
            libc::sync_file_range(file.as_raw_fd(), 0, 0, libc::SYNC_FILE_RANGE_WRITE);
        }
    }
}

pub(super) fn sync_fd(file: &File, op: Op, phase: &str) -> Result<(), Refusal> {
    #[cfg(test)]
    {
        FSYNC_CALLS.with(|count| count.set(count.get() + 1));
        if file.metadata().is_ok_and(|meta| meta.is_dir())
            && let Ok(path) = std::fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd()))
        {
            FSYNC_DIRS.with(|dirs| dirs.borrow_mut().push((phase.to_string(), path)));
        }
    }
    let synced = file.sync_all();
    #[cfg(test)]
    let synced = if FAIL.with(|fail| fail.borrow().as_deref() == Some(&format!("fsync {phase}"))) {
        Err(std::io::Error::from_raw_os_error(libc::EIO))
    } else {
        synced
    };
    if let Err(error) = synced {
        let kind = match op {
            Op::Restore => "restore",
            Op::Delete => "delete",
        };
        return Err(Refusal::os(
            Outcome::RecordLeft(None),
            &format!("Could not confirm {kind} batch {phase}"),
            &error,
        ));
    }
    Ok(())
}

fn magic_supports_syncfs(magic: i64) -> bool {
    matches!(
        magic,
        0xEF53
            | 0x9123683E
            | 0x58465342
            | 0x2FC12FC1
            | 0xF2F52010
            | 0x4D44
            | 0x2011BAB0
            | 0x7366746E
            | 0x5346544E
            | 0x482B
            | 0x52654973
            | 0x01021994
            | 0x794C7630
            | 0xCA451A4E
            | 0x3153464A
            | 0x3434
            | 0x15013346
    )
}

// Fewest items for which a restore flushes the whole filesystem; only the measured ones ever sync file by file.
fn restore_syncfs_min(magic: Option<i64>) -> usize {
    match magic {
        // ext4 puts the records of one chunk into a single journal commit.
        Some(0xEF53) => usize::MAX,
        Some(0x9123683E) => BTRFS_SYNCFS_MIN,
        // XFS measured slower file by file; FUSE and network mounts may refuse to sync a folder.
        _ => 0,
    }
}

fn path_magic(path: &Path) -> Option<i64> {
    #[cfg(test)]
    if super::super::super::file_claim::simulated_fuse() || NO_SYNCFS.with(|flag| flag.get()) {
        return None;
    }
    #[cfg(test)]
    if let Some(magic) = TEST_FS_MAGIC.with(|slot| slot.get()) {
        return Some(magic);
    }
    let mut probe = path;
    while !probe.exists() {
        probe = probe.parent()?;
    }
    crate::backend::fsinfo::magic_of(probe)
}

// Local kernel filesystems flush whole-superblock metadata on syncfs; FUSE and network mounts keep per-file fsync.
pub(in crate::backend::trashdelete) fn supports_syncfs(file: &File) -> bool {
    #[cfg(test)]
    if super::super::super::file_claim::simulated_fuse() || NO_SYNCFS.with(|flag| flag.get()) {
        return false;
    }
    let mut buf: libc::statfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::fstatfs(file.as_raw_fd(), &mut buf) } != 0 {
        return false;
    }
    #[allow(clippy::unnecessary_cast)]
    magic_supports_syncfs(buf.f_type as i64)
}

pub(in crate::backend::trashdelete) fn supports_syncfs_path(path: &Path) -> bool {
    path_magic(path).is_some_and(magic_supports_syncfs)
}

pub(in crate::backend::trashdelete) fn restore_uses_syncfs<'a>(
    count: usize,
    recovery_root: &Path,
    parents: impl IntoIterator<Item = Option<&'a Path>>,
) -> bool {
    let mut min_for_syncfs = restore_syncfs_min(path_magic(recovery_root));
    let mut last: Option<&Path> = None;
    for parent in parents.into_iter().flatten() {
        if last != Some(parent) {
            min_for_syncfs = min_for_syncfs.min(restore_syncfs_min(path_magic(parent)));
            last = Some(parent);
        }
    }
    count >= min_for_syncfs
}

#[cfg(test)]
thread_local! {
    pub(in crate::backend::trashdelete) static FSYNC_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub(in crate::backend::trashdelete) static FSYNC_DIRS: RefCell<Vec<(String, PathBuf)>> = const { RefCell::new(Vec::new()) };
    pub(in crate::backend::trashdelete) static TEST_FS_MAGIC: std::cell::Cell<Option<i64>> = const { std::cell::Cell::new(None) };
}
