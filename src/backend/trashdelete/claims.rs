// Shared claims preserve the same checks for single operations and bounded restore batches.
use super::file_claim::FileClaim;
use super::lend::Locked;
use super::*;

#[path = "restore_many.rs"]
mod many;
#[path = "restore.rs"]
mod restore;
pub use many::{restore_many, RESTORE_BATCH_ITEMS};

struct Prepared {
    files: File,
    infos: File,
    quarantine: File,
    recovery: PathBuf,
    journal: Recovery,
    in_place: bool,
    payload_hold: Option<FileClaim>,
    metadata_hold: Option<FileClaim>,
}

pub(super) struct Claimed<'a> {
    pub(super) quarantine: &'a File,
    pub(super) files: &'a File,
    pub(super) in_place: bool,
    pub(super) payload_hold: Option<&'a FileClaim>,
    metadata_hold: Option<&'a FileClaim>,
}

impl Claimed<'_> {
    fn matches_payload(
        &self,
        expected: &Identity,
    ) -> Result<bool, Refusal> {
        Self::matches(self.quarantine, "payload", self.payload_hold, expected)
    }

    fn matches_metadata(
        &self,
        expected: &Identity,
    ) -> Result<bool, Refusal> {
        Self::matches(self.quarantine, "metadata", self.metadata_hold, expected)
    }

    fn matches(
        dir: &File,
        name: &str,
        hold: Option<&FileClaim>,
        expected: &Identity,
    ) -> Result<bool, Refusal> {
        let name = OsStr::new(name);
        match hold {
            Some(held) => held.matches_claim(dir, name),
            None => Ok(identity(&fd_path(dir, name)).ok().as_ref() == Some(expected)),
        }
    }

    fn matches_reader(
        &self,
        reader: &File,
        expected: &Identity,
    ) -> Result<bool, Refusal> {
        if let Some(held) = self.metadata_hold {
            return held.matches_reader(reader);
        }
        let metadata = reader
            .metadata()
            .changed("Claimed Trash metadata unreadable")?;
        Ok(Identity::of(&metadata) == *expected)
    }
}

fn confirm_again(detail: &str) -> Refusal {
    Refusal::new(Outcome::ConfirmAgain, detail)
}

fn claim_error(error: Refusal, op: Op, detail: &str) -> Refusal {
    if error.outcome() == &Outcome::ItemChanged {
        confirm_again(detail)
    } else {
        error.wrap(Outcome::Prepare(op))
    }
}

fn verify_claim(check: Result<bool, Refusal>, op: Op, detail: &str) -> Result<(), Refusal> {
    match check {
        Ok(true) => Ok(()),
        Ok(false) => Err(confirm_again(detail)),
        Err(error) => Err(claim_error(error, op, detail)),
    }
}

impl Reviewed {
    pub(super) fn claimed(
        &self,
        op: Op,
        recovery_root: &Path,
        destination: Option<&Path>,
        before_claim: impl FnOnce(),
        perform: impl FnOnce(&Claimed<'_>) -> Result<(), Refusal>,
    ) -> Result<(), Refusal> {
        self.prepare_claim(op, recovery_root, destination, None, file_claim::retains)
            .and_then(|prepared| self.claimed_prepared(op, prepared, before_claim, perform))
            .map_err(Refusal::logged)
    }
    fn prepare_claim<'a>(
        &'a self,
        op: Op,
        recovery_root: &Path,
        destination: Option<&Path>,
        batch: Option<recovery::batch::Ticket>,
        retains: impl FnOnce(&'a Path) -> bool,
    ) -> Result<Prepared, Refusal> {
        let parent = self.path.parent().changed("Missing Trash parent.")?;
        let files = open_dir(parent)?;
        let infos = open_dir(
            self.info
                .parent()
                .changed("Missing Trash metadata parent.")?,
        )?;
        let name = self.path.file_name().changed("Invalid Trash filename.")?;
        let info_name = self
            .info
            .file_name()
            .changed("Invalid Trash metadata name.")?;
        let detail = "Trash item changed; confirm again.";
        let (payload_hold, metadata_hold) = if retains(parent) {
            let payload = if self.payload.directory() {
                FileClaim::open_trash_directory(&files, name, &self.payload)
            } else {
                FileClaim::open_at(&files, name, &self.payload)
            }
            .map_err(|error| claim_error(error, op, detail))?;
            let metadata = FileClaim::open_at(&infos, info_name, &self.metadata)
                .map_err(|error| claim_error(error, op, detail))?;
            (Some(payload), Some(metadata))
        } else {
            if identity(&fd_path(&files, name)).changed("Trash item unreadable")? != self.payload
                || identity(&fd_path(&infos, info_name)).changed("Trash metadata unreadable")?
                    != self.metadata
            {
                return Err(confirm_again(detail));
            }
            (None, None)
        };
        let in_place = op == Op::Delete && self.payload.directory() && payload_hold.is_some();
        let quarantine_name = format!(
            ".flea-delete-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let quarantine_path = fd_path(&files, OsStr::new(&quarantine_name));
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(&quarantine_path)
            .map_err(|e| {
                Refusal::os(
                    Outcome::Prepare(op),
                    "Could not create Trash quarantine",
                    &e,
                )
            })?;
        let quarantine =
            open_dir(&quarantine_path).map_err(|refusal| refusal.wrap(Outcome::Prepare(op)))?;
        let recovery = parent.join(&quarantine_name);
        let journal = match Recovery::prepare(
            recovery_root,
            recovery::RecordInput {
                source: &self.path,
                parent: &files,
                payload: &self.payload,
                paired: Some((&self.info, &self.metadata, &infos)),
                quarantine_path: &recovery,
                quarantine: &quarantine,
                tree: if destination.is_some() {
                    None
                } else {
                    self.tree.as_ref()
                },
                destination,
                in_place,
            },
            batch,
        ) {
            Ok(journal) => journal,
            Err(error) => {
                let _ = std::fs::remove_dir(&quarantine_path);
                return Err(error.wrap(Outcome::NoRecord(op)));
            }
        };
        Ok(Prepared {
            files,
            infos,
            quarantine,
            recovery,
            journal,
            in_place,
            payload_hold,
            metadata_hold,
        })
    }
    fn claimed_prepared(
        &self,
        op: Op,
        prepared: Prepared,
        before_claim: impl FnOnce(),
        perform: impl FnOnce(&Claimed<'_>) -> Result<(), Refusal>,
    ) -> Result<(), Refusal> {
        let Prepared {
            files,
            infos,
            quarantine,
            recovery,
            mut journal,
            in_place,
            payload_hold,
            metadata_hold,
        } = prepared;
        let name = self.path.file_name().changed("Invalid Trash filename.")?;
        let info_name = self
            .info
            .file_name()
            .changed("Invalid Trash metadata name.")?;
        let quarantine_path = fd_path(
            &files,
            recovery.file_name().changed("Invalid quarantine name.")?,
        );
        let claimed = Claimed {
            quarantine: &quarantine,
            files: &files,
            in_place,
            payload_hold: payload_hold.as_ref(),
            metadata_hold: metadata_hold.as_ref(),
        };
        let cleanup = |mut journal: Recovery| {
            match journal.remove_empty(&quarantine_path, &quarantine, &files) {
                Ok(()) => settle(journal, op),
                Err(left) => {
                    left.logged();
                }
            }
        };
        before_claim();
        let detail = "Trash changed; no operation attempted. Confirm again.";
        let source = |hold: &Option<FileClaim>, parent, name| {
            verify_claim(
                hold.as_ref()
                    .map_or(Ok(true), |hold| hold.trash_source_matches(parent, name)),
                op,
                detail,
            )
        };
        if let Err(error) = source(&payload_hold, &files, name)
            .and_then(|()| source(&metadata_hold, &infos, info_name))
        {
            cleanup(journal);
            return Err(error);
        }
        // The item is the first record of its reviewed tree.
        let mut locked = match op {
            Op::Delete if !in_place => Locked::item(&files, name, &self.payload, 0, &quarantine),
            _ => Locked::default(),
        };
        if !in_place
            && let Err(error) = locked.claim_rename(&files, name, &quarantine, OsStr::new("payload"))
        {
            cleanup(journal);
            return Err(Refusal::new(
                Outcome::Prepare(op),
                format!("Could not claim Trash item: {}", error),
            )
            .because(error));
        }
        let info_claim = claim_rename_raw(&infos, info_name, &quarantine, OsStr::new("metadata"));
        let checked = match &info_claim {
            Ok(()) => (|| {
                if !in_place {
                    verify_claim(claimed.matches_payload(&self.payload), op, detail)?;
                }
                verify_claim(claimed.matches_metadata(&self.metadata), op, detail)
            })(),
            Err((ErrorKind::NotFound, _)) => Err(confirm_again(detail)),
            Err((_, reason)) => Err(Refusal::new(
                Outcome::Prepare(op),
                format!("Could not claim Trash metadata: {reason}"),
            )
            .because(reason.clone())),
        };
        let attempted = checked.is_ok();
        let removal = checked.and_then(|()| perform(&claimed));
        if let Err(error) = removal {
            let payload_back = match &payload_hold {
                // A folder emptied in place never moved, but its name may now hold another folder.
                Some(held) if in_place => {
                    info_claim.is_err()
                        || matches!(held.trash_source_matches(&files, name), Ok(true))
                }
                _ => locked
                    .rename(&quarantine, OsStr::new("payload"), &files, name)
                    .is_ok(),
            };
            // The metadata goes back only beside the item it describes.
            let returned = payload_back
                && (info_claim.is_err()
                    || rename(&quarantine, OsStr::new("metadata"), &infos, info_name).is_ok());
            if !returned {
                let outcome = if attempted {
                    Outcome::Stuck(op, recovery)
                } else {
                    Outcome::Kept(recovery)
                };
                return Err(error.wrap(outcome));
            }
            if info_claim.is_ok() {
                journal.touch_dir_owned(infos);
            }
            if !attempted {
                cleanup(journal);
                return Err(error);
            }
            if journal
                .remove_empty(&quarantine_path, &quarantine, &files)
                .is_err()
            {
                return Err(error.wrap(Outcome::StuckInTrash(op, recovery)));
            }
            if error.outcome() == &Outcome::Cancelled {
                finish(journal, op, false).map_err(Refusal::logged)?;
                return Err(error);
            }
            settle(journal, op);
            // A refusal that is a whole sentence already says what was done: nothing was deleted, or nothing was restored.
            let whole = match (op, error.outcome()) {
                (_, Outcome::NothingDeleted | Outcome::ItemChanged | Outcome::Stuck(..)) => true,
                (Op::Restore, Outcome::Blocked) => false,
                (Op::Restore, _) => true,
                _ => false,
            };
            return Err(if whole {
                error
            } else {
                error.wrap(Outcome::Partial(op))
            });
        }
        journal.touch_dir_owned(infos);
        if let Some(held) = metadata_hold {
            let info_left = |error: Refusal| error.wrap(Outcome::InfoLeft(op, recovery.clone()));
            if !held
                .matches_claim(&quarantine, OsStr::new("metadata"))
                .map_err(info_left)?
            {
                return Err(info_left(Refusal::changed(
                    "Claimed Trash metadata changed after completion.",
                )));
            }
            if journal
                .defer_claimed_metadata(&quarantine, &files, held)
                .map_err(info_left)?
            {
                return finish(journal, op, true);
            }
        }
        journal.remove_metadata(&quarantine).map_err(|e| {
            Refusal::os(
                Outcome::InfoLeft(op, recovery.clone()),
                "Trash metadata cleanup after completion",
                &e,
            )
        })?;
        journal
            .remove_empty(&quarantine_path, &quarantine, &files)
            .map_err(|e| e.wrap(Outcome::FolderLeft(op, Some(recovery.clone()))))?;
        finish(journal, op, true)
    }
}

#[cfg(test)]
#[path = "restore_batch_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "restore_small_batch_tests.rs"]
mod small_batch_tests;

#[cfg(test)]
#[path = "restore_held_ancestors_tests.rs"]
mod held_ancestors_tests;

#[cfg(test)]
#[path = "fuse_trash_r3_batch_tests.rs"]
mod fuse_batch_tests;
