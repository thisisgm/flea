// The directory's class for the thumbnail gate (network, phone, usb or local "") once per directory change.
use super::mountinfo::{MountEntry, MountRef, MountTable};
use std::cell::Cell;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

// statfs magics that catch a kernel network mount under an fstype name fstype_is_network does not know.
const NETWORK_MAGICS: [i64; 5] = [0x6969, 0xFF534D42, 0xFE534D42, 0x01021997, 0x00C36400];

// Sample input: 0xFE534D42 trues, 0xEF53 falses.
pub fn magic_is_network(magic: i64) -> bool {
    NETWORK_MAGICS.contains(&magic)
}

// Sample input: "fuse.sshfs" trues, "ext4" falses, "NFS4" trues.
// Kept for fsinforeq.rs; extclass itself calls netfs directly.
pub fn fstype_is_network(fstype: &str) -> bool {
    super::netfs::is_network_fstype(fstype)
}

pub use super::gvfsroot::{gvfs_class, gvfs_root};

// The classes ui/js/DirSizes.js isRemoteClass refuses a folder size on; unknown never reaches the backend, classify always answers.
// Sample input: "network" and "phone" true, "usb" and "" false.
pub fn refuses_folder_sizes(class: &str) -> bool {
    matches!(class, "network" | "phone")
}

// Paths the link walk issued readlink on, so a test pins that none lands inside a mount that can wedge.
#[cfg(test)]
thread_local! {
    static LINK_READS: std::cell::RefCell<Vec<PathBuf>> = const { std::cell::RefCell::new(Vec::new()) };
}

// The one syscall the walk makes, on a path whose mount is already known not to wedge.
fn read_link(path: &Path) -> std::io::Result<PathBuf> {
    #[cfg(test)]
    LINK_READS.with(|v| v.borrow_mut().push(path.to_path_buf()));
    std::fs::read_link(path)
}

// A complete local link walk proves existence without a followed stat on the original path.
pub(super) fn local_target_exists(path: &Path) -> Option<bool> {
    let table = super::iomount::mount_table().ok()?;
    let blocks = |at: &Path| {
        gvfs_class(at).is_some()
            || table.enclosing_raw(at).is_some_and(|mount| {
                // A procfs magic link's readlink text may not name its live target.
                mount.stops_link_walk() || mount.fstype() == "proc"
            })
    };
    if table.is_empty() || blocks(Path::new("/")) {
        return None;
    }
    let blocked = Cell::new(false);
    let mut missing = false;
    let resolved = flea::mount_table::resolve_existing_to_mount(
        path,
        |at, _| {
            let stop = blocks(at);
            blocked.set(stop);
            stop
        },
        |at| {
            read_link(at).inspect_err(|err| {
                missing = matches!(err.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory);
            })
        },
    );
    match resolved {
        Some(target) if !blocked.get() && !blocks(&target) => Some(true),
        None if missing => Some(false),
        _ => None,
    }
}

// The one link walk, stopping at the first prefix inside a mount that can wedge; sample input: a link into a cifs mount answers its edge plus the tail.
pub fn resolved_in(path: &Path, body: &str) -> PathBuf {
    if let Some(table) = super::iomount::cached_table_for(body) {
        return resolved_in_table(path, &table);
    }
    resolve_in(path, body, read_link).unwrap_or_else(|| path.to_path_buf())
}

pub(crate) fn resolved_in_table(path: &Path, table: &MountTable) -> PathBuf {
    if !path.is_absolute() || gvfs_class(path).is_some() || table.is_empty() {
        return path.to_path_buf();
    }
    flea::mount_table::resolve_existing_to_mount(
        path,
        |next, ahead| table.stops_link_walk(next, ahead),
        read_link,
    )
    .unwrap_or_else(|| path.to_path_buf())
}

fn resolve_in(
    path: &Path,
    body: &str,
    read_link: impl FnMut(&Path) -> std::io::Result<PathBuf>,
) -> Option<PathBuf> {
    if !path.is_absolute() || gvfs_class(path).is_some() {
        return Some(path.to_path_buf());
    }
    if !super::mountinfo::body_has_mounts(body) {
        return None;
    }
    flea::mount_table::resolve_existing_to_mount(
        path,
        |next, ahead| super::mountinfo::stops_in_body(next, ahead, body),
        read_link,
    )
}

// The paths the link walk read since the last reset.
#[cfg(test)]
pub(crate) fn test_link_reads() -> Vec<PathBuf> {
    LINK_READS.with(|v| v.borrow().clone())
}

#[cfg(test)]
pub(crate) fn test_reset_link_reads() {
    LINK_READS.with(|v| v.borrow_mut().clear());
}

// Sample sysfs target: "../../devices/pci0000:00/0000:00:14.0/usb2/2-1/host0/block/sdb/sdb1" trues.
pub fn link_is_usb(target: &str) -> bool {
    target.split('/').any(|seg| seg == "usb" || usb_bus(seg))
}

// A bus segment is "usb" plus its number, so a block device literally named "usbstick" never matches.
fn usb_bus(seg: &str) -> bool {
    seg.len() > 3
        && seg.starts_with("usb")
        && seg.as_bytes()[3..].iter().all(|b| b.is_ascii_digit())
}

// Sample: removable "1\n" trues with no link at all.
pub fn is_usb(link_target: Option<&str>, removable: Option<&str>) -> bool {
    if removable.is_some_and(|v| v.trim() == "1") {
        return true;
    }
    link_target.is_some_and(link_is_usb)
}

// Sample target: "../../devices/pci/host0/block/sdb/sdb1" answers Some("sdb").
fn disk_of_link(target: &str) -> Option<&str> {
    let parts: Vec<&str> = target.split('/').collect();
    let disk = parts
        .iter()
        .position(|seg| *seg == "block")
        .and_then(|at| parts.get(at + 1))?;
    if disk.is_empty() || *disk == "." || *disk == ".." {
        return None;
    }
    Some(disk)
}

// Sample: (None, Some(0xFF534D42), false) answers "network"; (Some("ext4"), Some(0xEF53), false) answers "".
pub fn classify_parts(
    path: &Path,
    fstype: Option<&str>,
    magic: Option<i64>,
    usb: bool,
) -> &'static str {
    if let Some(class) = gvfs_class(path) {
        return class;
    }
    if fstype.is_some_and(super::netfs::is_network_fstype) {
        return "network";
    }
    if magic.is_some_and(magic_is_network) {
        return "network";
    }
    if usb {
        return "usb";
    }
    ""
}

// One link walk, one cached mount table, one statfs and two sysfs reads at most, once per directory change.
pub fn classify(path: &Path) -> &'static str {
    if let Some(class) = gvfs_class(path) {
        return class;
    }
    let table = super::iomount::mount_table().unwrap_or_else(|_| MountTable::empty());
    early_class_in(path, &table)
        .unwrap_or_else(|| resolved_class_in(&resolved_in_table(path, &table), &table))
}

// Sample input: a symlink to "/media/nas" answers "network" under a body mounting it cifs.
pub fn classify_in(path: &Path, body: &str) -> &'static str {
    if let Some(table) = super::iomount::cached_table_for(body) {
        return early_class_in(path, &table)
            .unwrap_or_else(|| resolved_class_in(&resolved_in_table(path, &table), &table));
    }
    early_class(path, body).unwrap_or_else(|| resolved_class(&resolved_in(path, body), body))
}

// The class a path answers before its link walk: a gvfs path, or a raw path on a kernel network mount.
pub fn early_class(path: &Path, body: &str) -> Option<&'static str> {
    if let Some(table) = super::iomount::cached_table_for(body) {
        return early_class_in(path, &table);
    }
    if let Some(class) = gvfs_class(path) {
        return Some(class);
    }
    // The raw path's own mount first, so a kernel share whose server died costs no canonicalize.
    super::mountinfo::mount_entry_raw(&crate::backend::opsreq::destdir::spelled(path), body)
        .is_some_and(|e| super::netfs::is_network_fstype(&e.fstype))
        .then_some("network")
}

pub(crate) fn early_class_in(path: &Path, table: &MountTable) -> Option<&'static str> {
    if let Some(class) = gvfs_class(path) {
        return Some(class);
    }
    table
        .enclosing_raw(&crate::backend::opsreq::destdir::spelled(path))
        .is_some_and(MountRef::is_network)
        .then_some("network")
}

// The class of a path its link walk already resolved.
pub fn resolved_class(owned: &Path, body: &str) -> &'static str {
    if let Some(table) = super::iomount::cached_table_for(body) {
        return resolved_class_in(owned, &table);
    }
    if let Some(class) = gvfs_class(owned) {
        return class;
    }
    classify_entry(
        owned,
        super::mountinfo::mount_entry_raw(&crate::backend::opsreq::destdir::spelled(owned), body)
            .as_ref(),
    )
}

pub(crate) fn resolved_class_in(owned: &Path, table: &MountTable) -> &'static str {
    if let Some(class) = gvfs_class(owned) {
        return class;
    }
    let entry = table.enclosing_raw(&crate::backend::opsreq::destdir::spelled(owned));
    if entry.is_some_and(MountRef::is_network) {
        return "network";
    }
    let decided = classify_parts(
        owned,
        entry.map(MountRef::fstype),
        super::fsinfo::magic_of(owned),
        false,
    );
    if !decided.is_empty() {
        return decided;
    }
    if usb_for(entry.map(MountRef::majmin)) {
        return "usb";
    }
    ""
}

// The class from a mount entry the caller already read; a path or fstype that decides pays no statfs.
pub fn classify_entry(path: &Path, entry: Option<&MountEntry>) -> &'static str {
    if let Some(class) = gvfs_class(path) {
        return class;
    }
    if entry.is_some_and(|e| super::netfs::is_network_fstype(&e.fstype)) {
        return "network";
    }
    classify_entry_with_magic(path, entry, super::fsinfo::magic_of(path))
}

// Sample input: (Some("cifs"), None) answers "network" with no statfs of its own.
pub fn classify_entry_with_magic(
    path: &Path,
    entry: Option<&MountEntry>,
    magic: Option<i64>,
) -> &'static str {
    let decided = classify_parts(path, entry.map(|e| e.fstype.as_str()), magic, false);
    if !decided.is_empty() {
        return decided;
    }
    if usb_for(entry.map(|e| e.majmin.as_str())) {
        return "usb";
    }
    ""
}

// A mount that names no block device answers false without touching sysfs.
fn usb_for(majmin: Option<&str>) -> bool {
    let majmin = match majmin {
        Some(m) if !m.is_empty() && m.bytes().all(|b| b.is_ascii_digit() || b == b':') => m,
        _ => return false,
    };
    let target = std::fs::read_link(Path::new("/sys/dev/block").join(majmin))
        .map(|p| p.to_string_lossy().into_owned())
        .ok();
    let removable = target.as_deref().and_then(disk_of_link).and_then(|disk| {
        std::fs::read_to_string(Path::new("/sys/block").join(disk).join("removable")).ok()
    });
    is_usb(target.as_deref(), removable.as_deref())
}

// The wider removable-disk read durable copies take; it never changes the class this file answers.
#[path = "removable.rs"]
pub mod removable;

#[path = "extclass_watch.rs"]
pub(super) mod watch;
pub(super) use watch::watch_class;

#[cfg(test)]
#[path = "extclass_tests.rs"]
mod tests;
