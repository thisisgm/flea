// The topdir Trash handles subvolume and bind mounts that gio refuses without copying between devices, plus writable sshfs and kernel NFS mounts.
use crate::backend::hometrash::{info_name, percent_encode, reserve};
use crate::backend::mountinfo::{self, TopdirKind};
use crate::backend::opsreq::destdir;
use crate::backend::trash::Entry;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
#[cfg(test)]
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

mod locations;
mod records;
mod remote_replace;
mod remote_undo;
mod restore_parent;
mod restore_record;
mod sshfs;
mod sshfs_bound;
mod sshfs_restore;
mod sshfs_restore_entry;
pub(crate) use records::{list, resolve, resolver, Record, PREFIX};
pub(crate) use remote_undo::try_restore_remote_batch;
pub(crate) use sshfs::{trash_sshfs_with_late, LatePublish};

pub(crate) fn roots() -> Vec<PathBuf> {
    locations::known()
        .into_iter()
        .map(|location| location.root)
        .collect()
}

// One trash request reads the mount table once, checks each parent folder once and decides durability per mount.
#[derive(Default)]
pub(crate) struct Batch {
    mounts: Vec<(PathBuf, PathBuf, TopdirKind)>,
    canonical: std::collections::HashMap<PathBuf, bool>,
    durable: std::collections::HashMap<PathBuf, bool>,
    opted_out: std::collections::HashMap<PathBuf, bool>,
    replace_locations: remote_replace::Locations,
}

impl Batch {
    pub(crate) fn read() -> Self {
        Self {
            mounts: mountinfo::topdir_mounts_in(&mount_body()),
            ..Self::default()
        }
    }

    // Purely lexical check via destdir::spelled (in-memory held-fd lookup, zero syscalls) and mountinfo.
    pub(crate) fn remote_mount(&self, original: &Path) -> Option<PathBuf> {
        let shown = destdir::spelled(original);
        let (mount, kind) = lexical_topdir(&self.mounts, &shown)?;
        (*kind == TopdirKind::Remote).then(|| mount.clone())
    }

    // The remote mount whose own Trash may take this item. Undo asks remote_mount instead, so an opt-out added later strands nothing.
    pub(crate) fn remote_trash_mount(&mut self, original: &Path) -> Option<PathBuf> {
        let mount = self.remote_mount(original)?;
        let left_to_gio =
            mountinfo::gio_skips_trash_of(&mount) || opted_out(&mut self.opted_out, &mount);
        (!left_to_gio).then_some(mount)
    }
}

// Read once for each mount; tables that cannot be read count as opted out.
fn opted_out(known: &mut std::collections::HashMap<PathBuf, bool>, mount: &Path) -> bool {
    if let Some(answer) = known.get(mount) {
        return *answer;
    }
    let answer = mount_options()
        .is_none_or(|[utab, fstab]| mountinfo::opts_out_of_trash(mount, &utab, &fstab));
    known.insert(mount.to_path_buf(), answer);
    answer
}

fn lexical_topdir<'a>(
    mounts: &'a [(PathBuf, PathBuf, TopdirKind)],
    original: &Path,
) -> Option<(&'a PathBuf, &'a TopdirKind)> {
    original.file_name()?;
    if !original.is_absolute()
        || original.components().any(|part| {
            matches!(
                part,
                std::path::Component::ParentDir | std::path::Component::CurDir
            )
        })
    {
        return None;
    }
    let (mount, _, kind) = mountinfo::deepest_topdir(original, mounts)?;
    if *kind == TopdirKind::None || original == mount {
        return None;
    }
    let uid = crate::backend::manifestdir::current_uid();
    if original.starts_with(mount.join(".Trash"))
        || original.starts_with(mount.join(format!(".Trash-{uid}")))
    {
        return None;
    }
    Some((mount, kind))
}

// The home filesystem keeps its fast path; mount roots and paths through aliases stay with gio.
fn topdir_root_for(
    batch: &mut Batch,
    original: &Path,
    target: Option<&destdir::HeldTarget<'_>>,
    whole_local: bool,
) -> Option<PathBuf> {
    let shown = destdir::spelled(original);
    let (mount, kind) = lexical_topdir(&batch.mounts, &shown)?;
    match *kind {
        TopdirKind::Local => {}
        TopdirKind::WholeLocal if whole_local => {
            let on_home = match target {
                Some(t) => crate::backend::hometrash::on_home_filesystem_target(t),
                None => crate::backend::hometrash::on_home_filesystem(original),
            };
            if on_home {
                return None;
            }
            // Asked here and not in the table, so undo still finds what an earlier Replace moved.
            if opted_out(&mut batch.opted_out, mount) {
                return None;
            }
        }
        _ => return None,
    }
    let mount = mount.clone();
    let parent = shown.parent()?;
    let canonical = *batch
        .canonical
        .entry(parent.to_path_buf())
        .or_insert_with(|| parent.canonicalize().is_ok_and(|real| real == parent));
    if !canonical {
        return None;
    }
    Some(mount)
}

#[cfg(test)]
thread_local! {
    static MOUNT_BODY: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}
#[cfg(test)]
pub(crate) fn test_set_mount_body(body: Option<String>) {
    MOUNT_BODY.with(|slot| *slot.borrow_mut() = body);
}
fn mount_body() -> String {
    #[cfg(test)]
    return MOUNT_BODY
        .with(|slot| slot.borrow().clone())
        .unwrap_or_default();
    #[cfg(not(test))]
    mountinfo::read_body()
}

#[cfg(test)]
thread_local! {
    static MOUNT_OPTIONS: std::cell::RefCell<Option<[String; 2]>> =
        const { std::cell::RefCell::new(Some([String::new(), String::new()])) };
}
// Test seam: the utab and fstab text, or None for a table that cannot be read.
#[cfg(test)]
pub(crate) fn test_set_mount_options(tables: Option<[String; 2]>) {
    MOUNT_OPTIONS.with(|slot| *slot.borrow_mut() = tables);
}
fn mount_options() -> Option<[String; 2]> {
    #[cfg(test)]
    return MOUNT_OPTIONS.with(|slot| slot.borrow().clone());
    #[cfg(not(test))]
    Some([
        mountinfo::read_options(Path::new("/run/mount/utab"))?,
        mountinfo::read_options(Path::new("/etc/fstab"))?,
    ])
}

// Check mount eligibility lexically first so remote/fallback mounts never reach unbounded hometrash stats.
pub(crate) fn renames_to_topdir(batch: &mut Batch, original: &Path) -> bool {
    let shown = destdir::spelled(original);
    if !matches!(
        lexical_topdir(&batch.mounts, &shown),
        Some((_, TopdirKind::Local))
    ) {
        return false;
    }
    !crate::backend::hometrash::renames_to_home(original)
        && topdir_root_for(batch, original, None, false).is_some()
}

pub(crate) fn rename_to_topdir(
    batch: &mut Batch,
    original: &Path,
    unsynced: &mut std::collections::BTreeSet<PathBuf>,
) -> Option<Result<Entry, String>> {
    rename_in(batch, original, unsynced, None, false)
}

// Replace renames into the topdir Trash on whole local disks as well as subvolumes, keeping plain Trash unchanged.
#[cfg(test)]
pub(crate) fn rename_to_replace_topdir(
    batch: &mut Batch,
    original: &Path,
    unsynced: &mut std::collections::BTreeSet<PathBuf>,
) -> Option<Result<Entry, String>> {
    rename_in(batch, original, unsynced, None, true)
}

pub(crate) fn rename_to_replace_topdir_batched(
    batch: &mut Batch,
    original: &Path,
    unsynced: &mut std::collections::BTreeSet<PathBuf>,
    pinned: Option<&mut crate::backend::homerestore::PinnedSyncSet>,
) -> Option<Result<Entry, String>> {
    rename_in(batch, original, unsynced, pinned, true)
}

pub(crate) fn rename_for_replace_batched(
    batch: &mut Batch,
    original: &Path,
    unsynced: &mut std::collections::BTreeSet<PathBuf>,
    mut pinned: Option<&mut crate::backend::homerestore::PinnedSyncSet>,
    cancel: &std::sync::atomic::AtomicBool,
) -> Option<Result<Entry, String>> {
    if let Some(mount) = batch.remote_trash_mount(original) {
        if let Some(set) = pinned.as_deref_mut() && destdir::is_held(original) {
            set.reserve_for(original.parent().unwrap_or(original), 3);
        }
        return remote_replace::rename(batch, original, mount, cancel);
    }
    rename_in(batch, original, unsynced, pinned, true)
}

fn rename_in(
    batch: &mut Batch,
    original: &Path,
    unsynced: &mut std::collections::BTreeSet<PathBuf>,
    mut pinned: Option<&mut crate::backend::homerestore::PinnedSyncSet>,
    whole_local: bool,
) -> Option<Result<Entry, String>> {
    if let Some(set) = pinned.as_deref_mut() && destdir::is_held(original) {
        set.reserve_for(original.parent().unwrap_or(original), 2);
    }
    let target = match destdir::resolve_held_existing(original) {
        Ok(target) => target,
        Err(_) => return Some(Err(crate::backend::collide::TRASH_REFUSED.to_string())),
    };
    let top = topdir_root_for(batch, original, Some(&target), whole_local)?;
    let name = original.file_name()?;
    let shown = destdir::spelled(original);
    let relative = shown.strip_prefix(&top).ok()?;
    let confirm = *batch
        .durable
        .entry(top.clone())
        .or_insert_with(|| crate::backend::durable::dest_is_durable(&top));
    for location in locations::at(&top, true) {
        let files = locations::fd_path(&location.files);
        let info = locations::fd_path(&location.info);
        let Ok((candidate, info_path)) = reserve(Some(&files), &info, relative, name, 1, confirm, &|| {}) else {
            continue;
        };
        if let Err(error) =
            crate::backend::renamecompat::rename_noreplace(target.path(), &files.join(&candidate))
        {
            let _ = std::fs::remove_file(&info_path);
            if error.kind() == std::io::ErrorKind::NotFound
                && target.path().symlink_metadata().is_err()
            {
                return Some(Err(crate::backend::collide::TRASH_REFUSED.to_string()));
            }
            continue;
        }
        let files = location.root.join("files");
        let info = location.root.join("info");
        let uri = records::uri(&files.join(&candidate));
        if let Some(dir) = target.into_pinned_dir() {
            match pinned {
                Some(set) => set.push(dir, original.parent().unwrap_or(original).to_path_buf()),
                None => { let _ = crate::backend::hometrash::sync_pinned_dir(&dir); }
            }
            unsynced.extend([files, info]);
        } else {
            unsynced.extend(
                [files, info]
                    .into_iter()
                    .chain(original.parent().map(Path::to_path_buf)),
            );
        }
        return Some(Ok(Entry {
            original: original.to_path_buf(),
            uri,
            before: Vec::new(),
            trashed_at: String::new(),
            folder: None,
        }));
    }
    None
}

// Undo shares the Trash view's checked claim and record validation, including relative and absolute Path records.
pub(crate) fn restore_from_topdir(entry: &Entry) -> Option<Result<(), String>> {
    if !entry.uri.starts_with(PREFIX) {
        return None;
    }
    if let Some(done) = sshfs_restore::restore_sshfs(entry) {
        return Some(done);
    }
    Some((|| {
        let record = resolve(&entry.uri)
            .ok_or_else(|| "the Trash entry could not be verified".to_string())?;
        if record.entry.original != destdir::spelled(&entry.original) {
            return Err("the Trash entry's original location changed".into());
        }
        let occupied = match destdir::resolve_held_existing(&entry.original) {
            Ok(target) => target.path().symlink_metadata().is_ok(),
            Err(destdir::WalkError::NotFound) => false,
            Err(destdir::WalkError::Symlink) => return Err(destdir::SYMLINK_REFUSED.into()),
            Err(destdir::WalkError::Io(e)) => return Err(crate::error::from_io("undo", "", &e).msg),
        };
        if occupied {
            return Err(crate::backend::homerestore::RESTORE_TAKEN.into());
        }
        #[cfg(not(test))]
        let recovery = crate::backend::trashdelete::recovery_root()?;
        #[cfg(test)]
        let recovery = {
            let batch = Batch::read();
            let top = lexical_topdir(&batch.mounts, &destdir::spelled(&entry.original))
                .map(|(m, _)| m.clone())
                .ok_or("test mount is missing")?;
            if !top.ancestors().any(crate::backend::testdir::removable) {
                return Err("test mount is not sandboxed".into());
            }
            top.join(".flea-test-recovery")
        };
        record
            .backing
            .restore(&entry.original, &recovery)
            .map_err(String::from)
    })())
}

#[cfg(test)]
mod integration_tests;
#[cfg(test)]
mod tests;

#[cfg(test)]
mod nfs_tests;
#[cfg(test)]
mod nfs_undo_tests;
#[cfg(test)]
mod whole_disk_replace_tests;
