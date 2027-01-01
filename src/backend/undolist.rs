// A many-file copy's records in one file beside the undo history, so the history and this process hold one step for all of them.
use super::{Entry, ItemIdentity, Journal, Step};
use crate::backend::manifestdir::current_uid;
use std::collections::HashSet;
use std::fs::{DirBuilder, File, OpenOptions};
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

#[path = "undolistlocal.rs"]
mod local;
pub(super) use local::Local;
#[path = "undolistrecord.rs"]
mod record;
#[path = "undolistrun.rs"]
mod run;
#[cfg(test)]
pub(crate) use record::moved_split;
pub(crate) use record::{
    moved, moved_except, open_lists_dir, rebase_list_step, scan_known_lists, scan_known_lists_in,
    scan_list_at, scan_list_for_capture, List,
};
pub(crate) use run::Run;

pub(crate) fn folder_in(history: &Path) -> PathBuf {
    history.join(FOLDER)
}

// A run of fewer copies stays one step each, as it always was.
pub(crate) const AT_LEAST: usize = 512;
// All lists together, some 700,000 files; past it the oldest go, and a copy too big alone cannot be undone.
const MAX_BYTES: u64 = 128 * 1024 * 1024;
pub(super) const FOLDER: &str = "undo-lists";
const TREE_PREFIX: &str = "tree-";
const OWNER_ONLY: u32 = 0o700;
pub(crate) const REGULAR: u32 = 0o100000;
// Every folder of lists this process has met, so a move patches the lists that name the moved item.
static FOLDERS: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
// The lists whose step no shared history names yet, each under a lock on its folder.
static PARKED: Mutex<Vec<Parked>> = Mutex::new(Vec::new());

struct Parked {
    nonce: u64,
    path: PathBuf,
    held: Arc<ListHold>,
}

fn guard<T>(shared: &'static Mutex<T>) -> MutexGuard<'static, T> {
    shared
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

// The folder the shared history lives in, as undoshare.rs picks it.
pub(crate) fn session() -> Option<PathBuf> {
    let named = crate::userfile::env_dir("FLEA_UNDO_DIR");
    // A test names its own folder and never writes in the desktop's.
    if cfg!(test) {
        return named;
    }
    named
        .or_else(|| crate::userfile::env_dir("XDG_RUNTIME_DIR").map(|runtime| runtime.join("flea")))
}

fn meet(folder: &Path) {
    let mut folders = guard(&FOLDERS);
    if !folders.iter().any(|known| known == folder) {
        folders.push(folder.to_path_buf());
    }
}

// A lock on the folder of lists. A child forked by another thread shares it until its exec, so closing alone would not let go.
pub(super) struct ListHold(Arc<File>);

impl ListHold {
    pub(super) fn dir_fd(&self) -> Arc<File> {
        Arc::clone(&self.0)
    }
}

impl Drop for ListHold {
    fn drop(&mut self) {
        let _ = crate::uistore::unlock(&self.0);
    }
}

// A shared lock on the folder keeps every window's sweep out while a list is between two holders.
fn hold(folder: &Path) -> Option<ListHold> {
    let dir = match open_folder(folder) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let history = open_folder(folder.parent()?).ok()?;
            let at = crate::backend::copyfile::held_path(&history).join(FOLDER);
            match DirBuilder::new().mode(OWNER_ONLY).create(&at) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(_) => return None,
            }
            open_folder(&at).ok()?
        }
        result => result.ok()?,
    };
    dir.lock_shared().ok().map(|()| ListHold(Arc::new(dir)))
}

fn open_folder(folder: &Path) -> io::Result<File> {
    let dir = OpenOptions::new()
        .read(true)
        .custom_flags(crate::oflags::O_DIRECTORY | crate::oflags::O_NOFOLLOW)
        .open(folder)?;
    let meta = dir.metadata()?;
    if meta.uid() != current_uid() || meta.mode() & 0o077 != 0 {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(dir)
}

fn make_folder(history: &Path) -> std::io::Result<PathBuf> {
    let folder = history.join(FOLDER);
    for dir in [history, &folder] {
        DirBuilder::new()
            .recursive(true)
            .mode(OWNER_ONLY)
            .create(dir)?;
        let meta = dir.symlink_metadata()?;
        if !meta.is_dir() || meta.uid() != current_uid() || meta.mode() & 0o077 != 0 {
            return Err(std::io::ErrorKind::PermissionDenied.into());
        }
    }
    Ok(folder)
}

// The lists of one folder share its first lock, so many of them in hand cost one descriptor.
fn park(nonce: u64, path: PathBuf, held: ListHold) {
    let folder = |hold: &ListHold| hold.0.metadata().map(|meta| (meta.dev(), meta.ino())).ok();
    let here = folder(&held);
    let mut parked = guard(&PARKED);
    let shared = parked
        .iter()
        .find(|one| here.is_some() && folder(&one.held) == here)
        .map(|one| one.held.clone());
    parked.push(Parked {
        nonce,
        path,
        held: shared.unwrap_or_else(|| Arc::new(held)),
    });
}

pub(crate) fn store_manifest(
    history: &Path,
    write: impl FnOnce(File) -> std::io::Result<()>,
) -> std::io::Result<u64> {
    let folder = make_folder(history)?;
    meet(&folder);
    let held = hold(&folder).ok_or(std::io::ErrorKind::PermissionDenied)?;
    let nonce = (u64::from(super::nonce_high_once()) << 32) | u64::from(super::nonce_high_once());
    let path = folder.join(format!("{TREE_PREFIX}{nonce:016x}"));
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)?;
    if let Err(error) = write(file).and_then(|()| held.0.sync_all()) {
        let _ = std::fs::remove_file(&path);
        return Err(error);
    }
    park(nonce, path, held);
    Ok(nonce)
}

// None when no folder of lists has the file any more.
pub(crate) fn open_manifest(nonce: u64) -> std::io::Result<Option<File>> {
    use crate::backend::regfile::open_if_regular_with_meta;
    let leaf = format!("{TREE_PREFIX}{nonce:016x}");
    let mut folders = guard(&FOLDERS).clone();
    folders.extend(session().map(|history| history.join(FOLDER)));
    for folder in folders {
        match open_if_regular_with_meta(&folder.join(&leaf), crate::oflags::O_NOFOLLOW) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
            Ok((_, meta)) if meta.uid() != current_uid() || meta.mode() & 0o077 != 0 => {
                return Err(std::io::ErrorKind::PermissionDenied.into());
            }
            Ok((file, _)) => return Ok(Some(file.into_inner())),
        }
    }
    Ok(None)
}

// Sample input: a list with nonce 255 is the file 00000000000000ff.
fn list_entries_in(folder: &Path, include_trees: bool) -> Vec<(u64, String)> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let hex = if include_trees {
                name.strip_prefix(TREE_PREFIX).unwrap_or(&name)
            } else {
                &name
            };
            Some((u64::from_str_radix(hex, 16).ok()?, name))
        })
        .collect()
}

fn lists_in(folder: &Path, include_trees: bool) -> Vec<(u64, PathBuf)> {
    list_entries_in(folder, include_trees)
        .into_iter()
        .map(|(nonce, name)| (nonce, folder.join(name)))
        .collect()
}

// The one step that stands for a list. A merge top is always a folder, so a merge from a regular file is only ever this,
// and a build that predates it refuses to undo or redo it as a merge from another window.
fn step_of(path: &Path, dest: &Path, id: ItemIdentity, nonce: u64) -> Step {
    Step::Copied {
        from: path.to_path_buf(),
        to: dest.to_path_buf(),
        source: id.clone(),
        created: id,
        manifest: None,
        manifest_nonce: Some(nonce),
        merge: true,
        rename_fat: false,
    }
}

pub(crate) fn nonce_of(step: &Step) -> Option<u64> {
    match step {
        Step::Copied {
            source,
            merge: true,
            manifest_nonce,
            ..
        } if source.parts().2 == REGULAR => *manifest_nonce,
        _ => None,
    }
}

// Each file once, in filing order: every folder of one batch names the same one.
pub(crate) fn nonces(steps: &[Step]) -> Vec<u64> {
    let mut met = HashSet::new();
    steps
        .iter()
        .filter_map(swept_nonce)
        .filter(|nonce| met.insert(*nonce))
        .collect()
}

fn swept_nonce(step: &Step) -> Option<u64> {
    match step {
        Step::Copied {
            manifest: Some(handle),
            manifest_nonce,
            ..
        } if handle.requires_records() => *manifest_nonce,
        _ => nonce_of(step),
    }
}

pub(crate) fn needs_sweep_lock(step: &Step) -> bool {
    swept_nonce(step).is_some()
}

// These lists' steps are in the history, or nowhere, so their locks can go.
pub(crate) fn unpark(nonces: &[u64]) {
    guard(&PARKED).retain(|one| !nonces.contains(&one.nonce));
}

pub(crate) fn is_list(step: &Step) -> bool {
    nonce_of(step).is_some()
}

// Removes lists no history names, then the oldest past the cap; skipped while any window has a list in hand.
fn sweep(folder: &Path, cap: u64, live: impl FnOnce() -> Option<HashSet<u64>>) {
    let Ok(dir) = open_folder(folder).map(|f| ListHold(Arc::new(f))) else {
        return;
    };
    if !crate::uistore::try_lock_exclusive(&dir.0).unwrap_or(false) {
        return;
    }
    let lists = lists_in(&crate::backend::copyfile::held_path(&dir.0), true);
    if lists.is_empty() {
        return;
    }
    let Some(live) = live() else { return };
    let (kept, dead): (Vec<_>, Vec<_>) = lists
        .into_iter()
        .partition(|(nonce, _)| live.contains(nonce));
    let mut kept: Vec<_> = kept
        .into_iter()
        .filter_map(|(_, path)| {
            path.symlink_metadata().ok().map(|meta| {
                (
                    meta.created().or_else(|_| meta.modified()).ok(),
                    meta.len(),
                    path,
                )
            })
        })
        .collect();
    kept.sort();
    let mut total: u64 = kept.iter().map(|(_, len, _)| len).sum();
    let mut gone: Vec<PathBuf> = dead.into_iter().map(|(_, path)| path).collect();
    for (_, len, path) in kept {
        if total <= cap {
            break;
        }
        total -= len;
        gone.push(path);
    }
    for path in gone {
        let _ = std::fs::remove_file(path);
    }
}

impl Journal {
    // The history's own folder is where its lists are; what an earlier window left behind goes now.
    pub(super) fn attach_lists(&mut self, history: Option<PathBuf>) {
        self.lists = history
            .filter(|_| self.shared.is_some())
            .map(|history| history.join(FOLDER));
        if let Some(folder) = &self.lists {
            meet(folder);
            self.sweep_lists();
        }
    }

    // Held from a claim to its finish: in between no history names the list, and a sweep would take it.
    pub(super) fn hold_lists(&mut self) -> Option<ListHold> {
        let held = self.lists.as_deref().and_then(hold);
        self.stale_lists |= held.is_some();
        held
    }

    pub(super) fn sweep_lists(&mut self) {
        if let (Some(folder), Some(shared)) = (&self.lists, &self.shared) {
            sweep(folder, MAX_BYTES, || {
                crate::backend::undoshare::live_nonces(shared)
            });
            self.stale_lists = false;
        }
    }

    // Files one entry, then lets go of its lists and drops the ones this push or an earlier undo left unnamed.
    pub(super) fn file_inner(&mut self, entry: Entry, job: bool) {
        moved(entry.steps.iter().filter_map(|step| match step {
            Step::Moved { before, after, .. } => Some((before, after)),
            _ => None,
        }));
        let nonces = nonces(&entry.steps);
        self.file_entry(entry, job);
        // A busy history names nothing yet, so the locks stay with this process.
        if self.has_pending() {
            return;
        }
        if self.shared.is_none() {
            return self.release_lists(&nonces);
        }
        unpark(&nonces);
        if !nonces.is_empty() || self.stale_lists {
            self.sweep_lists();
        }
    }
}

#[cfg(test)]
#[path = "undolistkeep_tests.rs"]
mod keep_tests;
#[cfg(test)]
#[path = "undolist_tests.rs"]
mod tests;
