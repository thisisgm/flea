// Take a copy back by its records: only what they name goes, so an item that another program put there keeps the folder.
use super::remove::{held_entry, remove_one, Removal, NOT_REMOVED};
use super::verify::own_times;
use super::{Coverage, Handle, Records, Report, Writer, decode};
use crate::backend::copyfile::held_path;
use crate::backend::copyfile::proof::Readback;
use crate::backend::fsinfo::folder_magic;
use crate::backend::undo::ItemIdentity;
use crate::backend::undo::leafclaim::{CopyClaims, Refused};
use std::fs::Permissions;
use std::io;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;

pub(crate) struct ClearError {
    pub(crate) refused: Refused,
    pub(crate) unverified: bool,
}

impl From<Refused> for ClearError {
    fn from(refused: Refused) -> Self {
        Self { refused, unverified: false }
    }
}

impl Writer {
    // Whether a recorded folder was closed by its own mode and is open to its owner now.
    pub(crate) fn lend(&mut self, named: &Path, at: &Path) -> bool {
        let Ok(prefix) = named.strip_prefix(&self.root) else { return false };
        let records = self.inner.lock().unwrap_or_else(|e| e.into_inner()).range(self.start, self.end);
        records.is_ok_and(|records| lend_folders(&records, prefix, at, None).unwrap_or(false))
    }

    // A cancel has already ended the copy, so cleanup uses the recorded items regardless of the cancel flag.
    pub(crate) fn try_clear(&mut self, named: &Path, at: &Path, claimed: bool) -> Result<bool, ClearError> {
        let readback = Readback::cleanup();
        let expired = |error| ClearError { refused: Refused::Io(error), unverified: true };
        if !self.usable() {
            return Ok(false);
        }
        // A merge keeps the records of all its folders together, and this one's are those below its place there.
        let Ok(prefix) = named.strip_prefix(&self.root).map(Path::to_path_buf) else { return Ok(false) };
        let records = self.inner.lock().unwrap_or_else(|e| e.into_inner()).range(self.start, self.end).map_err(io::Error::other).map_err(Refused::Io)?;
        // A drive that does not tell its type gets the strict comparison, which only ever leaves more.
        let folder = at.to_path_buf();
        let magic = readback.probe(move || folder_magic(&folder)).map_err(expired)?;
        let times = magic.ok().flatten().is_none_or(|magic| !own_times(magic));
        let mounts = crate::backend::iomount::mountinfo().unwrap_or_default();
        let handle = Handle { records: None, saved: None, root: named.to_path_buf(), count: self.count, coverage: Coverage::Partial };
        lend_folders(&records, &prefix, at, Some(readback)).map_err(|error| {
            if error.kind() == io::ErrorKind::TimedOut { expired(error) } else { Refused::Io(error).into() }
        })?;
        let mut report = Report { total: self.count, removed: 0, kept: Vec::new(), unsaved: false, retained: None };
        let mut claims = CopyClaims::default();
        let mut offset = records.end();
        let removal = Removal { claimed, times, readback: Some(readback) };
        while let Some(bytes) = records.previous(&mut offset).map_err(|e| Refused::Io(io::Error::other(e)))? {
            readback.running().map_err(expired)?;
            let Some(mut record) = decode(&bytes) else { return Ok(false) };
            let Ok(rel) = record.rel.strip_prefix(&prefix) else { continue };
            record.rel = rel.to_path_buf();
            remove_one(&handle, at, &record, &mounts, removal, &mut claims, &mut report)
                .map_err(|refused| ClearError { refused, unverified: true })?;
            if let Some(kept) = report.retained.take() {
                return Err(Refused::Kept(kept).into());
            }
        }
        if report.unsaved || report.kept.iter().any(|item| item.reason == NOT_REMOVED) {
            return Err(Refused::Io(io::Error::other(super::summarize(&report))).into());
        }
        Ok(at.symlink_metadata().is_err_and(|e| e.kind() == io::ErrorKind::NotFound))
    }
}

fn lend_folders(records: &Records, prefix: &Path, at: &Path, readback: Option<Readback<'_>>) -> io::Result<bool> {
    let (mut offset, mut lent) = (records.start(), false);
    while let Some(bytes) = records.next(&mut offset).map_err(io::Error::other)? {
        if let Some(readback) = readback {
            readback.running()?;
        }
        if let Some(record) = decode(&bytes)
            && let Ok(rel) = record.rel.strip_prefix(prefix)
            && record.identity().is_dir()
        {
            lent |= lend(at, rel, &record.identity())?;
        }
    }
    Ok(lent)
}

// A copy that took a read-only mode refuses the removal of its items, so a folder of this copy gets the owner's bits back.
fn lend(root: &Path, rel: &Path, made: &ItemIdentity) -> io::Result<bool> {
    use crate::oflags::{O_DIRECTORY, O_NOFOLLOW, O_PATH};
    let open = |(path, _parent): (std::path::PathBuf, _)| {
        std::fs::OpenOptions::new().read(true).custom_flags(O_DIRECTORY | O_NOFOLLOW | O_PATH).open(path)
    };
    // A folder that went or was replaced is left to the removal, which looks at it again.
    let Ok(dir) = held_entry(root, rel).and_then(open) else { return Ok(false) };
    let meta = dir.metadata()?;
    let closed = meta.mode() & 0o700 != 0o700 && made.same_item(&ItemIdentity::record(&meta));
    Ok(closed && std::fs::set_permissions(held_path(&dir), Permissions::from_mode(meta.mode() & 0o7777 | 0o700)).is_ok())
}
