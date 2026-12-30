// Undo puts a home Trash entry back in-process, the way gvfsd-trash restores it, when the entry's own record proves it.
use crate::backend::hometrash::{home_trash_root, info_name, sync_folders};
use crate::backend::opsreq::destdir::{
    is_held, resolve_held_or_create_parent_ancestors, spelled, HeldTarget, WalkError,
    SYMLINK_REFUSED,
};
use crate::backend::trash::Entry;
use crate::error::FleaError;
use crate::paths::percent_decode_bytes;
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::fs::File;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

#[path = "pinned_sync.rs"]
mod pinned_sync;
pub(crate) use pinned_sync::PinnedSyncSet;

// The whole sentence undo refuses with when an item already has the trashed item's name.
pub(crate) const RESTORE_TAKEN: &str = "an item with that name is already there, so undo left it in the Trash";

// None means this entry is not one the home Trash proves, so gio restores it exactly as before.
pub(crate) fn restore_from_home(entry: &Entry) -> Option<Result<(), FleaError>> {
    let root = home_trash_root()?;
    let raw = percent_decode_bytes(entry.uri.strip_prefix("trash:///")?);
    // Only a top-level entry; a name inside a trashed folder, or a dot name, stays gio's.
    if raw.is_empty() || raw == b"." || raw == b".." || raw.contains(&b'/') {
        return None;
    }
    let name = OsStr::from_bytes(&raw);
    let (files, info) = (root.join("files"), root.join("info"));
    let (kept, record) = (files.join(name), info.join(info_name(name)));
    kept.symlink_metadata().ok()?;
    if recorded_path(&read_record(&record)?)? != spelled(&entry.original).as_os_str().as_bytes() {
        return None;
    }
    let parent = entry.original.parent()?;
    let mut ancestors = Vec::new();
    let target = if is_held(&entry.original) {
        BATCH.with(|open| {
            if let Some(batch) = open.borrow_mut().as_mut() {
                batch.pinned.reserve_for(parent, 2);
            }
        });
        match resolve_held_or_create_parent_ancestors(&entry.original, &mut ancestors) {
            Ok(target) => target,
            Err(WalkError::Symlink) => {
                return Some(Err(crate::backend::trash::restore_error(SYMLINK_REFUSED)));
            }
            Err(WalkError::Io(e)) => {
                return Some(Err(crate::backend::trash::restore_error(
                    &crate::error::io_message(&e),
                )));
            }
            Err(WalkError::NotFound) => return None,
        }
    } else {
        // gio recreates a missing original folder before it moves the item back.
        std::fs::create_dir_all(parent).ok()?;
        HeldTarget::Direct(&entry.original)
    };
    match crate::backend::renamecompat::rename_noreplace(&kept, target.path()) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => return Some(Err(crate::backend::trash::restore_error(RESTORE_TAKEN))),
        // gio cannot reach a held folder, so an item from another drive is copied back here.
        Err(e) if e.kind() == std::io::ErrorKind::CrossesDevices && is_held(&entry.original) => {
            if let Err(failure) = move_back_at(&kept, target.path(), &entry.original) {
                let mut error = crate::backend::trash::restore_error(&failure.error.msg);
                if !failure.retry_safe {
                    error.where_ = INCOMPLETE.to_string();
                }
                return Some(Err(error));
            }
        }
        Err(e) if matches!(e.kind(), std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::ReadOnlyFilesystem
            | std::io::ErrorKind::StorageFull | std::io::ErrorKind::QuotaExceeded) => {
            return Some(Err(crate::backend::trash::restore_error(&crate::error::io_message(&e))));
        }
        // A backend that cannot rename this entry can defer it to gio.
        Err(_) => return None,
    }
    let _ = std::fs::remove_file(&record);
    let mut dirs = BTreeSet::from([files, info]);
    let pinned_parent = target.into_pinned_dir();
    if pinned_parent.is_none() {
        dirs.insert(parent.to_path_buf());
    }
    // An open batch retains pinned parent fds and paths for its one sync at close; a lone restore syncs now.
    let mut sync_err: Option<std::io::Error> = None;
    BATCH.with(|open| match open.borrow_mut().as_mut() {
        Some(batch) => {
            batch.paths.append(&mut dirs);
            batch.admit_chain(pinned_parent, parent, ancestors);
        }
        None => {
            let mut batch = RestoreBatch::default();
            batch.admit_chain(pinned_parent, parent, ancestors);
            sync_err = batch.sync_pinned().err();
            sync_folders(&mut dirs);
        }
    });
    if let Some(error) = sync_err {
        let mut err = crate::backend::trash::restore_error(&format!(
            "restored item, but its folder could not be confirmed: {}",
            crate::error::io_message(&error)
        ));
        err.where_ = RESTORED_UNCONFIRMED.to_string();
        return Some(Err(err));
    }
    Some(Ok(()))
}

// A record is two short lines and a path, so one past this is not one; a link or a fifo in its place is refused at the open.
const RECORD_BYTES: u64 = 64 * 1024;

fn read_record(record: &Path) -> Option<Vec<u8>> {
    crate::backend::regfile::read_bytes(record, RECORD_BYTES, crate::oflags::O_NOFOLLOW).ok()
}

// Internal until the journal has used the disposition to decide whether it can keep the entry.
pub(crate) const INCOMPLETE: &str = "undo-restore-incomplete";
// The item was restored and its Trash record removed, and only parent directory confirmation failed.
pub(crate) const RESTORED_UNCONFIRMED: &str = "undo-restore-unconfirmed";

#[cfg(test)]
fn move_back(kept: &Path, original: &Path) -> Result<(), crate::backend::copyfile::Unmoved> {
    move_back_at(kept, original, original)
}

fn move_back_at(
    kept: &Path,
    at: &Path,
    named: &Path,
) -> Result<(), crate::backend::copyfile::Unmoved> {
    let (never, mut sink) = (std::sync::atomic::AtomicBool::new(false), |_: u64, _: u64| {});
    let mut durability = crate::backend::durable::Durability::begin(at.parent().unwrap_or(at));
    let mut progress = crate::backend::copyfile::Progress { cancel: &never, on_bytes: &mut sink, tree: None,
        partial: None, manifest: None, durability: Some(&mut durability), for_move: true, copied_entries: 0 };
    crate::backend::copyfile::move_cross_device_checked_at(
        kept,
        crate::backend::copyfile::At { at, named },
        &mut progress,
    )
}

#[derive(Default)]
struct RestoreBatch {
    paths: BTreeSet<PathBuf>,
    pinned: PinnedSyncSet,
}

impl RestoreBatch {
    // Admits leaf parent first, then created/existing ancestors strictly deepest-first so spills stay ordered.
    fn admit_chain(&mut self, leaf_parent: Option<File>, parent_path: &Path, ancestors: Vec<(PathBuf, (u64, u64))>) {
        if let Some(dir) = leaf_parent {
            self.pinned.push(dir, parent_path.to_path_buf());
        }
        for (path, id) in ancestors.into_iter().rev() {
            self.pinned.push_ancestor(path, id);
        }
    }

    fn sync_pinned(&mut self) -> std::io::Result<()> {
        self.pinned.sync_all()
    }
}

thread_local! {
    // The folders restores in the open batch moved items into or out of; None while no batch is open.
    static BATCH: RefCell<Option<RestoreBatch>> = const { RefCell::new(None) };
}

// Holds every home restore's folder syncs to its close, once per folder; close it before the journal records the undo.
pub(crate) struct SyncBatch {
    opened: bool,
}

impl SyncBatch {
    // Only the outermost batch syncs; one opened inside another leaves the folders to it.
    pub(crate) fn open() -> Self {
        let opened = BATCH.with(|open| {
            let mut open = open.borrow_mut();
            let outermost = open.is_none();
            if outermost {
                *open = Some(RestoreBatch::default());
            }
            outermost
        });
        Self { opened }
    }

    // Closes and syncs the batch, returning the first pinned-directory sync error (including across spills).
    pub(crate) fn close(mut self) -> std::io::Result<()> {
        self.flush()
    }

    fn flush(&mut self) -> std::io::Result<()> {
        if !self.opened {
            return Ok(());
        }
        self.opened = false;
        let Some(mut batch) = BATCH.with(|open| open.borrow_mut().take()) else {
            return Ok(());
        };
        let pinned = batch.sync_pinned();
        sync_folders(&mut batch.paths);
        pinned
    }
}

impl Drop for SyncBatch {
    fn drop(&mut self) {
        let _ = self.flush();
    }
}

// The raw bytes a .trashinfo record's Path= names; its value is ASCII once encoded.
// Sample input: "[Trash Info]\nPath=/home/u/caf%E9.txt\nDeletionDate=2026-10-09T22:41:03\n"
pub(crate) fn recorded_path(body: &[u8]) -> Option<Vec<u8>> {
    let text = std::str::from_utf8(body).ok()?;
    text.lines().find_map(|line| line.strip_prefix("Path=")).map(percent_decode_bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::hometrash::{percent_encode, set_test_trash_root};
    use crate::backend::testdir::TestDir;

    // Sample input: uri "trash:///sub%2Ff.txt" names sub/f.txt under files/, which only gio's own restore handles.
    #[test]
    fn a_name_inside_a_trashed_folder_or_a_dot_name_is_left_to_gio() {
        let d = TestDir::new("homerestore-nested");
        let trash = d.dir("Trash");
        d.dir("Trash/files/sub");
        d.dir("Trash/info/sub");
        let record = |name: &str, original: &Path| {
            let body = format!("[Trash Info]\nPath={}\nDeletionDate=2026-10-09T00:00:00\n", percent_encode(original.as_os_str().as_bytes()));
            d.file(&format!("Trash/info/{name}"), &body)
        };
        let entry = |uri: &str, original: &Path| Entry { original: original.to_path_buf(), uri: uri.to_string(), before: Vec::new(), trashed_at: String::new(), folder: None };
        set_test_trash_root(Some(trash));
        // A top-level entry restores, so the refusals below come from the guard and not from a lookup that finds nothing.
        let home = d.join("to/g.txt");
        d.file("Trash/files/g.txt", "top");
        let top = record("g.txt.trashinfo", &home);
        assert!(matches!(restore_from_home(&entry("trash:///g.txt", &home)), Some(Ok(()))), "a top-level entry restores in-process");
        assert_eq!(std::fs::read_to_string(&home).unwrap_or_default(), "top");
        assert!(!top.exists() && !d.join("Trash/files/g.txt").exists(), "the item and its record left the Trash");
        // Every refused uri has a file and a record that would match, so only the guard stops it.
        let original = d.join("refused/f.txt");
        let kept = d.file("Trash/files/sub/f.txt", "inside");
        let records = ["sub/f.txt.trashinfo", "..trashinfo", "...trashinfo", ".trashinfo"].map(|name| record(name, &original));
        for uri in ["trash:///sub/f.txt", "trash:///sub%2Ff.txt", "trash:///.", "trash:///..", "trash:///"] {
            assert!(restore_from_home(&entry(uri, &original)).is_none(), "{uri} is gio's to restore");
        }
        assert!(kept.is_file() && records.iter().all(|r| r.is_file()), "nothing moved and no record went");
        assert!(d.join("Trash/files").is_dir() && d.join("Trash/info").is_dir(), "the Trash folders stay");
        assert!(!d.join("refused").exists(), "nothing was created for a refused uri");
        set_test_trash_root(None);
    }

    // A restore copied to another drive is confirmed before the only other copy leaves the Trash.
    #[test]
    fn a_restore_the_drive_will_not_confirm_keeps_the_item_in_the_trash() {
        use crate::backend::durable;
        durable::test_reset();
        let d = TestDir::new("homerestore-confirm");
        let kept = d.file("kept.txt", "body");
        let original = d.join("back.txt");
        durable::test_set_fail_files(true);
        let refused = move_back(&kept, &original);
        durable::test_reset();
        assert_eq!(refused.expect_err("no confirm").error.msg, durable::DIR_UNCONFIRMED);
        assert_eq!(std::fs::read_to_string(&kept).unwrap(), "body", "the Trash still has it");
        // The unconfirmed copy is this restore's own, so the test clears it before trying again.
        let _ = std::fs::remove_file(&original);
        let restored = move_back(&kept, &original);
        assert!(restored.is_ok(), "the restore lands");
        assert!(durable::test_counts().0 >= 1, "its bytes were synced first");
        assert!(!kept.exists());
    }
}
