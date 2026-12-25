// A restore batch confirms intents before claims and completed moves before durable completion markers.
use super::*;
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
}

impl Ticket {
    pub(super) fn keep(self, recovery: Recovery, effect: Option<Op>) {
        self.completed
            .borrow_mut()
            .push((self.index, effect, recovery));
    }
}

pub(in crate::backend::trashdelete) struct Cleanup {
    path: PathBuf,
    quarantine: File,
    parent: File,
    metadata: Option<Identity>,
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
            metadata,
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
        if let Some(expected) = &self.metadata
            && identity(&fd_path(&self.quarantine, OsStr::new("metadata")))
                .refuse(Outcome::RecordLeft(None), "Claimed metadata unreadable")?
                != *expected
            {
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

pub(in crate::backend::trashdelete) struct Batch {
    op: Op,
    devices: BTreeMap<u64, File>,
    records: BTreeMap<u64, File>,
    completed: Rc<RefCell<Completed>>,
}

impl Default for Batch {
    fn default() -> Self {
        Self::for_op(Op::Restore)
    }
}

impl Batch {
    pub fn for_op(op: Op) -> Self {
        Self {
            op,
            devices: BTreeMap::new(),
            records: BTreeMap::new(),
            completed: Rc::new(RefCell::new(Vec::new())),
        }
    }

    pub fn ticket(&self, index: usize) -> Ticket {
        Ticket {
            index,
            completed: self.completed.clone(),
        }
    }

    pub fn include(&mut self, recovery: &Recovery, files: &File) -> Result<(), Refusal> {
        #[cfg(test)]
        if FAIL.with(|fail| match fail.borrow().as_deref() {
            Some("include") => true,
            Some("later include") => !self.records.is_empty(),
            _ => false,
        }) {
            return Err(Refusal::new(
                Outcome::NoRecord(self.op),
                "Injected recovery batch include failure.",
            ));
        }
        for file in [recovery.record.file(), files] {
            hold(&mut self.devices, file, self.op)?;
        }
        hold(&mut self.records, recovery.record.file(), self.op)
    }

    pub fn prepare(&self) -> Result<(), Refusal> {
        confirm(&self.devices, self.op, "preparation")
            .map_err(|error| error.wrap(Outcome::NoRecord(self.op)))
    }

    pub fn finish(self) -> Vec<(usize, Refusal)> {
        let completed = std::mem::take(&mut *self.completed.borrow_mut());
        if completed.is_empty() {
            return Vec::new();
        }
        let mut failures = Vec::new();
        if self.op == Op::Restore
            && let Err(error) = confirm(&self.devices, self.op, "completed moves")
        {
            return completed
                .into_iter()
                .map(|(index, effect, _)| (index, error.wrap(Outcome::RecordLeft(effect))))
                .collect();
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
        if let Err(error) = confirm(&self.devices, self.op, "empty quarantines") {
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
        if let Err(error) = confirm(&self.records, self.op, "completion markers") {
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

// Local kernel filesystems flush whole-superblock metadata on syncfs; FUSE and network mounts keep per-file fsync.
pub(in crate::backend::trashdelete) fn supports_syncfs(file: &File) -> bool {
    #[cfg(test)]
    if super::super::file_claim::simulated_fuse() || NO_SYNCFS.with(|flag| flag.get()) {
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
    #[cfg(test)]
    if super::super::file_claim::simulated_fuse() || NO_SYNCFS.with(|flag| flag.get()) {
        return false;
    }
    let mut probe = path;
    while !probe.exists() {
        let Some(parent) = probe.parent() else {
            return false;
        };
        probe = parent;
    }
    crate::backend::fsinfo::magic_of(probe).is_some_and(magic_supports_syncfs)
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

fn confirm(devices: &BTreeMap<u64, File>, op: Op, phase: &str) -> Result<(), Refusal> {
    #[cfg(test)]
    PROBE.with(|probe| probe.borrow_mut().push(phase.to_string()));
    #[cfg(test)]
    if FAIL.with(|fail| fail.borrow().as_deref() == Some(phase)) {
        return Err(left(
            "Injected recovery batch confirmation failure.",
            "the filesystem did not confirm the changes",
        ));
    }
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
}

#[cfg(test)]
thread_local! {
    pub(in crate::backend::trashdelete) static PROBE: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    pub(in crate::backend::trashdelete) static FAIL: RefCell<Option<String>> = const { RefCell::new(None) };
    pub(in crate::backend::trashdelete) static SYNCFS_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub(in crate::backend::trashdelete) static NO_SYNCFS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
