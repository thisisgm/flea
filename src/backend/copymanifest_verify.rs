// Confirm the known landing before a folder move starts removing any of its source.
use super::{Writer, decode, remove::held_entry};
use crate::backend::copyfile::{deep::changed_since, held_path};
use crate::backend::undo::ItemIdentity;
use std::fs::{File, OpenOptions, Permissions};
use std::io;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;

impl Writer {
    pub(crate) fn verify(&mut self, root: &Path) -> io::Result<Option<ItemIdentity>> {
        self.flush();
        if self.overflow || self.failed.is_some() || self.count == 0 {
            return Err(io::Error::other(
                "the copied folder records could not be read",
            ));
        }
        let records = {
            let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            inner
                .range(self.start, self.end)
                .map_err(io::Error::other)?
        };
        let mut offset = records.start();
        let mut root_mode = None;
        while let Some(bytes) = records.next(&mut offset).map_err(io::Error::other)? {
            let record = decode(&bytes).ok_or_else(changed_since)?;
            let (path, _parent) = held_entry(root, &record.rel)?;
            let meta = path.symlink_metadata()?;
            let current = ItemIdentity::record(&meta);
            let expected = record.identity();
            if !expected.same_item(&current) || !expected.is_dir() && !expected.unedited(&current) {
                return Err(changed_since());
            }
            if record.rel.as_os_str().is_empty() && self.count > 1 && meta.mode() & 0o100 == 0 {
                root_mode = Some(SearchMode::lend(root, &expected)?);
            }
        }
        root_mode.map(SearchMode::restore).transpose()
    }
}

// The drive can land a root with mode 000. Lend search permission to that verified inode while checking its children.
struct SearchMode {
    dir: File,
    mode: u32,
}

impl SearchMode {
    fn lend(path: &Path, expected: &ItemIdentity) -> io::Result<Self> {
        use crate::oflags::{O_DIRECTORY, O_NOFOLLOW, O_PATH};
        let dir = OpenOptions::new()
            .read(true)
            .custom_flags(O_DIRECTORY | O_NOFOLLOW | O_PATH)
            .open(path)?;
        let meta = dir.metadata()?;
        if !expected.same_item(&ItemIdentity::record(&meta)) {
            return Err(changed_since());
        }
        let mode = meta.mode() & 0o7777;
        std::fs::set_permissions(held_path(&dir), Permissions::from_mode(mode | 0o100))?;
        Ok(Self { dir, mode })
    }

    fn restore(self) -> io::Result<ItemIdentity> {
        self.restore_mode()?;
        Ok(ItemIdentity::record(&self.dir.metadata()?))
    }

    fn restore_mode(&self) -> io::Result<()> {
        if self.dir.metadata()?.mode() & 0o7777 == (self.mode | 0o100) {
            std::fs::set_permissions(held_path(&self.dir), Permissions::from_mode(self.mode))?;
        }
        Ok(())
    }
}

impl Drop for SearchMode {
    fn drop(&mut self) {
        let _ = self.restore_mode();
    }
}
