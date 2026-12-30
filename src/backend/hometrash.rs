// Issue 261: Replace on a location with no Trash keeps the old item in the home Trash.
use crate::backend::copyfile::deep;
use crate::backend::copyfile::stamps::{self, Stamps};
use crate::backend::copyfile::sync::sync_tree;
use crate::backend::opsreq::destdir::spelled;
use crate::backend::trash::Entry;
use std::ffi::OsStr;
#[cfg(test)]
use std::ffi::OsString;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

#[path = "hometrash_record.rs"]
mod record;
pub(crate) use record::{info_name, random_number, reserve};
#[cfg(test)]
pub(crate) use record::{test_fail_record_sync, test_take_record_syncs};

// GVFS backends do not implement trash for shares mounted through the FUSE bridge.
pub fn trashable(path: &Path) -> bool {
    crate::backend::extclass::gvfs_root(path).is_none_or(|share| {
        !flea::gvfs_paths::names_share(&share.file_name().unwrap_or_default().to_string_lossy())
    })
}

#[cfg(test)]
#[test]
fn trash_is_unavailable_on_an_alternate_bridge() {
    let path = Path::new("/home/u/bridge/smb-share:server=nas,share=data/file");
    assert!(trashable(path));
    crate::backend::gvfsroot::with_test_bridge("/home/u/bridge", || {
        assert!(!trashable(path));
    });
}

// Encodes a Trash file name or path for its URI or record: every raw byte outside the unreserved set rides as one uppercase %XX triplet, with / kept literal.
pub(crate) fn percent_encode(s: &[u8]) -> String {
    const UNRESERVED: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_.~/";
    let mut out = String::with_capacity(s.len());
    for b in s {
        if UNRESERVED.contains(b) {
            out.push(*b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

// The home Trash gio restores from: the test override under cfg(test), else the data home's Trash.
#[cfg(test)]
thread_local! {
    static TRASH_ROOT: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

// Points one test thread's home Trash at its own sandbox; no test may move anything into a Trash named by the process env.
#[cfg(test)]
pub(crate) fn set_test_trash_root(root: Option<PathBuf>) {
    TRASH_ROOT.with(|slot| *slot.borrow_mut() = root);
}

// Reads the override first, so a test without one refuses before any mkdir rather than touching a real Trash.
pub(crate) fn home_trash_root() -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(root) = TRASH_ROOT.with(|slot| slot.borrow().clone()) {
        return Some(root);
    }
    #[cfg(test)]
    return None;
    #[cfg(not(test))]
    return crate::userfile::data_home().ok().map(|home| home.join("Trash"));
}

// The whole sentence a home Trash move that failed for any reason refuses with.
pub(crate) const HOME_TRASH_FAILED: &str = "the item already there could not be moved to the home Trash, so nothing was replaced";
// The whole sentence a home Trash move refuses with when the home Trash's filesystem has no room left.
pub(crate) const HOME_TRASH_FULL: &str = "there is not enough room in the home Trash for the item already there, so nothing was replaced";
// The whole sentence a home Trash move refuses with when the original folder came away only in part.
pub(crate) const HOME_TRASH_PARTIAL: &str = "the folder was only partly removed from its place, and its complete copy is in the home Trash";
// The whole sentence a home Trash move refuses with when the original changed while its copy was made.
pub(crate) const HOME_TRASH_CHANGED: &str = "the item already there changed while it was being moved to the home Trash, so nothing was replaced";
// The whole sentence for a folder something was still writing to while it was being removed.
pub(crate) const HOME_TRASH_PART_CHANGED: &str = "the folder changed while it was being moved to the home Trash, so what changed stays in its place and the rest is in the home Trash";

// Names the refusal for a failed copy once the free room on the home Trash's filesystem is known.
pub(crate) fn sentence_after_copy(free_bytes: u64) -> &'static str {
    if free_bytes == 0 { HOME_TRASH_FULL } else { HOME_TRASH_FAILED }
}

// Names the refusal for a filesystem call that failed directly, where the errno is in hand.
pub(crate) fn sentence_for_io(error: &std::io::Error) -> &'static str {
    const ENOSPC: i32 = 28;
    if error.raw_os_error() == Some(ENOSPC) { HOME_TRASH_FULL } else { HOME_TRASH_FAILED }
}

pub(crate) use crate::backend::trashdate::deletion_date_local;

#[cfg(test)]
thread_local! {
    static TEST_FREE: std::cell::RefCell<Option<(std::path::PathBuf, u64)>> = const { std::cell::RefCell::new(None) };
}

// Test seam: free_bytes answers `free` for exactly `dir`, and the real statfs for every other path.
#[cfg(test)]
pub(crate) fn test_set_free(at: Option<(std::path::PathBuf, u64)>) {
    TEST_FREE.with(|v| *v.borrow_mut() = at);
}

// Reads the free room on the home Trash's filesystem through the one statfs reader, so a failed copy on a full one says so.
fn free_bytes(dir: &Path) -> u64 {
    #[cfg(test)]
    if let Some(free) = TEST_FREE.with(|v| v.borrow().as_ref().filter(|(at, _)| at == dir).map(|(_, f)| *f)) {
        return free;
    }
    crate::backend::fsinfo::read(dir).map(|info| info.free).unwrap_or(u64::MAX)
}

// Makes the home Trash's two folders owner-only, the way gio does on first use.
pub(crate) fn trash_dirs(root: &Path) -> std::io::Result<(PathBuf, PathBuf)> {
    let (files, info) = (root.join("files"), root.join("info"));
    for dir in [&files, &info] {
        std::fs::DirBuilder::new().mode(0o700).recursive(true).create(dir)?;
    }
    Ok((files, info))
}

// The entry a home Trash move answers, under the file name it took.
fn home_entry(original: &Path, candidate: &OsStr) -> Entry {
    Entry { original: original.to_path_buf(), uri: format!("trash:///{}", percent_encode(candidate.as_bytes())), before: Vec::new(), trashed_at: String::new(), folder: None }
}

// Moves one replaced item into the home Trash the freedesktop way and answers its trash:/// entry.
pub(crate) fn trash_to_home(original: &Path, cancel: &AtomicBool) -> Result<Entry, String> {
    // A cancel that landed before the copy starts costs no Trash entry at all.
    if cancel.load(Ordering::Relaxed) {
        return Err(crate::backend::collide::CANCELLED.to_string());
    }
    let target = crate::backend::opsreq::destdir::resolve_held_existing(original)
        .map_err(|_| crate::backend::collide::TRASH_REFUSED.to_string())?;
    let Some(root) = home_trash_root() else { return Err(HOME_TRASH_FAILED.to_string()) };
    let (files, info) = trash_dirs(&root).map_err(|e| sentence_for_io(&e).to_string())?;
    let Some(name) = original.file_name() else { return Err(HOME_TRASH_FAILED.to_string()) };
    // gio restores this item, and it never finds a name again that it has restored once. So the suffix is random.
    let random = random_number() as u32 as usize + 2;
    let (candidate, info_path) = reserve(Some(&files), &info, original, name, random, true, &|| {})
        .map_err(|e| sentence_for_io(&e).to_string())?;
    let files_path = files.join(&candidate);
    stamps::begin();
    let placed = place_copy(target.path(), &files_path, &files, cancel);
    let seen = stamps::take().unwrap_or_default();
    if let Err(reason) = placed {
        drop_orphan(&files_path, &info_path);
        return Err(reason);
    }
    if let Err(e) = sync_tree(&files_path).and(sync_dir(&files)).and(sync_dir(&info)) {
        drop_orphan(&files_path, &info_path);
        return Err(sentence_for_io(&e).to_string());
    }
    take_original(target.path(), &files_path, &info_path, &seen)?;
    Ok(home_entry(original, &candidate))
}

#[cfg(test)]
thread_local! {
    static OTHER_FS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

// Test seam: every item reads as sitting on another filesystem than the home Trash.
#[cfg(test)]
pub(crate) fn test_set_other_filesystem(on: bool) {
    OTHER_FS.with(|v| v.set(on));
}

fn filesystems_match_target(
    target: &crate::backend::opsreq::destdir::HeldTarget<'_>,
    root: &Path,
) -> Option<bool> {
    use std::os::unix::fs::MetadataExt;
    #[cfg(test)]
    if OTHER_FS.with(|v| v.get()) {
        return Some(false);
    }
    let parent = target.parent_path()?.metadata().ok()?;
    // GLib reads the item's own device, so a mounted or nested volume under a shared parent still goes to gio.
    if target.path().symlink_metadata().is_ok_and(|own| own.dev() != parent.dev()) {
        return Some(false);
    }
    let trash = root.ancestors().find_map(|at| at.metadata().ok())?;
    Some(trash.dev() == parent.dev())
}

// Compares the item's folder with the home Trash, or the nearest folder above it that exists yet; None when either cannot be read.
fn filesystems_match(original: &Path, root: &Path) -> Option<bool> {
    let target = crate::backend::opsreq::destdir::resolve_held_existing(original).ok()?;
    filesystems_match_target(&target, root)
}

// The home Trash and the item's file name when the item may be renamed into it in-process; an item inside the Trash itself, or on another filesystem, is left to gio.
fn rename_target_for<'a>(
    original: &'a Path,
    target: Option<&crate::backend::opsreq::destdir::HeldTarget<'_>>,
) -> Option<(PathBuf, &'a OsStr)> {
    let root = home_trash_root()?;
    let name = original.file_name()?;
    // A record's Path= is absolute in the home Trash, so a relative path is gio's too.
    let same = match target {
        Some(target) => filesystems_match_target(target, &root) == Some(true),
        None => filesystems_match(original, &root) == Some(true),
    };
    if !original.is_absolute() || spelled(original).starts_with(&root) || !same {
        return None;
    }
    Some((root, name))
}

// True unless original is known to be off the home Trash's device, so an unknown home or a failed stat never opens a disk's own Trash.
// A nested Btrfs subvolume has a device number of its own and answers false even on the home disk; the rename out of it then fails and the older path runs.
pub(crate) fn on_home_filesystem(original: &Path) -> bool {
    home_trash_root().is_none_or(|root| filesystems_match(original, &root) != Some(false))
}

pub(crate) fn on_home_filesystem_target(target: &crate::backend::opsreq::destdir::HeldTarget<'_>) -> bool {
    home_trash_root().is_none_or(|root| filesystems_match_target(target, &root) != Some(false))
}

// Whether rename_to_home would try this item, so a batch knows before it moves anything which paths still need gio.
pub(crate) fn renames_to_home(original: &Path) -> bool {
    rename_target_for(original, None).is_some()
}

#[cfg(test)]
thread_local! {
    static VANISH: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

// Test seam: this path is deleted as a batch starts to rename it, after the batch has already counted it as renameable.
#[cfg(test)]
pub(crate) fn test_vanish_on_rename(path: Option<PathBuf>) {
    VANISH.with(|slot| *slot.borrow_mut() = path);
}

// Renames one item into the home Trash on its own filesystem, as gio does there; None means nothing moved and gio still runs.
pub(crate) fn rename_to_home(original: &Path, unsynced: &mut std::collections::BTreeSet<PathBuf>, durable: &mut Option<bool>) -> Option<Result<Entry, String>> {
    rename_to_home_batched(original, unsynced, None, durable)
}

pub(crate) fn rename_to_home_batched(
    original: &Path,
    unsynced: &mut std::collections::BTreeSet<PathBuf>,
    mut pinned: Option<&mut crate::backend::homerestore::PinnedSyncSet>,
    durable: &mut Option<bool>,
) -> Option<Result<Entry, String>> {
    if let Some(set) = pinned.as_deref_mut() && crate::backend::opsreq::destdir::is_held(original) {
        set.reserve_for(original.parent().unwrap_or(original), 2);
    }
    let target = match crate::backend::opsreq::destdir::resolve_held_existing(original) {
        Ok(target) => target,
        Err(_) => return Some(Err(crate::backend::collide::TRASH_REFUSED.to_string())),
    };
    let (root, name) = rename_target_for(original, Some(&target))?;
    #[cfg(test)]
    if VANISH.with(|slot| slot.borrow().as_deref() == Some(original)) {
        let _ = std::fs::remove_file(target.path());
    }
    let (files, info) = trash_dirs(&root).ok()?;
    // A drive Flea confirms syncs each record before its item moves; a fixed disk writes it as gio does, unsynced.
    let confirm = *durable.get_or_insert_with(|| target.parent_path().is_some_and(crate::backend::durable::dest_is_durable));
    let (candidate, info_path) = match reserve(Some(&files), &info, original, name, 1, confirm, &|| {}) {
        Ok(reserved) => reserved,
        Err(e) if matches!(e.kind(), std::io::ErrorKind::StorageFull | std::io::ErrorKind::FileTooLarge | std::io::ErrorKind::QuotaExceeded) => {
            return Some(Err(format!("{}: {}", crate::error::path_in_message(original), crate::error::io_message(&e))));
        }
        Err(_) => return None,
    };
    if let Err(e) = crate::backend::renamecompat::rename_noreplace(target.path(), &files.join(&candidate)) {
        let _ = std::fs::remove_file(&info_path);
        // An item gone before its move is the Issue 88 refusal; any other failure (EXDEV, EBUSY, a taken name) keeps gio.
        let gone = e.kind() == std::io::ErrorKind::NotFound && target.path().symlink_metadata().is_err();
        return gone.then(|| Err(crate::backend::collide::TRASH_REFUSED.to_string()));
    }
    // The batch syncs Trash and pinned parents once at settle; a lone call syncs its pinned parent now.
    if let Some(dir) = target.into_pinned_dir() {
        match pinned {
            Some(set) => set.push(dir, original.parent().unwrap_or(original).to_path_buf()),
            None => { let _ = sync_pinned_dir(&dir); }
        }
        unsynced.extend([files, info]);
    } else {
        unsynced.extend([files, info].into_iter().chain(original.parent().map(Path::to_path_buf)));
    }
    Some(Ok(home_entry(original, &candidate)))
}

#[cfg(test)]
thread_local! {
    static FOLDER_SYNCS: std::cell::Cell<(usize, usize)> = const { std::cell::Cell::new((0, 0)) };
    static PINNED_SYNCS: std::cell::RefCell<Vec<(u64, u64)>> = const { std::cell::RefCell::new(Vec::new()) };
}

// Test seam: how many batches synced their folders, and how many folders they synced in all, since the last read.
#[cfg(test)]
pub(crate) fn test_take_folder_syncs() -> (usize, usize) {
    FOLDER_SYNCS.with(|v| v.replace((0, 0)))
}

// Test seam: (dev, ino) pairs synced directly through a pinned directory descriptor since the last read.
#[cfg(test)]
pub(crate) fn test_take_pinned_syncs() -> Vec<(u64, u64)> {
    PINNED_SYNCS.with(|v| std::mem::take(&mut *v.borrow_mut()))
}

// Syncs an already-pinned directory descriptor directly without re-walking any path.
pub(crate) fn sync_pinned_dir(dir: &std::fs::File) -> std::io::Result<()> {
    let result = dir.sync_all();
    #[cfg(test)]
    if result.is_ok() && let Ok(meta) = dir.metadata() {
        use std::os::unix::fs::MetadataExt;
        PINNED_SYNCS.with(|v| v.borrow_mut().push((meta.dev(), meta.ino())));
    }
    result
}

// Syncs every folder a batch of renames left, once each; the entries are real already, so a failed sync is ignored.
pub(crate) fn sync_folders(unsynced: &mut std::collections::BTreeSet<PathBuf>) {
    if unsynced.is_empty() {
        return;
    }
    #[cfg(test)]
    FOLDER_SYNCS.with(|v| v.set((v.get().0 + 1, v.get().1 + unsynced.len())));
    for dir in std::mem::take(unsynced) {
        let _ = sync_dir(&dir);
    }
}

// Copies the original into the Trash files folder whole, a symlink as a link and never followed.
fn place_copy(original: &Path, files_path: &Path, room: &Path, cancel: &AtomicBool) -> Result<(), String> {
    let mut sink = |_: u64, _: u64| {};
    let mut progress = crate::backend::copyfile::Progress { cancel, on_bytes: &mut sink, tree: None,
        partial: None, manifest: None, durability: None, for_move: false, copied_entries: 0 };
    match crate::backend::copyfile::copy_any(original, files_path, &mut progress) {
        Ok(()) => Ok(()),
        // A cancel keeps its own word, which is what the transfer counts it by; copy_any already removed the partial.
        Err(_) if cancel.load(Ordering::Relaxed) => Err(crate::backend::collide::CANCELLED.to_string()),
        // The room is read off the Trash folder itself, which stands whatever the copy left behind.
        Err(_) => Err(sentence_after_copy(free_bytes(room)).to_string()),
    }
}

// Confirms a Trash folder itself, walking held paths without following links so no swap redirects the sync.
pub(crate) fn sync_dir(dir: &Path) -> std::io::Result<()> {
    match crate::backend::opsreq::destdir::resolve_held_dir(dir)
        .map_err(crate::backend::opsreq::destdir::WalkError::into_io)?
    {
        crate::backend::opsreq::destdir::HeldTarget::Direct(path) => std::fs::File::open(path)?.sync_all(),
        crate::backend::opsreq::destdir::HeldTarget::Pinned { dir, .. } => dir.sync_all(),
    }
}

// Deletes a Trash copy and its info file, which is safe only because the original still stands.
fn drop_orphan(files_path: &Path, info_path: &Path) {
    let _ = std::fs::remove_file(info_path);
    let _ = deep::remove_deep(files_path, true);
}

// Removes the original only after its copy synced and only what that copy holds, read-only folders included, keeping a half-removed folder's copy for its owner.
fn take_original(original: &Path, files_path: &Path, info_path: &Path, seen: &Stamps) -> Result<(), String> {
    if let Err(e) = seen.unchanged(original, &AtomicBool::new(false)) {
        drop_orphan(files_path, info_path);
        return Err(if deep::is_changed(&e) { HOME_TRASH_CHANGED } else { sentence_for_io(&e) }.to_string());
    }
    let mut gone = 0;
    let Err(e) = deep::remove_counting(original, true, &mut gone, Some(seen)) else {
        return Ok(());
    };
    let stands = original.symlink_metadata().is_ok();
    if stands && gone == 0 {
        drop_orphan(files_path, info_path);
    }
    // A folder that came away only in part keeps its Trash copy, which stays restorable.
    Err(match (stands && gone > 0, deep::is_changed(&e)) {
        (true, true) => HOME_TRASH_PART_CHANGED,
        (true, false) => HOME_TRASH_PARTIAL,
        (false, true) => HOME_TRASH_CHANGED,
        (false, false) => sentence_for_io(&e),
    }
    .to_string())
}

#[cfg(test)]
#[path = "hometrash_tests.rs"]
pub(crate) mod tests;

#[cfg(test)]
#[path = "hometrash_longname_tests.rs"]
mod longname_tests;
