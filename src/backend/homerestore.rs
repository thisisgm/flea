// Undo puts a home Trash entry back in-process, the way gvfsd-trash restores it, when the entry's own record proves it.
use crate::backend::hometrash::{home_trash_root, info_name, sync_folders};
use crate::backend::opsreq::destdir::spelled;
use crate::backend::trash::Entry;
use crate::paths::percent_decode_bytes;
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

// The whole sentence undo refuses with when an item already has the trashed item's name.
pub(crate) const RESTORE_TAKEN: &str = "an item with that name is already there, so undo left it in the Trash";

// None means this entry is not one the home Trash proves, so gio restores it exactly as before.
pub(crate) fn restore_from_home(entry: &Entry) -> Option<Result<(), String>> {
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
    // gio recreates a missing original folder before it moves the item back.
    std::fs::create_dir_all(parent).ok()?;
    match crate::backend::renamecompat::rename_noreplace(&kept, &entry.original) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => return Some(Err(RESTORE_TAKEN.to_string())),
        // To another drive or a server the item is copied back here: gio can miss an item that has just come to the Trash.
        Err(e) if e.kind() == std::io::ErrorKind::CrossesDevices => {
            if let Err(e) = move_back(&kept, &entry.original) {
                return Some(Err(e.msg));
            }
        }
        // Any other failure leaves the item in the Trash for gio.
        Err(_) => return None,
    }
    let _ = std::fs::remove_file(&record);
    let mut dirs = BTreeSet::from([parent.to_path_buf(), files, info]);
    // An open batch takes the three folders for its one sync at close; a lone restore syncs them now.
    BATCH.with(|open| match open.borrow_mut().as_mut() {
        Some(batch) => batch.append(&mut dirs),
        None => sync_folders(&mut dirs),
    });
    Some(Ok(()))
}

// A record is two short lines and a path, so one past this is not one; a link or a fifo in its place is refused at the open.
const RECORD_BYTES: u64 = 64 * 1024;

fn read_record(record: &Path) -> Option<Vec<u8>> {
    crate::backend::regfile::read_bytes(record, RECORD_BYTES, crate::oflags::O_NOFOLLOW).ok()
}

fn move_back(kept: &Path, original: &Path) -> Result<(), crate::error::FleaError> {
    let (never, mut sink) = (std::sync::atomic::AtomicBool::new(false), |_: u64, _: u64| {});
    let mut durability = crate::backend::durable::Durability::begin(original.parent().unwrap_or(original));
    let mut progress = crate::backend::copyfile::Progress { cancel: &never, on_bytes: &mut sink, tree: None,
        partial: None, manifest: None, durability: Some(&mut durability), for_move: true };
    crate::backend::copyfile::move_any(kept, original, &mut progress)
}

thread_local! {
    // The folders restores in the open batch moved items into or out of; None while no batch is open.
    static BATCH: RefCell<Option<BTreeSet<PathBuf>>> = const { RefCell::new(None) };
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
                *open = Some(BTreeSet::new());
            }
            outermost
        });
        Self { opened }
    }

    // Closes the batch at the point the next step needs its folders synced; the drop does the syncing.
    pub(crate) fn close(self) {}
}

impl Drop for SyncBatch {
    // The items are back already, so a folder that will not sync is not a failure.
    fn drop(&mut self) {
        if self.opened
            && let Some(mut dirs) = BATCH.with(|open| open.borrow_mut().take()) {
                sync_folders(&mut dirs);
            }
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

    // gio misses an item that has just come to the Trash, so an item for another drive is copied back without it.
    #[test]
    fn an_item_for_another_drive_goes_back_without_gio() {
        use crate::backend::{copyfile::test_force_exdev, renamecompat::test_fail_renameat2};
        let d = TestDir::new("homerestore-drive");
        let trash = d.dir("Trash");
        d.dir("Trash/files");
        d.dir("Trash/info");
        d.dir("share");
        let kept = d.file("Trash/files/a.txt", "old");
        let original = d.join("share/a.txt");
        let body = format!("[Trash Info]\nPath={}\nDeletionDate=2026-10-09T00:00:00\n", percent_encode(original.as_os_str().as_bytes()));
        let record = d.file("Trash/info/a.txt.trashinfo", &body);
        let entry = Entry { original: original.clone(), uri: "trash:///a.txt".into(), before: Vec::new(), trashed_at: String::new(), folder: None };
        set_test_trash_root(Some(trash));
        test_force_exdev(true);
        d.file("share/a.txt", "new");
        test_fail_renameat2(libc::EXDEV);
        assert!(matches!(restore_from_home(&entry), Some(Err(_))), "a taken name is refused");
        assert_eq!(std::fs::read_to_string(&original).unwrap(), "new");
        assert!(kept.exists() && record.exists(), "the item stays in the Trash");
        std::fs::remove_file(&original).unwrap();
        test_fail_renameat2(libc::EXDEV);
        assert!(matches!(restore_from_home(&entry), Some(Ok(()))));
        test_force_exdev(false);
        set_test_trash_root(None);
        assert_eq!(std::fs::read_to_string(&original).unwrap(), "old");
        assert!(!kept.exists() && !record.exists(), "the item and its record left the Trash");
    }

    // A restore copied to another drive is confirmed before the only other copy leaves the Trash.
    #[test]
    fn a_restore_the_drive_will_not_confirm_keeps_the_item_in_the_trash() {
        use crate::backend::{copyfile::test_force_exdev, durable};
        durable::test_reset();
        let d = TestDir::new("homerestore-confirm");
        let kept = d.file("kept.txt", "body");
        let original = d.join("back.txt");
        test_force_exdev(true);
        durable::test_set_fail_files(true);
        let refused = move_back(&kept, &original);
        durable::test_reset();
        assert_eq!(refused.expect_err("no confirm").msg, durable::DIR_UNCONFIRMED);
        assert_eq!(std::fs::read_to_string(&kept).unwrap(), "body", "the Trash still has it");
        // The unconfirmed copy is this restore's own, so the test clears it before trying again.
        let _ = std::fs::remove_file(&original);
        let restored = move_back(&kept, &original);
        test_force_exdev(false);
        restored.expect("the restore lands");
        assert!(durable::test_counts().0 >= 1, "its bytes were synced first");
        assert!(!kept.exists());
    }
}
