// The copy primitives every transfer is built from: streaming, symlink-preserving, and refusing to overwrite.
use super::copystage::Folder;
use super::unheld::Kind;
use crate::error::{from_io, FleaError};
use crate::oflags::{O_DIRECTORY, O_NOFOLLOW};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(test)]
pub(super) use super::copyread::test_take_buffers;
#[cfg(test)]
use super::copyread::CHUNK;
pub use movement::move_any;
pub(crate) use movement::{finish_published_move, movable, move_cross_device_checked, remove_moved, take_back_copy, Unmoved, Unremoved};
#[cfg(test)]
pub(crate) use movement::finish_move;
pub(crate) use movement::force_exdev;
#[cfg(test)]
pub(crate) use movement::{move_cross_device, test_before_remove, test_force_exdev};
use regular::{copy_file_with, report_landed, TreeFile};
#[cfg(test)]
pub use space::test_set_precheck;
pub(crate) use space::Learned;
use space::VFAT_MAGIC;
#[cfg(test)]
use space::{refuse_for_size, FOUR_GIB};
pub(crate) use stream::CONFIRM_BYTES;
#[cfg(test)]
pub(crate) use stream::FIRST_CONFIRM_BYTES;
#[cfg(test)]
pub(crate) use stream::{test_cancel_after_write, test_fail_write, test_force_stream};

// What a copy reports as it runs; a directory has no total without a sweep, so it reports 0 and renders indeterminate.
pub struct Progress<'a> {
    pub cancel: &'a AtomicBool,
    pub on_bytes: &'a mut dyn FnMut(u64, u64),
    // Some once the copy is inside a directory tree, holding the bytes its earlier files already copied, so a tree reports one running count and no total: the size of a tree is not known without a sweep.
    pub tree: Option<u64>,
    // A tree, an in-place file or an unremovable sibling a failure left, journaled so undo removes it.
    pub partial: Option<PathBuf>,
    // Where a tree copy records every path it creates; a finished copy drops it unread.
    pub manifest: Option<super::copymanifest::Writer>,
    // Some while the destination needs its bytes confirmed: transfer, duplicate and redo each make one for theirs.
    pub durability: Option<&'a mut super::durable::Durability>,
    // True when the copy is a move's first half, so the sentence naming what a drive refused says moved.
    pub for_move: bool,
    // How many items a folder copy made, its root among them. An item gone from the copy leaves no newer time behind.
    pub copied_entries: usize,
}

pub fn cancelled(p: &Progress) -> bool {
    p.cancel.load(Ordering::Relaxed)
}

impl Progress<'_> {
    pub(crate) fn unverified_remnant(&self) -> bool {
        self.durability.as_ref().is_some_and(|d| d.unverified_remnant)
    }

    fn note_unverified_remnant(&mut self) {
        if let Some(durability) = self.durability.as_mut() {
            durability.unverified_remnant = true;
        }
    }
}

// The one durable call every copy path makes: a no-op unless the destination needs confirming.
fn touch(p: &mut Progress, dir: &Path) {
    if let Some(durability) = p.durability.as_mut() {
        durability.touch(dir);
    }
}

// A path the filesystem is asked about, beside the path an error names. Inside a tree the first is a
// held descriptor's own /proc entry, which is the one parent a rename cannot reach.
#[derive(Clone, Copy)]
pub struct At<'a> {
    pub at: &'a Path,
    pub named: &'a Path,
}

fn here(path: &Path) -> At<'_> {
    At {
        at: path,
        named: path,
    }
}

#[cfg(test)]
fn copy_file_at(
    src: At,
    dst: At,
    total: u64,
    p: &mut Progress,
    inside: bool,
) -> Result<(), FleaError> {
    copy_alone(src, dst, total, p, inside)
}

// Test entry point for an exclusive regular-file copy.
#[cfg(test)]
pub fn copy_file(src: &Path, dst: &Path, total: u64, p: &mut Progress) -> Result<(), FleaError> {
    copy_file_at(here(src), here(dst), total, p, false)
}

#[cfg(test)]
thread_local! {
    static STUCK_FOLDER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

// The next failed staged folder on this thread stays, as one whose removal the drive refuses would.
#[cfg(test)]
pub(crate) fn test_stuck_folder() {
    STUCK_FOLDER.with(|v| v.set(true));
}

fn copy_err(path: &Path, msg: &str) -> FleaError {
    FleaError {
        where_: "copy".to_string(),
        path: path.to_string_lossy().to_string(),
        msg: msg.to_string(),
    }
}

// The permission bits a copy carries: the source's own, minus anything the umask withholds, and never
// setuid, setgid or the sticky bit, which belong to the file somebody installed and not to its copy.
pub fn keep_mode(mode: u32) -> u32 {
    mode & 0o777 & !umask()
}

// A source filesystem with no real modes lends none, so a copy takes the umask default instead of publishing exec bits.
fn mode_for_source(magic: Option<i64>, mode: u32, is_dir: bool) -> u32 {
    const EXFAT: i64 = 0x2011BAB0;
    const NTFS: i64 = 0x5346544E;
    const NTFS3: i64 = 0x7366746e;
    match magic {
        Some(VFAT_MAGIC) | Some(EXFAT) | Some(NTFS) | Some(NTFS3) => {
            if is_dir {
                0o777 & !umask()
            } else {
                0o666 & !umask()
            }
        }
        _ => keep_mode(mode),
    }
}

// One mtime set for the mtime a copy carries, best effort, so a refusing filesystem keeps today's time rather than failing; false when it answered EACCES.
fn keep_mtime(w: &std::fs::File, src_meta: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    use std::time::{Duration, UNIX_EPOCH};
    let time = if src_meta.mtime() >= 0 {
        UNIX_EPOCH.checked_add(Duration::new(
            src_meta.mtime() as u64,
            src_meta.mtime_nsec() as u32,
        ))
    } else {
        UNIX_EPOCH.checked_sub(Duration::new(src_meta.mtime().unsigned_abs(), 0))
    };
    let Some(time) = time else { return true };
    #[cfg(test)]
    super::durable::test_log("mtime-dest");
    #[cfg(test)]
    if REFUSE_TIMES.with(|v| v.get()) {
        return false;
    }
    !w.set_modified(time)
        .is_err_and(|e| e.raw_os_error() == Some(libc::EACCES))
}

#[cfg(test)]
thread_local! {
    // Every time set on this thread answers EACCES, as a desktop SMB mount does.
    pub(crate) static REFUSE_TIMES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

// Sample input, one line of /proc/self/status: "Umask:	0022". Read once, because a copy asks per file
// and per directory and this process cannot change its own umask while one runs.
fn umask() -> u32 {
    static READ: std::sync::LazyLock<u32> = std::sync::LazyLock::new(|| {
        let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
        for line in status.lines() {
            if let Some(value) = line.strip_prefix("Umask:")
                && let Ok(bits) = u32::from_str_radix(value.trim(), 8)
            {
                return bits & 0o777;
            }
        }
        0o022
    });
    *READ
}

// A failure after creation left a partial that the journal can identify.
fn left_partial(p: &mut Progress, dst: &Path, e: FleaError) -> FleaError {
    p.partial = Some(dst.to_path_buf());
    e
}

// A staged folder that failed goes whole, so its name never holds part of a tree; one that will not go is journaled.
fn drop_folder(p: &mut Progress, dst: At, folder: &Folder, into: &std::fs::File, e: FleaError) -> FleaError {
    let leaf = folder
        .at()
        .file_name()
        .map(|leaf| dst.named.with_file_name(leaf));
    #[cfg(test)]
    let removed = if STUCK_FOLDER.with(|v| v.replace(false)) {
        Err(())
    } else {
        remove_tree(folder.at())
    };
    #[cfg(not(test))]
    let removed = remove_tree(folder.at());
    p.partial = removed.err().and(leaf);
    if let Some(partial) = &p.partial {
        if let Some(writer) = p.manifest.as_mut()
            && writer.root() == dst.named
        {
            writer.relocate(partial);
        }
        // The held staged root, rather than the last child copied, owns this remainder.
        remember_root(p, into);
    }
    if let Some(durability) = p.durability.as_mut() {
        if removed.is_ok() {
            // The staged tree also contained any unfinished child publishes.
            durability.unverified_remnant = false;
        }
        durability.forget_tree(dst.named);
    }
    e
}

// A symlink is copied as a symlink and never followed, matching cp -a and every file manager in the parity audit.
fn copy_symlink_at(src: At, dst: At, p: &mut Progress) -> Result<(), FleaError> {
    let target = std::fs::read_link(src.at)
        .map_err(|e| from_io("copy", &src.named.to_string_lossy(), &e))?;
    super::unheld::fault(dst.named, Kind::Link)
        .and_then(|()| std::os::unix::fs::symlink(&target, dst.at))
        .map_err(|e| {
            super::unheld::refused(Kind::Link, &e, dst, p.tree.is_some().then_some(src.at))
        })?;
    super::tags::copy_tags(src.at, dst.at);
    remember_named(p, dst.at);
    if let Some(writer) = p.manifest.as_mut() {
        writer.record_stat(dst.at, dst.named);
    }
    if let Some(parent) = dst.named.parent() {
        touch(p, parent);
    }
    Ok(())
}

// Copies any node or tree to a destination that must be free.
pub fn copy_any(src: &Path, dst: &Path, p: &mut Progress) -> Result<(), FleaError> {
    copy_seen(src, dst, p, None)
}

// The same for a source the caller just saw to be a regular file of this length; its open checks that again.
pub(crate) fn copy_seen(
    src: &Path,
    dst: &Path,
    p: &mut Progress,
    file: Option<u64>,
) -> Result<(), FleaError> {
    if let Some(durability) = p.durability.as_mut() {
        durability.unverified_remnant = false;
        durability.landed = None;
    }
    p.copied_entries = 0;
    // A move whose source its folder will not give up fails before the first byte, with the source whole.
    if p.for_move {
        movable(src)?;
        stamps::begin();
    }
    super::unheld::begin(p.durability.as_ref().is_some_and(|d| d.rename_fat));
    let copied = match file {
        Some(len) => copy_alone(here(src), here(dst), len, p, false),
        None => copy_at(here(src), here(dst), p, false),
    };
    if let Err(e) = copied {
        // An item that ends on its own error counts none of its refusals, so none of them reaches the done line.
        super::unheld::take();
        stamps::take();
        return Err(super::unheld::plain(e));
    }
    // A tree that landed without what the drive refused is a partial copy: journaled as one, and named.
    match super::unheld::summary(dst, p.for_move) {
        Some(e) => {
            stamps::take();
            p.partial = Some(dst.to_path_buf());
            Err(e)
        }
        None => Ok(()),
    }
}

fn take_learned(p: &mut Progress) -> Learned {
    p.durability
        .as_mut()
        .map(|d| std::mem::take(&mut d.learned))
        .unwrap_or_default()
}

fn keep_learned(p: &mut Progress, learned: Learned) {
    if let Some(durability) = p.durability.as_mut() {
        durability.learned = learned;
    }
}

// A file outside a folder copy; inside a merge its folder can be another mount than the request's own.
fn copy_alone(
    src: At,
    dst: At,
    total: u64,
    p: &mut Progress,
    inside: bool,
) -> Result<(), FleaError> {
    let mut learned = take_learned(p);
    let file = TreeFile {
        buffer: &mut Vec::new(),
        source: learned.source,
        dest_dev: learned.dest_dev.filter(|_| p.tree.is_none()),
        learned: &mut learned,
    };
    let copied = copy_file_with(src, dst, total, p, inside, file);
    keep_learned(p, learned);
    copied
}

fn copy_at(src: At, dst: At, p: &mut Progress, inside: bool) -> Result<(), FleaError> {
    let meta = src
        .at
        .symlink_metadata()
        .map_err(|e| from_io("copy", &src.named.to_string_lossy(), &e))?;
    // A file is noted from its own open instead, so what is noted is what was read.
    if !meta.is_file() {
        stamps::note(src.named, &meta);
    }
    if meta.file_type().is_symlink() {
        return copy_symlink_at(src, dst, p);
    }
    if meta.is_dir() {
        return tree::copy_dir_at(src, dst, p, inside);
    }
    if meta.is_file() {
        return copy_alone(src, dst, meta.len(), p, inside);
    }
    // A fifo, a socket and a device node are the rest, and none of them has contents copy_file could
    // stream: the fifo's open waits, the socket's fails, and the device's would never end.
    crate::backend::copynode::copy_node(&meta, src.at, dst, p.tree.is_some().then_some(src.at))?;
    remember_named(p, dst.at);
    if let Some(writer) = p.manifest.as_mut() {
        writer.record_stat(dst.at, dst.named);
    }
    if let Some(parent) = dst.named.parent() {
        touch(p, parent);
    }
    Ok(())
}

pub(super) fn remember_landed(p: &mut Progress, meta: &std::fs::Metadata) {
    if (p.for_move || p.tree.is_none())
        && let Some(durability) = p.durability.as_mut()
    {
        durability.landed = Some(super::undo::ItemIdentity::record(meta));
    }
}

// A tree that stopped partway has a root older than its last file, by a clock tick or more, and a rollback refuses whatever
// is newer than the root. The root takes a fresh change time only when the copy's own records account for every item in the
// tree. Without whole records, or once cancelled, nothing vouches for the tree and the root keeps its time.
fn mark_newest(p: &mut Progress, at: &Path, into: &std::fs::File) {
    let cancel = p.cancel;
    if p.manifest.as_mut().is_some_and(|writer| writer.holds_only(at, cancel))
        && let Ok(meta) = into.metadata()
    {
        let _ = std::fs::set_permissions(held_path(into), meta.permissions());
    }
}

// Whether the folder holds other than `entries` items, itself among them, or one changed after this look at one item. A
// cancelled look is an error.
fn changed_below(root: &Path, mark: &super::undo::ItemIdentity, entries: usize, cancel: Option<&AtomicBool>) -> std::io::Result<bool> {
    let mut found = 0;
    let walked = deep::walk(root, &mut |path, _, there| {
        found += 1;
        if cancel.is_some_and(|cancel| cancel.load(Ordering::Relaxed)) {
            return Err(std::io::ErrorKind::Interrupted.into());
        }
        let newer = path != root && super::undo::ItemIdentity::record(there).changed_after(mark);
        if newer || found > entries { Err(deep::changed_since()) } else { Ok(()) }
    });
    match walked {
        Err(e) if deep::is_changed(&e) => Ok(true),
        walked => walked.map(|()| found != entries),
    }
}

fn remember_root(p: &mut Progress, into: &std::fs::File) {
    if let Some(durability) = p.durability.as_mut() {
        durability.landed = into.metadata().ok().as_ref().map(crate::backend::undo::ItemIdentity::record);
    }
}

fn remember_named(p: &mut Progress, at: &Path) {
    if (p.for_move || p.tree.is_none()) && p.durability.is_some()
        && let Ok(meta) = at.symlink_metadata()
    {
        remember_landed(p, &meta);
    }
}

// A 0500 copy refuses removal, so a folder this run made takes the owner's bits where its mode refuses; see deeptree.rs.
pub(super) fn remove_tree(at: &Path) -> Result<(), ()> {
    deep::remove_deep(at, true).map_err(|_| ())
}

// The path that reaches a held directory through this process's own descriptor table, so no rename of
// the name it was opened under can put anything else behind it. Linux only, the one platform this ships on.
pub(super) fn held_path(dir: &std::fs::File) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", dir.as_raw_fd()))
}

// O_DIRECTORY refuses anything that is not a directory and O_NOFOLLOW refuses a symlink swapped in at
// the name itself, so the descriptor is the directory this copy stat'd or the open fails.
pub(super) fn open_dir(path: &Path) -> std::io::Result<std::fs::File> {
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(O_DIRECTORY | O_NOFOLLOW)
        .open(path)
}

fn cancel_err(path: &Path) -> FleaError {
    FleaError {
        where_: "copy".to_string(),
        path: path.to_string_lossy().to_string(),
        msg: "cancelled".to_string(),
    }
}

#[path = "copykernel.rs"]
mod kernel;
#[path = "copymove.rs"]
mod movement;
pub(crate) use movement::verify_copied_tree;
#[path = "copyregular.rs"]
mod regular;
#[path = "copyroot.rs"]
mod root;
#[cfg(test)]
pub(crate) use root::test_after_publish;
#[path = "copyspace.rs"]
mod space;
#[path = "copystream.rs"]
mod stream;

#[path = "deeptree.rs"]
pub(crate) mod deep;
#[path = "landed.rs"]
pub(crate) mod landed;
#[path = "movestamp.rs"]
pub(crate) mod stamps;
#[path = "movesync.rs"]
pub(crate) mod sync;
#[path = "gvfsgio.rs"]
mod gio;
pub(super) use gio::die_with_parent;
#[path = "gvfscopy.rs"]
mod gvfs;
#[path = "mtpcopy.rs"]
mod mtp;
#[path = "copytree.rs"]
mod tree;
#[cfg(test)]
pub(crate) use tree::test_before_folder_open;

#[cfg(test)]
#[path = "copydeep_tests.rs"]
mod deep_tests;
#[cfg(test)]
#[path = "landed_tests.rs"]
mod landed_tests;
#[cfg(test)]
#[path = "copymove_tests.rs"]
mod move_tests;
#[cfg(test)]
#[path = "copyfile_read_tests.rs"]
mod read_tests;
#[cfg(test)]
#[path = "copyfile_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "copywire_tests.rs"]
mod wire_tests;
