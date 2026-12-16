use super::*;

// Every mount point and its filesystem type, in file order, read once for a caller that asks about many paths.
pub(crate) fn mounts_in(body: &str) -> Vec<(PathBuf, String)> {
    flea::mount_table::entries(body)
        .map(|entry| (entry.point, entry.kind.to_string()))
        .collect()
}

// Each mount's point, its root within the filesystem, and whether a topdir Trash serves it: a block-backed subvolume or bind mount, so a probe never opens a network, FUSE or autofs mount.
// Sample: `28 22 259:1 /@data /mnt/data rw - btrfs /dev/nvme0n1p1 rw` yields ("/mnt/data", "/@data", true); `40 22 0:50 / /net rw - nfs4 srv:/x rw` and `50 22 0:60 /sub /mnt/win rw - fuseblk /dev/sda1 rw` are not served.
pub(crate) fn mount_roots_in(body: &str) -> Vec<(PathBuf, PathBuf, bool)> {
    flea::mount_table::entries(body)
        .map(|entry| {
            let served = entry.root != Path::new("/")
                && entry.source.starts_with("/dev/")
                && !entry.kind.starts_with("fuse");
            (entry.point, entry.root, served)
        })
        .collect()
}

// The deepest mount holding path, the later line winning a tie as the kernel's own stacking order does.
pub(crate) fn deepest<'a>(
    path: &Path,
    mounts: &'a [(PathBuf, PathBuf, bool)],
) -> Option<&'a (PathBuf, PathBuf, bool)> {
    let mut best: Option<(usize, &(PathBuf, PathBuf, bool))> = None;
    for entry in mounts.iter().filter(|entry| path.starts_with(&entry.0)) {
        let depth = entry.0.components().count();
        if best.map(|(old, _)| depth >= old).unwrap_or(true) {
            best = Some((depth, entry));
        }
    }
    best.map(|(_, entry)| entry)
}
