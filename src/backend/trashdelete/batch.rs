// A restore batch confirms intents before claims and completed moves before durable completion markers.
use super::super::file_claim::FileClaim;
use super::*;
#[path = "batch_fsync.rs"]
mod fsync;
#[cfg(test)]
pub(in crate::backend::trashdelete) use fsync::{BTRFS_SYNCFS_MIN, FSYNC_CALLS, FSYNC_DIRS, TEST_FS_MAGIC};
pub(in crate::backend::trashdelete) use fsync::{restore_uses_syncfs, supports_syncfs, supports_syncfs_path};
use fsync::{sync_empty, sync_markers, sync_moved, DirSet, PrepTargets};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::os::unix::fs::MetadataExt;
use std::os::unix::io::AsRawFd;
use std::rc::Rc;

type Completed = Vec<(usize, Option<Op>, Recovery)>;

#[derive(Clone)]
pub(in crate::backend::trashdelete) struct Ticket {
    index: usize,
    completed: Rc<RefCell<Completed>>,
    moved_dirs: Option<Rc<RefCell<DirSet>>>,
}

impl Ticket {
    pub(super) fn keep(self, recovery: Recovery, effect: Option<Op>) {
        self.completed
            .borrow_mut()
            .push((self.index, effect, recovery));
    }

    pub(in crate::backend::trashdelete) fn tracks_dirs(&self) -> bool {
        self.moved_dirs.is_some()
    }

    pub(in crate::backend::trashdelete) fn touch_dir_owned(&self, dir: File) {
        if let Some(dirs) = &self.moved_dirs {
            dirs.borrow_mut().insert_owned(dir);
        }
    }
}

enum ClaimedMetadata {
    Exact(Identity),
    Held(FileClaim),
}

pub(in crate::backend::trashdelete) struct Cleanup {
    path: PathBuf,
    quarantine: File,
    parent: File,
    metadata: Option<ClaimedMetadata>,
}

impl Cleanup {
    pub(super) fn new(
        quarantine: &File,
        parent: &File,
        metadata: Option<Identity>,
    ) -> Result<Self, Refusal> {
        Ok(Self {
            path: std::fs::read_link(format!("/proc/self/fd/{}", quarantine.as_raw_fd())).refuse(
                Outcome::RecordLeft(None),
                "Could not retain quarantine path",
            )?,
            quarantine: quarantine
                .try_clone()
                .refuse(Outcome::RecordLeft(None), "Could not retain quarantine")?,
            parent: parent
                .try_clone()
                .refuse(Outcome::RecordLeft(None), "Could not retain Trash folder")?,
            metadata: metadata.map(ClaimedMetadata::Exact),
        })
    }

    fn unchanged(&self) -> Result<(), Refusal> {
        unchanged_quarantine(&self.path, &self.quarantine)
    }

    pub(super) fn validate(&self) -> Result<(), Refusal> {
        self.unchanged()?;
        let entries = std::fs::read_dir(fd_path(&self.quarantine, OsStr::new(".")))
            .refuse(Outcome::RecordLeft(None), "Quarantine unreadable")?;
        for entry in entries {
            let entry = entry.refuse(Outcome::RecordLeft(None), "Quarantine unreadable")?;
            if self.metadata.is_none() || entry.file_name() != "metadata" {
                return Err(left(
                    "Recovery quarantine holds unexpected items; it was preserved.",
                    "it still holds items",
                ));
            }
        }
        let name = OsStr::new("metadata");
        let valid = match &self.metadata {
            Some(ClaimedMetadata::Held(held)) => held.matches_claim(&self.quarantine, name)?,
            Some(ClaimedMetadata::Exact(expected)) => {
                identity(&fd_path(&self.quarantine, name))
                    .refuse(Outcome::RecordLeft(None), "Claimed metadata unreadable")?
                    == *expected
            }
            None => true,
        };
        if !valid {
            return Err(left(
                "Claimed Trash metadata changed; it was preserved.",
                "the Trash record changed",
            ));
        }
        Ok(())
    }

    fn clear_metadata(&self) -> Result<(), Refusal> {
        self.validate()?;
        if self.metadata.is_some() {
            std::fs::remove_file(fd_path(&self.quarantine, OsStr::new("metadata"))).refuse(
                Outcome::RecordLeft(None),
                "Could not remove confirmed Trash metadata",
            )?;
        }
        Ok(())
    }

    fn remove(&self) -> Result<(), Refusal> {
        self.unchanged()?;
        std::fs::remove_dir(&self.path).refuse(
            Outcome::RecordLeft(None),
            "Could not remove empty recovery quarantine",
        )?;
        if !syncs::held_open(&self.parent) {
            self.parent.sync_all().refuse(
                Outcome::RecordLeft(None),
                "Could not sync recovery quarantine removal",
            )?;
        }
        Ok(())
    }
}

impl Recovery {
    pub(in crate::backend::trashdelete) fn defer_claimed_metadata(
        &mut self,
        quarantine: &File,
        parent: &File,
        held: FileClaim,
    ) -> Result<bool, Refusal> {
        if self.batch.is_none() {
            return Ok(false);
        }
        let mut cleanup = Cleanup::new(quarantine, parent, None)?;
        cleanup.metadata = Some(ClaimedMetadata::Held(held));
        cleanup.validate()?;
        self.cleanup = Some(cleanup);
        Ok(true)
    }
}

pub(in crate::backend::trashdelete) struct Batch {
    op: Op,
    use_syncfs: bool,
    included: usize,
    devices: BTreeMap<u64, File>,
    records: BTreeMap<u64, File>,
    prep: RefCell<PrepTargets>,
    moved_dirs: Option<Rc<RefCell<DirSet>>>,
    completed: Rc<RefCell<Completed>>,
}

impl Default for Batch {
    fn default() -> Self {
        Self::for_op(Op::Restore)
    }
}

impl Batch {
    pub fn for_op(op: Op) -> Self {
        Self::new(op, op == Op::Delete)
    }

    pub fn for_restore(use_syncfs: bool) -> Self {
        Self::new(Op::Restore, use_syncfs)
    }

    fn new(op: Op, use_syncfs: bool) -> Self {
        Self {
            op,
            use_syncfs,
            included: 0,
            devices: BTreeMap::new(),
            records: BTreeMap::new(),
            prep: RefCell::new(PrepTargets::default()),
            moved_dirs: (!use_syncfs).then(|| Rc::new(RefCell::new(DirSet::default()))),
            completed: Rc::new(RefCell::new(Vec::new())),
        }
    }

    pub fn ticket(&self, index: usize) -> Ticket {
        Ticket {
            index,
            completed: self.completed.clone(),
            moved_dirs: self.moved_dirs.clone(),
        }
    }

    pub fn include(&mut self, recovery: &Recovery, files: &File) -> Result<(), Refusal> {
        #[cfg(test)]
        if FAIL.with(|fail| match fail.borrow().as_deref() {
            Some("include") => true,
            Some("later include") => self.included > 0,
            _ => false,
        }) {
            return Err(Refusal::new(
                Outcome::NoRecord(self.op),
                "Injected recovery batch include failure.",
            ));
        }
        if self.use_syncfs {
            for file in [recovery.record.file(), files] {
                hold(&mut self.devices, file, self.op)?;
            }
            hold(&mut self.records, recovery.record.file(), self.op)?;
        } else {
            self.prep.borrow_mut().include(recovery, files, self.op)?;
        }
        self.included += 1;
        Ok(())
    }

    pub fn prepare(&self) -> Result<(), Refusal> {
        let result = if self.use_syncfs {
            confirm(&self.devices, self.op, "preparation")
        } else {
            confirm_phase("preparation", || {
                self.prep.borrow_mut().sync_all(self.op, "preparation")
            })
        };
        result.map_err(|error| error.wrap(Outcome::NoRecord(self.op)))
    }

    pub fn finish(self) -> Vec<(usize, Refusal)> {
        let completed = std::mem::take(&mut *self.completed.borrow_mut());
        if completed.is_empty() {
            return Vec::new();
        }
        let mut failures = Vec::new();
        if self.op == Op::Restore {
            let moved = if self.use_syncfs {
                confirm(&self.devices, self.op, "completed moves")
            } else {
                confirm_phase("completed moves", || {
                    sync_moved(self.moved_dirs.as_ref(), &completed, self.op)
                })
            };
            if let Err(error) = moved {
                return completed
                    .into_iter()
                    .map(|(index, effect, _)| (index, error.wrap(Outcome::RecordLeft(effect))))
                    .collect();
            }
        }
        let mut emptied = Vec::new();
        for (index, effect, mut recovery) in completed {
            let written = recovery
                .cleanup
                .take()
                .ok_or_else(|| {
                    left(
                        "Recovery has no completed quarantine.",
                        "the temporary folder is unavailable",
                    )
                })
                .and_then(|cleanup| {
                    cleanup.clear_metadata()?;
                    Ok(cleanup)
                });
            match written {
                Ok(cleanup) => emptied.push((index, effect, recovery, cleanup)),
                Err(error) => failures.push((index, error.wrap(Outcome::RecordLeft(effect)))),
            }
        }
        let empty_confirm = if self.use_syncfs {
            confirm(&self.devices, self.op, "empty quarantines")
        } else {
            confirm_phase("empty quarantines", || sync_empty(&emptied, self.op))
        };
        if let Err(error) = empty_confirm {
            failures.extend(
                emptied
                    .into_iter()
                    .map(|(index, effect, _, _)| (index, error.wrap(Outcome::RecordLeft(effect)))),
            );
            return failures;
        }
        let mut ready = Vec::new();
        for (index, effect, mut recovery, cleanup) in emptied {
            match recovery.record.append(FINISHED) {
                Ok(()) => ready.push((index, effect, recovery, cleanup)),
                Err(error) => failures.push((
                    index,
                    left(&error, "the recovery record could not be written")
                        .wrap(Outcome::RecordLeft(effect)),
                )),
            }
        }
        let marker_confirm = if self.use_syncfs {
            confirm(&self.records, self.op, "completion markers")
        } else {
            confirm_phase("completion markers", || sync_markers(&ready, self.op))
        };
        if let Err(error) = marker_confirm {
            failures.extend(
                ready
                    .into_iter()
                    .map(|(index, effect, _, _)| (index, error.wrap(Outcome::RecordLeft(effect)))),
            );
            return failures;
        }
        for (index, effect, recovery, cleanup) in ready {
            let result = cleanup.remove().and_then(|()| recovery.complete());
            if let Err(error) = result {
                let outcome = match error.outcome() {
                    Outcome::RecordUnconfirmed(_) => Outcome::RecordUnconfirmed(effect),
                    _ => Outcome::RecordLeft(effect),
                };
                failures.push((index, error.wrap(outcome)));
            }
        }
        failures
    }
}

fn hold(devices: &mut BTreeMap<u64, File>, file: &File, op: Op) -> Result<(), Refusal> {
    let device = file
        .metadata()
        .refuse(
            Outcome::NoRecord(op),
            "Could not inspect recovery filesystem",
        )?
        .dev();
    if let std::collections::btree_map::Entry::Vacant(entry) = devices.entry(device) {
        entry.insert(file.try_clone().refuse(
            Outcome::NoRecord(op),
            "Could not retain recovery filesystem",
        )?);
    }
    Ok(())
}

unsafe extern "C" {
    fn syncfs(fd: i32) -> i32;
}

fn confirm_phase(
    #[cfg_attr(not(test), allow(unused_variables))] phase: &str,
    work: impl FnOnce() -> Result<(), Refusal>,
) -> Result<(), Refusal> {
    #[cfg(test)]
    PROBE.with(|probe| probe.borrow_mut().push(phase.to_string()));
    #[cfg(test)]
    if FAIL.with(|fail| fail.borrow().as_deref() == Some(phase)) {
        return Err(left(
            "Injected recovery batch confirmation failure.",
            "the filesystem did not confirm the changes",
        ));
    }
    work()
}

fn confirm(devices: &BTreeMap<u64, File>, op: Op, phase: &str) -> Result<(), Refusal> {
    confirm_phase(phase, || {
        let kind = match op {
            Op::Restore => "restore",
            Op::Delete => "delete",
        };
        for file in devices.values() {
            #[cfg(test)]
            SYNCFS_CALLS.with(|count| count.set(count.get() + 1));
            // SAFETY: the descriptor is held throughout the filesystem confirmation.
            if unsafe { syncfs(file.as_raw_fd()) } != 0 {
                let error = std::io::Error::last_os_error();
                return Err(Refusal::os(
                    Outcome::RecordLeft(None),
                    &format!("Could not confirm {kind} batch {phase}"),
                    &error,
                ));
            }
        }
        Ok(())
    })
}

#[cfg(test)]
thread_local! {
    pub(in crate::backend::trashdelete) static PROBE: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    pub(in crate::backend::trashdelete) static FAIL: RefCell<Option<String>> = const { RefCell::new(None) };
    pub(in crate::backend::trashdelete) static SYNCFS_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub(in crate::backend::trashdelete) static NO_SYNCFS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
