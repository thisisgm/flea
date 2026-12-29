use super::lend::{Holder, Locked};
use super::*;

impl Node {
    pub(super) fn encode(&self) -> Vec<u8> {
        let mut bytes = Vec::new();
        for value in [
            self.identity.dev,
            self.identity.ino,
            self.identity.size,
            self.identity.mtime as u64,
            self.identity.nanos as u64,
            self.identity.mode as u64,
            self.children,
        ] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        bytes.extend_from_slice(self.relative.as_os_str().as_bytes());
        bytes
    }
    // Sample record: seven little-endian u64 fields followed by the raw relative filename bytes.
    pub(super) fn decode(bytes: &[u8]) -> Result<Self, Refusal> {
        const HEADER: usize = 7 * 8;
        if bytes.len() < HEADER {
            return Err(Refusal::changed("Truncated Trash node review."));
        }
        let number = |index: usize| {
            u64::from_le_bytes(bytes[index * 8..(index + 1) * 8].try_into().unwrap())
        };
        let relative = PathBuf::from(OsString::from_vec(bytes[HEADER..].to_vec()));
        if relative
            .components()
            .any(|part| !matches!(part, std::path::Component::Normal(_)))
        {
            return Err(Refusal::changed("Invalid relative Trash review path."));
        }
        Ok(Self {
            relative,
            identity: Identity {
                dev: number(0),
                ino: number(1),
                size: number(2),
                mtime: number(3) as i64,
                nanos: number(4) as i64,
                mode: number(5) as u32,
            },
            children: number(6),
        })
    }
    pub(super) fn directory(&self) -> bool {
        self.identity.directory()
    }
    fn deletion_identity_matches(&self, current: &Identity) -> bool {
        self.identity.matches_survivor(current)
    }
    pub(super) fn claim_remove(
        &self,
        parent: &File,
        name: &OsStr,
        quarantine: &File,
        record_offset: u64,
        holder: Option<Holder<'_>>,
    ) -> Result<(), Refusal> {
        let slot = super::gvfs_claim::ClaimSlot {
            quarantine,
            offset: record_offset,
            fallback: None,
        };
        self.claim_remove_with(parent, name, slot, None, holder)
    }

    pub(super) fn claim_remove_held(
        &self,
        parent: &File,
        name: &OsStr,
        slot: super::gvfs_claim::ClaimSlot<'_>,
        proof: Option<(&super::file_claim::InodeMarks, i32)>,
        holder: Option<Holder<'_>>,
    ) -> Result<(), Refusal> {
        if let Some((marks, watch)) = proof {
            let held = super::file_claim::FileClaim::open_directory_at(
                parent,
                name,
                &self.identity,
                marks,
                watch,
            )?;
            return self.claim_remove_with(parent, name, slot, Some(held), holder);
        }
        let current = identity(&fd_path(parent, name)).changed("Trash child unreadable")?;
        if !self.deletion_identity_matches(&current) {
            return Err(Refusal::new(
                Outcome::ChildChanged,
                "Trash child changed; remaining data was preserved.",
            ));
        }
        let held = super::file_claim::FileClaim::open_at(parent, name, &current)?;
        self.claim_remove_with(parent, name, slot, Some(held), holder)
    }

    fn claim_remove_with(
        &self,
        parent: &File,
        name: &OsStr,
        slot: super::gvfs_claim::ClaimSlot<'_>,
        held: Option<super::file_claim::FileClaim>,
        holder: Option<Holder<'_>>,
    ) -> Result<(), Refusal> {
        let matches = match held.as_ref() {
            Some(held) => held.source_matches(parent, name)?,
            None => self.deletion_identity_matches(
                &identity_at(parent, name).changed("Trash child unreadable")?,
            ),
        };
        if !matches {
            return Err(Refusal::new(
                Outcome::ChildChanged,
                "Trash child changed; remaining data was preserved.",
            ));
        }
        let super::gvfs_claim::ClaimSlot {
            quarantine,
            offset: record_offset,
            mut fallback,
        } = slot;
        let claimed_q = OsString::from(format!("entry-{}", record_offset));
        #[cfg(test)]
        super::directory_tests::before_node_claim(parent, name);
        let mut locked = match held.as_ref().filter(|_| self.directory()) {
            Some(held) => Locked::held_item(held, record_offset, quarantine),
            None => Locked::item(parent, name, &self.identity, record_offset, quarantine),
        }
        .within(holder);
        let claim_err = |err| match err {
            super::gvfs_claim::ClaimError::NotApplied(reason) => {
                Refusal::new(Outcome::ChildLeft, "Trash child could not be claimed").because(reason)
            }
            super::gvfs_claim::ClaimError::Refused(refusal) => refusal,
        };
        let claimed_local = match fallback.as_mut() {
            Some(fb) if *fb.place == super::gvfs_claim::ClaimPlace::SameDir => {
                let local = super::gvfs_claim::claim_name(fb.prefix, record_offset);
                let kept = super::gvfs_claim::hidden_path(fb.source, &self.relative, &local);
                super::gvfs_claim::claim_same_dir(
                    &mut locked,
                    fb.journal,
                    parent,
                    name,
                    &local,
                    kept.clone(),
                    record_offset,
                )
                .map_err(claim_err)?;
                Some((local, kept))
            }
            Some(fb) => match locked.claim_rename_kind(parent, name, quarantine, &claimed_q) {
                Ok(()) => None,
                Err((ErrorKind::PermissionDenied, _)) => {
                    let local = super::gvfs_claim::claim_name(fb.prefix, record_offset);
                    let kept = super::gvfs_claim::hidden_path(fb.source, &self.relative, &local);
                    super::gvfs_claim::claim_same_dir(
                        &mut locked,
                        fb.journal,
                        parent,
                        name,
                        &local,
                        kept.clone(),
                        record_offset,
                    )
                    .map_err(claim_err)?;
                    *fb.place = super::gvfs_claim::ClaimPlace::SameDir;
                    Some((local, kept))
                }
                Err((_, reason)) => {
                    return Err(
                        Refusal::new(Outcome::ChildLeft, "Trash child could not be claimed")
                            .because(reason),
                    );
                }
            },
            None => {
                locked
                    .claim_rename(parent, name, quarantine, &claimed_q)
                    .map_err(|reason| {
                        Refusal::new(Outcome::ChildLeft, "Trash child could not be claimed")
                            .because(reason)
                    })?;
                None
            }
        };
        let (claim_dir, claim_name) = match claimed_local.as_ref() {
            Some((local, _)) => (parent, local.as_os_str()),
            None => (quarantine, claimed_q.as_os_str()),
        };
        #[cfg(test)]
        super::directory_tests::after_node_claim(name, &fd_path(claim_dir, claim_name));
        let removal = (|| {
            if let Some(held) = held {
                return held.remove_at(claim_dir, claim_name);
            }
            if !self.deletion_identity_matches(
                &identity_at(claim_dir, claim_name).changed("Claimed Trash child unreadable")?,
            ) {
                return Err(Refusal::new(
                    Outcome::ChildChanged,
                    "Trash child changed while being claimed.",
                ));
            }
            if self.directory() {
                // remove_dir refuses arrivals absent from the snapshot instead of deleting them recursively.
                remove_at(claim_dir, claim_name, true)
                    .refuse(Outcome::ChildLeft, "Trash directory has surviving items")
            } else {
                remove_at(claim_dir, claim_name, false)
                    .refuse(Outcome::ChildLeft, "Trash child could not be removed")
            }
        })();
        if let Err(error) = removal {
            // A child that cannot go back stays claimed for recovery; the reason it could not is logged.
            if let Err(reason) = locked.rename(claim_dir, claim_name, parent, name) {
                Refusal::new(
                    Outcome::ChildLeft,
                    format!("Trash child could not be put back: {reason}"),
                )
                .logged();
                if let Some((_, kept)) = claimed_local {
                    return Err(error.wrap(Outcome::Stuck(Op::Delete, kept)));
                }
            } else if claimed_local.is_some()
                && let Some(fb) = fallback
            {
                fb.journal.clear_same_dir_claim();
            }
            return Err(error);
        }
        if claimed_local.is_some()
            && let Some(fb) = fallback
        {
            fb.journal.clear_same_dir_claim();
        }
        Ok(())
    }
}
