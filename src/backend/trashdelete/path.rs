use super::*;
#[path = "directory.rs"]
mod directory;
#[path = "path_many.rs"]
mod many;
pub use many::delete_paths_many;

// Ordinary-path deletion shares the complete tree review; only Trash requires paired .trashinfo claims.
pub struct PathReview {
    path: PathBuf,
    payload: Identity,
    tree: Records,
    pub(super) held: Option<Box<super::file_claim::FileClaim>>,
}
pub(super) struct PreparedPath {
    pub(super) parent: File,
    pub(super) quarantine: File,
    pub(super) recovery: PathBuf,
    quarantine_name: String,
    pub(super) journal: Recovery,
    held: Option<super::file_claim::FileClaim>,
    directory: bool,
    batched: bool,
}
impl PreparedPath {
    pub(super) fn abandon(self, op: Op, batched: bool) {
        let mut journal = if batched {
            self.journal
        } else {
            self.journal.unbatched()
        };
        let Some(name) = self.recovery.file_name() else {
            return;
        };
        match journal.remove_empty(&fd_path(&self.parent, name), &self.quarantine, &self.parent) {
            Ok(()) => settle(journal, op),
            Err(left) => {
                left.logged();
            }
        }
    }
}
impl PathReview {
    pub fn prepare(
        path: PathBuf,
        manifest: &mut Manifest,
        scratch: &Path,
        cancel: &Cancellation,
    ) -> Result<(Self, u64), Refusal> {
        if !path.is_absolute() || path.file_name().is_none() {
            return Err(Refusal::changed(
                "Permanent deletion requires an absolute item path; filesystem roots are refused.",
            )
            .logged());
        }
        let payload = identity(&path)
            .changed("Item unreadable")
            .map_err(Refusal::logged)?;
        cancel.note_progress();
        let held = super::file_claim::FileClaim::for_review(&path, &payload)
            .map_err(Refusal::logged)?
            .map(Box::new);
        cancel.note_progress();
        let (tree, bytes, _) =
            snapshot_tree(&path, &payload, manifest, scratch, cancel).map_err(Refusal::logged)?;
        Ok((
            Self {
                path,
                payload,
                tree,
                held,
            },
            bytes,
        ))
    }
    pub fn unchanged(&self, cancel: &Cancellation) -> Result<bool, Refusal> {
        if self.held.as_ref().is_some_and(|held| !held.unchanged())
            || identity(&self.path).ok().as_ref() != Some(&self.payload)
        {
            return Ok(false);
        }
        cancel.note_progress();
        (|| {
            let parent = open_dir(self.path.parent().changed("Missing deletion parent.")?)?;
            cancel.note_progress();
            matches(
                &self.tree,
                &parent,
                self.path
                    .file_name()
                    .changed("Missing deletion filename.")?,
                cancel,
            )
        })()
        .map_err(Refusal::logged)
    }
    #[cfg(test)]
    pub(super) fn tree(&self) -> &Records {
        &self.tree
    }
    pub fn delete(&self, recovery_root: &Path) -> Result<(), Refusal> {
        self.delete_after(recovery_root, || {})
    }
    pub(super) fn delete_after(
        &self,
        recovery_root: &Path,
        before_claim: impl FnOnce(),
    ) -> Result<(), Refusal> {
        self.removed(recovery_root, before_claim)
            .map_err(Refusal::logged)
    }
    pub(super) fn parent_supports_syncfs(&self) -> bool {
        self.path
            .parent()
            .is_some_and(recovery::batch::supports_syncfs_path)
    }
    fn removed(&self, recovery_root: &Path, before_claim: impl FnOnce()) -> Result<(), Refusal> {
        let prepared = self.prepare_delete(recovery_root, None)?;
        self.delete_prepared(prepared, before_claim)
    }
    pub(super) fn prepare_delete(
        &self,
        recovery_root: &Path,
        batch: Option<recovery::batch::Ticket>,
    ) -> Result<PreparedPath, Refusal> {
        let op = Op::Delete;
        let parent_path = self.path.parent().changed("Missing deletion parent.")?;
        let parent = open_dir(parent_path)?;
        let name = self
            .path
            .file_name()
            .changed("Missing deletion filename.")?;
        if identity(&fd_path(&parent, name)).changed("Item unreadable")? != self.payload {
            return Err(Refusal::new(
                Outcome::ItemChanged,
                "Item changed; confirm again.",
            ));
        }
        let directory = self.payload.directory() && super::file_claim::retains(parent_path);
        let held = if let Some(held) = &self.held {
            Some(held.duplicate()?)
        } else if directory {
            Some(super::file_claim::FileClaim::open_at(
                &parent,
                name,
                &self.payload,
            )?)
        } else if self.payload.directory() || batch.is_some() {
            None
        } else {
            Some(super::file_claim::FileClaim::open(
                &parent,
                name,
                &self.payload,
            )?)
        };
        let quarantine_name = format!(
            ".flea-delete-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let quarantine_path = fd_path(&parent, OsStr::new(&quarantine_name));
        #[cfg(test)]
        let injected_mkdir = TEST_QUARANTINE_MKDIR_ERR.with(|slot| {
            let mut state = slot.borrow_mut();
            match *state {
                Some((0, code)) => { *state = None; Some(code) }
                Some((n, code)) => { *state = Some((n - 1, code)); None }
                None => None,
            }
        });
        #[cfg(not(test))]
        let injected_mkdir: Option<i32> = None;
        injected_mkdir
            .map_or_else(|| std::fs::DirBuilder::new().mode(0o700).create(&quarantine_path), |code| Err(std::io::Error::from_raw_os_error(code)))
            .map_err(|e| {
                Refusal::os(
                    Outcome::Prepare(op),
                    "Could not create deletion quarantine",
                    &e,
                )
            })?;
        let quarantine =
            open_dir(&quarantine_path).map_err(|refusal| refusal.wrap(Outcome::Prepare(op)))?;
        let recovery = parent_path.join(&quarantine_name);
        let batched = batch.is_some();
        let journal = match Recovery::prepare(
            recovery_root,
            recovery::RecordInput {
                source: &self.path,
                parent: &parent,
                payload: &self.payload,
                paired: None,
                quarantine_path: &recovery,
                quarantine: &quarantine,
                tree: Some(&self.tree),
                destination: None,
                in_place: directory,
            },
            batch,
        ) {
            Ok(journal) => journal,
            Err(error) => {
                let _ = std::fs::remove_dir(&quarantine_path);
                return Err(error.wrap(Outcome::NoRecord(op)));
            }
        };
        Ok(PreparedPath {
            parent,
            quarantine,
            recovery,
            quarantine_name,
            journal,
            held,
            directory,
            batched,
        })
    }
    pub(super) fn delete_prepared(
        &self,
        prepared: PreparedPath,
        before_claim: impl FnOnce(),
    ) -> Result<(), Refusal> {
        let op = Op::Delete;
        let PreparedPath {
            parent,
            quarantine,
            recovery,
            quarantine_name,
            mut journal,
            held,
            directory,
            batched,
        } = prepared;
        let name = self
            .path
            .file_name()
            .changed("Missing deletion filename.")?;
        let quarantine_path = fd_path(&parent, OsStr::new(&quarantine_name));
        if batched && !directory {
            let current = identity(&fd_path(&parent, name)).changed("Item unreadable");
            if current.as_ref().ok() != Some(&self.payload) {
                match journal.remove_empty(&quarantine_path, &quarantine, &parent) {
                    Ok(()) => settle(journal, op),
                    Err(left) => {
                        left.logged();
                    }
                }
                return match current {
                    Ok(_) => Err(Refusal::new(
                        Outcome::ItemChanged,
                        "Item changed; confirm again.",
                    )),
                    Err(error) => Err(error),
                };
            }
        }
        let held = if held.is_none() && batched && !directory && !self.payload.directory() {
            match super::file_claim::FileClaim::open(&parent, name, &self.payload) {
                Ok(claim) => Some(claim),
                Err(error) => {
                    match journal.remove_empty(&quarantine_path, &quarantine, &parent) {
                        Ok(()) => settle(journal, op),
                        Err(left) => {
                            left.logged();
                        }
                    }
                    return Err(error);
                }
            }
        } else {
            held
        };
        let gvfs_prefix = super::gvfs_claim::is_gvfs(&self.path).then_some(quarantine_name.as_str());
        let mut locked = super::lend::Locked::default();
        let mut same_dir_claim: Option<(OsString, PathBuf)> = None;
        let removal = if directory {
            held.as_ref()
                .ok_or_else(super::file_claim::changed)
                .and_then(|held| {
                    self.remove_directory(
                        &parent,
                        name,
                        &quarantine,
                        held,
                        gvfs_prefix.map(|prefix| (prefix, &mut journal)),
                        before_claim,
                    )
                })
        } else {
            before_claim();
            locked = super::lend::Locked::item(&parent, name, &self.payload, 0, &quarantine);
            let claimed = match locked.claim_rename_kind(&parent, name, &quarantine, OsStr::new("payload")) {
                Ok(()) => Ok(()),
                Err((ErrorKind::PermissionDenied, _)) if gvfs_prefix.is_some() => {
                    let hidden = super::gvfs_claim::claim_name(&quarantine_name, 0);
                    let kept = super::gvfs_claim::hidden_path(&self.path, Path::new(""), &hidden);
                    match super::gvfs_claim::claim_same_dir(
                        &mut locked, &mut journal, &parent, name, &hidden, kept.clone(), 0,
                    ) {
                        Ok(()) => { same_dir_claim = Some((hidden, kept)); Ok(()) }
                        Err(super::gvfs_claim::ClaimError::NotApplied(reason)) => Err(reason),
                        Err(super::gvfs_claim::ClaimError::Refused(refusal)) => {
                            if matches!(refusal.outcome(), Outcome::Stuck(..)) { return Err(refusal); }
                            match journal.remove_empty(&quarantine_path, &quarantine, &parent) {
                                Ok(()) => settle(journal, op),
                                Err(left) => { left.logged(); }
                            }
                            return Err(refusal);
                        }
                    }
                }
                Err((_, reason)) => Err(reason),
            };
            if let Err(error) = claimed {
                match journal.remove_empty(&quarantine_path, &quarantine, &parent) {
                    Ok(()) => settle(journal, op),
                    Err(left) => { left.logged(); }
                }
                return Err(Refusal::new(
                    Outcome::Prepare(op),
                    format!("Could not claim item for deletion: {}", error),
                )
                .because(error));
            }
            match held {
                Some(held) => match same_dir_claim.as_ref() {
                    Some((hidden, _)) => held.remove_at(&parent, hidden),
                    None => held.remove(&quarantine),
                },
                None => remove_tree(
                    &self.tree,
                    &quarantine,
                    Refusal::new(
                        Outcome::ItemChanged,
                        "Item changed after confirmation; no deletion attempted.",
                    ),
                ),
            }
        };
        if let Err(error) = removal {
            if matches!(error.outcome(), Outcome::Stuck(..)) {
                return Err(error);
            }
            let (claim_dir, claim_name) = match same_dir_claim.as_ref() {
                Some((hidden, _)) => (&parent, hidden.as_os_str()),
                None => (&quarantine, OsStr::new("payload")),
            };
            if !directory
                && locked
                    .rename(claim_dir, claim_name, &parent, name)
                    .is_err()
            {
                let kept = same_dir_claim.map_or(recovery, |(_, kept)| kept);
                return Err(error.wrap(Outcome::Stuck(op, kept)));
            }
            if same_dir_claim.is_some() {
                journal.clear_same_dir_claim();
            }
            if journal
                .remove_empty(&quarantine_path, &quarantine, &parent)
                .is_err()
            {
                return Err(error.wrap(if directory {
                    Outcome::Stuck(op, recovery)
                } else {
                    Outcome::StuckAtOriginal(recovery)
                }));
            }
            settle(journal, op);
            return Err(if directory || error.outcome() == &Outcome::ItemChanged {
                error
            } else {
                error.wrap(Outcome::PartialAtOriginal)
            });
        }
        if same_dir_claim.is_some() {
            journal.clear_same_dir_claim();
        }
        journal
            .remove_empty(&quarantine_path, &quarantine, &parent)
            .map_err(|e| e.wrap(Outcome::FolderLeft(op, Some(recovery.clone()))))?;
        finish(journal, op, true)
    }
}

#[cfg(test)]
thread_local! {
    pub(super) static TEST_QUARANTINE_MKDIR_ERR: std::cell::RefCell<Option<(usize, i32)>> =
        const { std::cell::RefCell::new(None) };
}
