// Shared claims preserve the same checks for single operations and bounded restore batches.
use super::file_claim::{Claimed, FileClaim};
use super::lend::Locked;
use super::*;
use crate::backend::opsreq::destdir::spelled;

#[path = "restore_many.rs"]
mod many;
pub use many::{restore_many, RESTORE_BATCH_ITEMS};

struct Prepared {
    files: File,
    infos: File,
    quarantine: File,
    recovery: PathBuf,
    journal: Recovery,
    payload_hold: Option<FileClaim>,
    metadata_hold: Option<FileClaim>,
}

fn confirm_again(detail: &str) -> Refusal {
    Refusal::new(Outcome::ConfirmAgain, detail)
}

impl Reviewed {
    pub fn restore(&self, original: &Path, recovery_root: &Path) -> Result<(), Refusal> {
        self.restore_after(original, recovery_root, || {})
    }
    pub(super) fn restore_after(
        &self,
        original: &Path,
        recovery_root: &Path,
        before_claim: impl FnOnce(),
    ) -> Result<(), Refusal> {
        self.prepare_claim(Op::Restore, recovery_root, Some(&spelled(original)), None)
            .and_then(|prepared| self.restore_prepared(original, prepared, before_claim))
            .map_err(Refusal::logged)
    }
    fn restore_prepared(
        &self,
        original: &Path,
        prepared: Prepared,
        before_claim: impl FnOnce(),
    ) -> Result<(), Refusal> {
        let ticket = prepared.journal.batch_ticket();
        self.claimed_prepared(Op::Restore, prepared, before_claim, |claimed| {
            let quarantine = claimed.quarantine;
            let metadata = crate::backend::regfile::open_if_regular(
                &fd_path(quarantine, OsStr::new("metadata")),
                O_NOFOLLOW,
            )
            .map_err(|e| {
                Refusal::changed(format!("Could not read claimed Trash metadata: {}", e))
            })?;
            if !claimed.matches_reader(metadata.as_file(), &self.metadata)? {
                return Err(Refusal::changed(
                    "Trash metadata changed after being claimed.",
                ));
            }
            let destination = original_path(
                metadata.as_file(),
                self.path
                    .parent()
                    .and_then(Path::parent)
                    .changed("Missing Trash root.")?,
            )?;
            if destination != spelled(original)
                || !claimed.matches_reader(metadata.as_file(), &self.metadata)?
            {
                return Err(Refusal::new(
                    Outcome::OriginalChanged,
                    "The Trash item's original location changed; refresh the selection.",
                ));
            }
            let destination_directory =
                Self::restore_directory(original, &destination, ticket.as_ref(), many::missing_ancestors)?;
            if !claimed.matches_payload(&self.payload)?
                || !claimed.matches_metadata(&self.metadata)?
            {
                return Err(confirm_again("Trash changed before the restore move; confirm again."));
            }
            rename(
                quarantine,
                OsStr::new("payload"),
                &destination_directory,
                destination
                    .file_name()
                    .changed("Original filename is missing.")?,
            )
            .map_err(|reason| {
                Refusal::new(
                    Outcome::Blocked,
                    format!(
                        "Could not restore {} without overwriting: {}",
                        destination.display(),
                        reason
                    ),
                )
                .because(reason)
            })?;
            if let Some(ticket) = &ticket {
                ticket.touch_dir_owned(destination_directory);
            }
            Ok(())
        })
    }
    pub(super) fn claimed(
        &self,
        op: Op,
        recovery_root: &Path,
        destination: Option<&Path>,
        before_claim: impl FnOnce(),
        perform: impl FnOnce(&Claimed<'_>) -> Result<(), Refusal>,
    ) -> Result<(), Refusal> {
        self.prepare_claim(op, recovery_root, destination, None)
            .and_then(|prepared| self.claimed_prepared(op, prepared, before_claim, perform))
            .map_err(Refusal::logged)
    }
    fn prepare_claim(
        &self,
        op: Op,
        recovery_root: &Path,
        destination: Option<&Path>,
        batch: Option<recovery::batch::Ticket>,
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
        let confirm = || confirm_again("Trash item changed; confirm again.");
        let (payload_hold, metadata_hold) = if file_claim::retains(parent) {
            let payload = if self.payload.directory() {
                FileClaim::open_trash_directory(&files, name, &self.payload)
            } else {
                FileClaim::open_at(&files, name, &self.payload)
            }
            .map_err(|_| confirm())?;
            let metadata = FileClaim::open_at(&infos, info_name, &self.metadata)
                .map_err(|_| confirm())?;
            (Some(payload), Some(metadata))
        } else {
            if identity(&fd_path(&files, name)).changed("Trash item unreadable")? != self.payload
                || identity(&fd_path(&infos, info_name)).changed("Trash metadata unreadable")?
                    != self.metadata
            {
                return Err(confirm());
            }
            (None, None)
        };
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
        let in_place = op == Op::Delete && self.payload.directory() && payload_hold.is_some();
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
        let payload_changed = payload_hold
            .as_ref()
            .is_some_and(|hold| !hold.trash_source_matches(&files, name));
        let metadata_changed = metadata_hold
            .as_ref()
            .is_some_and(|hold| !hold.trash_source_matches(&infos, info_name));
        if payload_changed || metadata_changed {
            cleanup(journal);
            return Err(confirm_again(
                "Trash changed; no operation attempted. Confirm again.",
            ));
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
        let mut put_payload_back = || {
            if in_place {
                Ok(())
            } else {
                locked.rename(&quarantine, OsStr::new("payload"), &files, name)
            }
        };
        let info_claim = claim_rename_raw(&infos, info_name, &quarantine, OsStr::new("metadata"));
        let checked = info_claim.is_ok()
            && (in_place || claimed.matches_payload(&self.payload).unwrap_or(false))
            && claimed.matches_metadata(&self.metadata).unwrap_or(false);
        let removal = if checked {
            perform(&claimed)
        } else {
            Err(match &info_claim {
                Err((ErrorKind::NotFound, _)) | Ok(()) => {
                    confirm_again("Trash changed; no operation attempted. Confirm again.")
                }
                Err((_, reason)) => Refusal::new(
                    Outcome::Prepare(op),
                    format!("Could not claim Trash metadata: {reason}"),
                )
                .because(reason.clone()),
            })
        };
        if let Err(error) = removal {
            let payload_back = put_payload_back();
            let info_back = if info_claim.is_ok() {
                rename(&quarantine, OsStr::new("metadata"), &infos, info_name)
            } else {
                Ok(())
            };
            if payload_back.is_err() || info_back.is_err() {
                let outcome = if checked {
                    Outcome::Stuck(op, recovery)
                } else {
                    Outcome::Kept(recovery)
                };
                return Err(error.wrap(outcome));
            }
            if info_claim.is_ok() {
                journal.touch_dir_owned(infos);
            }
            if !checked {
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
                (_, Outcome::NothingDeleted | Outcome::Stuck(..)) => true,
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
        let info_left = |error: Refusal| error.wrap(Outcome::InfoLeft(op, recovery.clone()));
        if !claimed.matches_metadata(&self.metadata).map_err(info_left)? {
            return Err(info_left(Refusal::changed(
                "Claimed Trash metadata changed after completion.",
            )));
        }
        if let Some(held) = metadata_hold
            && journal
                .defer_claimed_metadata(&quarantine, &files, held)
                .map_err(info_left)?
        {
            return finish(journal, op, true);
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
