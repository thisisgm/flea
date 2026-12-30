// Empty hidden folders of dead copies are reclaimed before the next transfer.
use super::copystage::{boot, PREFIX};
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

// Kernel network filesystems another machine may be writing the same folder through: nfs, cifs, smb2, 9p, ceph.
const SHARED: [i64; 5] = [0x6969, 0xFF534D42, 0xFE534D42, 0x01021997, 0x00C36400];
const ESRCH: i32 = 3;

unsafe extern "C" {
    fn geteuid() -> u32;
}

// Sample input: ".flea-part-3f2a9c1e-48211-7" gives ("3f2a9c1e", 48211); ".flea-part-notes.txt" gives None.
fn parse(leaf: &str) -> Option<(&str, i32)> {
    let mut parts = leaf.strip_prefix(PREFIX)?.split('-');
    let (boot, pid, seq) = (parts.next()?, parts.next()?, parts.next()?);
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let hex = boot.len() == 8 && boot.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    if parts.next().is_some() || !hex || !digits(pid) || !digits(seq) {
        return None;
    }
    Some((boot, pid.parse().ok()?))
}

// A sibling from another boot may still be in use by someone else on a share.
fn stale(boot_of: &str, pid: i32, shared: bool) -> bool {
    if boot_of != boot() {
        return !shared;
    }
    if pid <= 1 || pid as u32 == std::process::id() {
        return false;
    }
    matches!(crate::procsignal::signal_process(pid, 0), Err(e) if e.raw_os_error() == Some(ESRCH))
}

// A dead writer left no evidence for any file at the name, so only empty directories are eligible.
pub(crate) fn sweep(dir: &Path, cancel: &AtomicBool) -> usize {
    if super::gvfsroot::gvfs_class(dir).is_some() {
        return 0;
    }
    let magic = crate::backend::fsinfo::magic_of(dir);
    if !super::copystage::stages(magic) {
        return 0;
    }
    let shared = magic.is_some_and(|m| SHARED.contains(&m));
    let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
    let me = unsafe { geteuid() };
    let mut removed = 0;
    for entry in entries.flatten() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let name = entry.file_name();
        let Some((boot_of, pid)) = name.to_str().and_then(parse) else { continue };
        let path = entry.path();
        let Ok(meta) = path.symlink_metadata() else { continue };
        if !meta.is_dir() || meta.uid() != me || !stale(boot_of, pid, shared) {
            continue;
        }
        removed += usize::from(std::fs::remove_dir(&path).is_ok());
    }
    removed
}

// The same shape under a boot that is not this one.
#[cfg(test)]
pub(crate) fn test_foreign_leaf(pid: u32, seq: u64) -> String {
    let other = if boot() == "deadbeef" { "beefdead" } else { "deadbeef" };
    format!("{PREFIX}{other}-{pid}-{seq}")
}

#[cfg(test)]
pub(crate) fn test_stale_foreign(shared: bool) -> bool {
    let other = if boot() == "deadbeef" { "beefdead" } else { "deadbeef" };
    stale(other, 4242, shared)
}
