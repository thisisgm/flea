// A record is replayed by a later process, maybe on a later mount: the device number may have changed,
// and a FUSE mount may derive a file number from its path, so a renamed item reads with a new one.
use super::*;

pub(in crate::backend::trashdelete) struct MountView {
    saved_dev: u64,
    live_dev: u64,
    renumbers: bool,
    may_empty_in_place: bool,
}
impl MountView {
    // For records whose own replay compares the saved numbers directly.
    pub(in crate::backend::trashdelete) fn as_saved() -> Self {
        Self {
            saved_dev: 0,
            live_dev: 0,
            renumbers: false,
            may_empty_in_place: false,
        }
    }
    // The caller still requires the parent's and the quarantine's file numbers to match.
    pub(super) fn of(source: &Path, saved_parent: &Identity, live_parent: &Identity) -> Self {
        if super::super::gvfs_claim::is_gvfs(source) {
            return Self {
                may_empty_in_place: true,
                ..Self::as_saved()
            };
        }
        let magic = source.parent().and_then(crate::backend::fsinfo::magic_of);
        let fuse = magic == Some(crate::backend::copyread::FUSE_MAGIC);
        #[cfg(test)]
        let fuse = fuse || SIMULATED_FUSE.with(std::cell::Cell::get);
        Self {
            saved_dev: saved_parent.dev,
            live_dev: live_parent.dev,
            renumbers: fuse,
            may_empty_in_place: fuse || magic.is_none(),
        }
    }
    // After a remount another mount can hold the old number, and this one can hold another mount's.
    fn same_mount(&self, saved: &Identity, live: &Identity) -> bool {
        if saved.dev == self.saved_dev {
            live.dev == self.live_dev
        } else {
            live.dev == saved.dev && live.dev != self.live_dev
        }
    }
    // An item at the path it was reviewed at: only the device number may read differently.
    // An item on any other mount gets a number that is never the saved one.
    pub(in crate::backend::trashdelete) fn home(
        &self,
        saved: &Identity,
        mut live: Identity,
    ) -> Identity {
        live.dev = if self.same_mount(saved, &live) {
            saved.dev
        } else {
            !saved.dev
        };
        live
    }
    // An item renamed since its review. Size, time and mode are still compared by the caller.
    pub(in crate::backend::trashdelete) fn moved(
        &self,
        saved: &Identity,
        live: Identity,
    ) -> Identity {
        let mut live = self.home(saved, live);
        if self.renumbers && saved.dev == self.saved_dev && live.dev == saved.dev {
            live.ino = saved.ino;
        }
        live
    }
    // A partially emptied folder can report a different inode without having moved.
    pub(in crate::backend::trashdelete) fn matches_survivor(
        &self,
        moved: bool,
        saved: &Identity,
        live: Identity,
    ) -> bool {
        saved.matches_survivor(&self.read(moved || saved.directory(), saved, live))
    }

    pub(super) fn returned(
        &self,
        path: &Path,
        saved: &Identity,
        deleting: bool,
        in_place: bool,
    ) -> Result<bool, Refusal> {
        let Some(live) = super::optional_identity(path)? else {
            return Ok(false);
        };
        let live = self.home(saved, live);
        if saved.matches_survivor(&live) {
            return Ok(true);
        }
        // A delete that staged its payload already removed it, so another item here arrived later.
        if deleting && (in_place || self.may_empty_in_place) {
            return Err(Refusal::changed(
                "Trash still contains an unverified item; recovery metadata was preserved.",
            ));
        }
        Ok(false)
    }

    // A restore's destination. A file number that cannot be trusted leaves size and time to prove it.
    pub(super) fn is_moved(&self, saved: &Identity, live: Identity) -> bool {
        let live = self.moved(saved, live);
        super::same_node(&live, saved) && (!self.renumbers || saved.matches_survivor(&live))
    }
    pub(in crate::backend::trashdelete) fn read(
        &self,
        moved: bool,
        saved: &Identity,
        live: Identity,
    ) -> Identity {
        if moved {
            self.moved(saved, live)
        } else {
            self.home(saved, live)
        }
    }
}

#[cfg(test)]
thread_local! {
    static SIMULATED_FUSE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
// Every mount replayed on this thread counts as FUSE until the guard is dropped.
#[cfg(test)]
pub(in crate::backend::trashdelete) struct Fuse;
#[cfg(test)]
impl Fuse {
    pub(in crate::backend::trashdelete) fn on() -> Self {
        SIMULATED_FUSE.set(true);
        Self
    }
}
#[cfg(test)]
impl Drop for Fuse {
    fn drop(&mut self) {
        SIMULATED_FUSE.set(false);
    }
}

// Edits every saved identity, named by its header key or its relative path. Records are read and
// written whole, so a frame length that happens to equal a device number stays a length.
#[cfg(test)]
pub(in crate::backend::trashdelete) fn edit_record(
    journal: &Path,
    mut edit: impl FnMut(&str, &mut Identity),
) {
    let record = Manifest::open_inactive(journal).unwrap().unwrap();
    let (records, mut offset) = (record.records(), 0);
    let mut header = String::from_utf8(records.next(&mut offset).unwrap().unwrap()).unwrap();
    for key in [
        "parent",
        "payload",
        "metadata",
        "infoParent",
        "quarantineIdentity",
    ] {
        let Some(saved) = field_str(&header, key).filter(|saved| !saved.is_empty()) else {
            continue;
        };
        let mut identity = Identity::from_saved(&saved).unwrap();
        edit(key, &mut identity);
        header = header.replace(
            &format!("\"{key}\":\"{saved}\""),
            &format!("\"{key}\":\"{}\"", identity.saved()),
        );
    }
    let mut frames = vec![header.into_bytes()];
    while let Some(bytes) = records.next(&mut offset).unwrap() {
        let mut node = Node::decode(&bytes).unwrap();
        edit(node.relative.to_str().unwrap(), &mut node.identity);
        frames.push(node.encode());
    }
    let mut edited = Manifest::over(File::create(journal).unwrap(), 0);
    for frame in frames {
        edited.append(&frame).unwrap();
    }
}
#[cfg(test)]
pub(super) fn renumber_device(journal: &Path, dev: u64, other: u64) {
    let mut found = 0;
    edit_record(journal, |_, identity| {
        if identity.dev == dev {
            identity.dev = other;
            found += 1;
        }
    });
    assert!(found > 0, "no saved device number in the record");
}
// The record as an earlier mount would have written it: every saved device number is another one.
#[cfg(test)]
pub(in crate::backend::trashdelete) fn remount_record(folder: &Path, journal: &Path) {
    assert!(journal.is_absolute() && journal.starts_with(folder));
    let dev = std::os::unix::fs::MetadataExt::dev(&folder.metadata().unwrap());
    renumber_device(journal, dev, dev + 1);
}
