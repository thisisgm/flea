// The next small files of a server, read side by side while the one loop that writes them waits a short window at a time.
use super::{held_path, space::SourceFs};
use crate::backend::copyread::FUSE_MAGIC;
use crate::backend::iomount::{self, Pace};
use crate::backend::{extclass, picker, regfile, undo::ItemIdentity};
use crate::error::FleaError;
use crate::oflags::O_NOFOLLOW;
use std::collections::HashMap;
use std::fs::{File, Metadata};
use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

const READERS: usize = 8;
pub(crate) const WINDOW: usize = 16;
// Eight of these are 8 seconds of a line of 32 KiB per second, well under the silence that ends a copy.
const LARGEST: u64 = 32 * 1024;
const NFS_MAGIC: i64 = 0x6969;

// A whole file, where it stands and its bytes, unchanged from its open to the last byte.
pub(super) type Held = (Metadata, SourceFs, Vec<u8>);

#[derive(Default)]
pub(crate) struct Ahead {
    // None for a file the loop opens itself: too large, with holes, changed or refused.
    held: HashMap<PathBuf, Option<Held>>,
    // This copy waited the whole limit for a server, so what is left on it fails at once.
    pub(crate) silent: bool,
}

impl Ahead {
    pub(super) fn take(&mut self, named: &Path) -> Option<Held> {
        self.held.remove(named).flatten()
    }

    pub(crate) fn seen(&self, named: &Path) -> Option<Metadata> {
        Some(self.held.get(named)?.as_ref()?.0.clone())
    }

    // Reads the first of `files` and those after it, through `dir` when the caller holds their folder open.
    // It ends early only at Cancel, or once the server has said nothing for the usual limit.
    pub(crate) fn read(
        &mut self,
        dest: &Path,
        dir: Option<&File>,
        cancel: &AtomicBool,
        files: impl Iterator<Item = PathBuf>,
    ) -> Result<(), FleaError> {
        // Asked before the first name, so a copy to a server costs it no look more.
        let table = iomount::mount_table().ok();
        let Some(table) = table.filter(|table| !iomount::is_remote_in(dest, table)) else {
            return Ok(());
        };
        let mut files = files.take(WINDOW).peekable();
        let next = files.peek().cloned();
        let Some(next) = next.filter(|next| !self.held.contains_key(next)) else {
            return Ok(());
        };
        // Desktop SMB is slower side by side.
        let magic = match (extclass::gvfs_root(&next), table.enclosing_spelled(&next)) {
            (Some(root), _) if root.to_string_lossy().contains("/sftp:") => FUSE_MAGIC,
            (None, Some(mount)) if mount.fstype() == "fuse.sshfs" => FUSE_MAGIC,
            (None, Some(mount)) if matches!(mount.fstype(), "nfs" | "nfs4") => NFS_MAGIC,
            _ => return Ok(()),
        };
        #[cfg(test)]
        let magic = crate::backend::fsinfo::FAKE_MAGIC.get().unwrap_or(magic);
        let files: Vec<PathBuf> = files.collect();
        let mount = iomount::mount_key_in(&next, &table);
        let stuck = || iomount::is_stuck(&mount, iomount::STUCK_TTL);
        // A mount another part of Flea gave up on may still answer, so the loop asks it itself.
        if !self.silent && (files.len() < 2 || stuck()) {
            return Ok(());
        }
        #[cfg(test)]
        let hook = HOOK.with(|hook| hook.borrow().clone());
        let (root, first) = (mount.clone(), next.clone());
        let dir = dir.and_then(|dir| dir.try_clone().ok());
        let work = move |pace: &Arc<Pace>| {
            if let (None, Some(folder)) = (&dir, first.parent()) {
                let size = folder.metadata().ok().map(|folder| folder.len());
                picker::folder_first(&root, folder, size, files.len(), pace);
            }
            let read = &|named: &PathBuf| {
                #[cfg(test)]
                hook.iter().for_each(|hook| hook(named));
                let held = dir.as_ref().zip(named.file_name());
                let at =
                    held.map_or_else(|| named.clone(), |(dir, name)| held_path(dir).join(name));
                (named.clone(), whole(&at, magic, pace))
            };
            let shares = files.chunks(files.len().div_ceil(READERS));
            std::thread::scope(|scope| {
                let part = |files| move || Vec::from_iter(<[PathBuf]>::iter(files).map(read));
                let readers = Vec::from_iter(shares.map(|files| scope.spawn(part(files))));
                let done = readers.into_iter().filter_map(|reader| reader.join().ok());
                done.flatten().collect()
            })
        };
        let stop = || cancel.load(Ordering::Relaxed);
        let limit = iomount::BULK_DEADLINE;
        #[cfg(test)]
        let limit = SILENCE.get().unwrap_or(limit);
        let read = iomount::call_paced_until(&next, &table, "copy", limit, &stop, work);
        self.silent = read.is_err() && stuck();
        match read {
            Err(e) if self.silent || stop() => return Err(e),
            read => self.held = read.unwrap_or_default(),
        }
        Ok(())
    }
}

// The looks the loop takes too: before the open, so a pipe is never opened, at the open, and after the last byte.
fn whole(at: &Path, magic: i64, pace: &Pace) -> Option<Held> {
    let small = |meta: &Metadata| meta.is_file() && meta.len() <= LARGEST;
    at.symlink_metadata().ok().filter(small)?;
    pace.beat();
    let (mut file, meta) = regfile::open_if_regular_with_meta(at, O_NOFOLLOW).ok()?;
    pace.beat();
    let len = small(&meta).then_some(meta.len())?;
    let mut bytes = Vec::new();
    let read = file.by_ref().take(len + 1).read_to_end(&mut bytes);
    pace.beat();
    // Fewer blocks than bytes can mean holes, which only the loop keeps; a hole reads as a page of zeros.
    let empty = |page: &[u8]| page.iter().all(|byte| *byte == 0);
    let holes = meta.blocks() * 512 < len && bytes.chunks(4096).any(empty);
    let same = ItemIdentity::record(&meta) == ItemIdentity::record(&file.metadata().ok()?);
    let (dev, magic) = (meta.dev(), Some(magic));
    let fs = SourceFs { dev, magic };
    let whole = read.is_ok() && same && !holes && bytes.len() as u64 == len;
    whole.then_some((meta, fs, bytes))
}

#[cfg(test)]
pub(crate) type Hook = std::sync::Arc<dyn Fn(&Path) + Send + Sync>;

#[cfg(test)]
thread_local! {
    // Runs on a reader before it looks at a file of a window this thread asked for.
    pub(crate) static HOOK: std::cell::RefCell<Option<Hook>> = const { std::cell::RefCell::new(None) };
    pub(crate) static SILENCE: std::cell::Cell<Option<std::time::Duration>> = const { std::cell::Cell::new(None) };
}
