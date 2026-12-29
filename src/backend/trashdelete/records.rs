// Per-item recovery records keep their version-1 format in single and batched restores.
use super::*;

pub(in crate::backend::trashdelete) struct RecordInput<'a> {
    pub(in crate::backend::trashdelete) source: &'a Path,
    pub(in crate::backend::trashdelete) parent: &'a File,
    pub(in crate::backend::trashdelete) payload: &'a Identity,
    pub(in crate::backend::trashdelete) paired: Option<(&'a Path, &'a Identity, &'a File)>,
    pub(in crate::backend::trashdelete) quarantine_path: &'a Path,
    pub(in crate::backend::trashdelete) quarantine: &'a File,
    pub(in crate::backend::trashdelete) tree: Option<&'a Records>,
    pub(in crate::backend::trashdelete) destination: Option<&'a Path>,
    // Set when a folder is emptied in Trash itself, so replay never takes its missing payload for a finished delete.
    pub(in crate::backend::trashdelete) in_place: bool,
}

fn sync_record(record: &Manifest) -> Result<(), String> {
    #[cfg(test)]
    ITEM_BARRIERS.with(|count| count.set(count.get() + 1));
    record.sync()
}

impl Recovery {
    #[cfg(test)]
    pub(in crate::backend::trashdelete) fn begin(
        root: &Path,
        input: RecordInput<'_>,
    ) -> Result<Self, Refusal> {
        Self::prepare(root, input, None)
    }
    pub(in crate::backend::trashdelete) fn prepare(
        root: &Path,
        input: RecordInput<'_>,
        batch: Option<batch::Ticket>,
    ) -> Result<Self, Refusal> {
        let RecordInput {
            source,
            parent,
            payload,
            paired,
            quarantine_path,
            quarantine,
            tree,
            destination,
            in_place,
        } = input;
        let metadata_identity = paired.map(|(_, identity, _)| identity.clone());
        if !root.is_absolute() {
            return Err(unkept("Recovery storage requires an absolute folder.")
                .because("the recovery folder is not valid"));
        }
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(root)
            .map_err(|e| {
                Refusal::os(
                    Outcome::NoRecord(Op::Delete),
                    &format!("Could not create recovery folder {}", root.display()),
                    &e,
                )
            })?;
        let name = quarantine_path
            .file_name()
            .ok_or_else(|| unkept("Missing quarantine name."))?
            .to_string_lossy();
        let path = root.join(format!("{}.review", name));
        // A kill while this is written leaves only a `.part`, which claimed nothing, so the next start drops it.
        let part = root.join(format!("{}{}", name, PART));
        let mut record = written(
            Manifest::create(&part),
            "Could not start the recovery record",
        )?;
        let finish_part = (|| -> Result<_, Refusal> {
            let (info, metadata, info_parent) = match paired {
                Some((path, identity, parent)) => (
                    path.exact_text().into_owned(),
                    identity.saved(),
                    Identity::of(&parent.metadata().refuse(
                        Outcome::NoRecord(Op::Delete),
                        "Trash metadata folder unreadable",
                    )?)
                    .saved(),
                ),
                None => Default::default(),
            };
            let text = format!(
                r#"{{"version":1,"source":"{}","parent":"{}","payload":"{}","info":"{}","metadata":"{}","infoParent":"{}","quarantine":"{}","quarantineIdentity":"{}","destination":"{}"{}}}"#,
                escape(&source.exact_text()),
                Identity::of(
                    &parent
                        .metadata()
                        .refuse(Outcome::NoRecord(Op::Delete), "Trash folder unreadable")?
                )
                .saved(),
                payload.saved(),
                escape(&info),
                metadata,
                info_parent,
                escape(&quarantine_path.exact_text()),
                Identity::of(
                    &quarantine
                        .metadata()
                        .refuse(Outcome::NoRecord(Op::Delete), "Quarantine unreadable")?
                )
                .saved(),
                escape(
                    destination
                        .map(|path| path.exact_text().into_owned())
                        .unwrap_or_default()
                        .as_str()
                ),
                if in_place { r#","inPlace":true"# } else { "" }
            );
            #[cfg(test)]
            let injected_write = TEST_RECORD_WRITE_ERR.with(|slot| {
                let mut state = slot.borrow_mut();
                match *state {
                    Some((0, code)) => { *state = None; Some(code) }
                    Some((n, code)) => { *state = Some((n - 1, code)); None }
                    None => None,
                }
            });
            #[cfg(not(test))]
            let injected_write: Option<i32> = None;
            let append_res = match injected_write {
                Some(code) => Err(format!("Could not write recovery record: {}", std::io::Error::from_raw_os_error(code))),
                None => record.append(text.as_bytes()),
            };
            written(append_res, "Could not write the recovery record")?;
            if let Some(tree) = tree {
                let (mut reader, mut offset) = (tree.reader(), tree.start());
                let mut batch = crate::backend::trashmanifest::Batch::default();
                while let Some(bytes) =
                    written(reader.next(&mut offset), "Could not read the Trash review")?
                {
                    written(
                        batch.push(&mut record, bytes),
                        "Could not write the recovery record",
                    )?;
                }
                written(
                    batch.flush(&mut record),
                    "Could not write the recovery record",
                )?;
            }
            crate::backend::renamecompat::rename_noreplace(&part, &path).map_err(|e| {
                Refusal::os(
                    Outcome::NoRecord(Op::Delete),
                    "Could not finish writing the recovery record",
                    &e,
                )
            })?;
            Ok(())
        })();
        if let Err(error) = finish_part {
            drop(record);
            let _ = std::fs::remove_file(&part);
            return Err(error);
        }
        if batch.is_none() {
            let directory = open_dir(root)?;
            written(sync_record(&record), "Could not sync the recovery record")?;
            directory.sync_all().map_err(|e| {
                Refusal::os(
                    Outcome::NoRecord(Op::Delete),
                    "Could not sync recovery folder",
                    &e,
                )
            })?;
        }
        Ok(Self {
            path,
            record,
            batch,
            cleanup: None,
            metadata: metadata_identity,
            metadata_pending: false,
            same_dir_versioned: false,
            same_dir_claim_open: false,
        })
    }
    pub(in crate::backend::trashdelete) fn unbatched(mut self) -> Self {
        self.batch = None;
        self
    }
    pub(in crate::backend::trashdelete) fn record_file(&self) -> &File {
        self.record.file()
    }
    pub(in crate::backend::trashdelete) fn batch_ticket(&self) -> Option<batch::Ticket> {
        self.batch.clone()
    }
    pub(in crate::backend::trashdelete) fn touch_dir_owned(&self, dir: File) {
        if let Some(ticket) = &self.batch {
            ticket.touch_dir_owned(dir);
        }
    }
    // Mark header version 2 (refused by older builds) and sync the claimed offset before a same-folder rename.
    pub(in crate::backend::trashdelete) fn record_same_dir_claim(
        &mut self,
        offset: u64,
    ) -> Result<(), Refusal> {
        use std::os::unix::fs::FileExt as _;
        if !self.same_dir_versioned {
            const HEADER_PREFIX_OFFSET: u64 = 8;
            const VERSION_DIGIT_OFFSET: u64 = HEADER_PREFIX_OFFSET + 11;
            let mut prefix = [0u8; 13];
            self.record
                .file()
                .read_exact_at(&mut prefix, HEADER_PREFIX_OFFSET)
                .map_err(|e| {
                    Refusal::os(
                        Outcome::NoRecord(Op::Delete),
                        "Could not read recovery header version",
                        &e,
                    )
                })?;
            if &prefix != b"{\"version\":1," && &prefix != b"{\"version\":2," {
                return Err(unkept("Unexpected recovery header layout."));
            }
            if &prefix == b"{\"version\":1," {
                self.record
                    .file()
                    .write_all_at(b"2", VERSION_DIGIT_OFFSET)
                    .map_err(|e| {
                        Refusal::os(
                            Outcome::NoRecord(Op::Delete),
                            "Could not upgrade recovery record version",
                            &e,
                        )
                    })?;
            }
            self.same_dir_versioned = true;
        }
        let entry = super::super::gvfs_claim::encode_claim_offset(offset);
        written(
            self.record.append(&entry),
            "Could not append same-folder claim offset",
        )?;
        written(
            sync_record(&self.record),
            "Could not sync same-folder claim offset",
        )?;
        self.same_dir_claim_open = true;
        Ok(())
    }
    pub(in crate::backend::trashdelete) fn clear_same_dir_claim(&mut self) {
        self.same_dir_claim_open = false;
    }
    pub(in crate::backend::trashdelete) fn complete(self) -> Result<(), Refusal> {
        self.complete_with(None)
    }
    pub(in crate::backend::trashdelete) fn complete_with(
        mut self,
        effect: Option<Op>,
    ) -> Result<(), Refusal> {
        if self.same_dir_claim_open {
            return Err(left(
                "Same-folder recovery claim is still open; record was preserved.",
                "a hidden claim is still open",
            ));
        }
        if let Some(ticket) = self.batch.take() {
            ticket.keep(self, effect);
            return Ok(());
        }
        if identity(&self.path).refuse(Outcome::RecordLeft(None), "Recovery record unreadable")?
            != Identity::of(
                &self
                    .record
                    .file()
                    .metadata()
                    .refuse(Outcome::RecordLeft(None), "Recovery record unreadable")?,
            )
        {
            return Err(left(
                "Recovery record changed; it was preserved.",
                "the record changed",
            ));
        }
        std::fs::remove_file(&self.path).map_err(|e| {
            Refusal::os(
                Outcome::RecordLeft(None),
                &format!("Could not finish recovery record {}", self.path.display()),
                &e,
            )
        })?;
        let folder = self
            .path
            .parent()
            .refuse(Outcome::RecordUnconfirmed(None), "Missing recovery folder.")?;
        // An open restore batch syncs the folder once at its close; the record's removal is only cleanup.
        if syncs::held(folder) {
            return Ok(());
        }
        open_dir(folder)
            .map_err(|refusal| refusal.wrap(Outcome::RecordUnconfirmed(None)))?
            .sync_all()
            .map_err(|e| {
                Refusal::os(
                    Outcome::RecordUnconfirmed(None),
                    "Could not sync completed recovery record",
                    &e,
                )
            })
    }
    // A batch keeps the paired record until the payload's destination is durable.
    pub(in crate::backend::trashdelete) fn remove_metadata(
        &mut self,
        quarantine: &File,
    ) -> std::io::Result<()> {
        if self.batch.is_some() {
            self.metadata_pending = true;
            return Ok(());
        }
        std::fs::remove_file(fd_path(quarantine, OsStr::new("metadata")))
    }
    pub(in crate::backend::trashdelete) fn remove_empty(
        &mut self,
        path: &Path,
        quarantine: &File,
        parent: &File,
    ) -> Result<(), Refusal> {
        if self.same_dir_claim_open {
            return Err(Refusal::new(
                Outcome::Held(path.to_path_buf()),
                "Same-folder recovery claim is still open; no cleanup was recorded.",
            )
            .because("a hidden claim is still open"));
        }
        let cleanup =
            |what: &str, e: &std::io::Error| Refusal::os(Outcome::RecordLeft(None), what, e);
        unchanged_quarantine(path, quarantine)?;
        if self.batch.is_some() {
            let metadata = if self.metadata_pending {
                Some(self.metadata.clone().refuse(
                    Outcome::RecordLeft(None),
                    "Missing claimed metadata identity",
                )?)
            } else {
                None
            };
            let deferred = batch::Cleanup::new(quarantine, parent, metadata)?;
            deferred.validate()?;
            self.cleanup = Some(deferred);
            return Ok(());
        }
        let mut entries = std::fs::read_dir(fd_path(quarantine, OsStr::new(".")))
            .refuse(Outcome::RecordLeft(None), "Quarantine unreadable")?;
        if let Some(entry) = entries.next() {
            entry.refuse(Outcome::RecordLeft(None), "Quarantine unreadable")?;
            return Err(Refusal::new(
                Outcome::Held(path.to_path_buf()),
                format!(
                    "Recovery data remains at {}; no cleanup was recorded.",
                    path.display()
                ),
            )
            .because("it still holds items"));
        }
        quarantine
            .sync_all()
            .map_err(|e| cleanup("Could not sync empty recovery quarantine", &e))?;
        self.record
            .append(FINISHED)
            .and_then(|_| sync_record(&self.record))
            .map_err(|e| left(&e, "the recovery record could not be written"))?;
        std::fs::remove_dir(path).map_err(|e| {
            cleanup(
                &format!(
                    "Could not remove empty recovery quarantine {}",
                    path.display()
                ),
                &e,
            )
        })?;
        if syncs::held_open(parent) {
            return Ok(());
        }
        parent
            .sync_all()
            .map_err(|e| cleanup("Could not sync recovery quarantine removal", &e))
    }
}

#[cfg(test)]
thread_local! {
    pub(in crate::backend::trashdelete) static TEST_RECORD_WRITE_ERR: std::cell::RefCell<Option<(usize, i32)>> =
        const { std::cell::RefCell::new(None) };
}
