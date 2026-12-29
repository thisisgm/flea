use super::*;
use crate::backend::opsreq::destdir::spelled;

impl Reviewed {
    pub fn restore(&self, original: &Path, recovery_root: &Path) -> Result<(), Refusal> {
        self.restore_after(original, recovery_root, || {})
    }
    pub(in crate::backend::trashdelete) fn restore_after(
        &self,
        original: &Path,
        recovery_root: &Path,
        before_claim: impl FnOnce(),
    ) -> Result<(), Refusal> {
        self.prepare_claim(
            Op::Restore,
            recovery_root,
            Some(&spelled(original)),
            None,
            file_claim::retains,
        )
        .and_then(|prepared| self.restore_prepared(original, prepared, before_claim))
        .map_err(Refusal::logged)
    }
    pub(super) fn restore_prepared(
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
            let destination_directory = Self::restore_directory(
                original,
                &destination,
                ticket.as_ref(),
                many::missing_ancestors,
            )?;
            if claimed.payload_hold.is_some() {
                let detail = "Trash changed before the restore move; confirm again.";
                verify_claim(claimed.matches_payload(&self.payload), Op::Restore, detail)?;
                verify_claim(
                    claimed.matches_metadata(&self.metadata),
                    Op::Restore,
                    detail,
                )?;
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
}
