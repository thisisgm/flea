use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TopdirKind {
    None,
    Local,
    Sshfs,
}

// Every mount point and its filesystem type, in file order, read once for a caller that asks about many paths.
pub(crate) fn mounts_in(body: &str) -> Vec<(PathBuf, String)> {
    #[cfg(test)]
    super::table::count_parse();
    flea::mount_table::entries(body)
        .map(|entry| (entry.point, entry.kind.to_string()))
        .collect()
}

// Each mount's point, its root within the filesystem, and whether a topdir Trash serves it: a block-backed subvolume or bind mount, so a probe never opens a network, FUSE or autofs mount.
// Sample: `28 22 259:1 /@data /mnt/data rw - btrfs /dev/nvme0n1p1 rw` yields ("/mnt/data", "/@data", true); `40 22 0:50 / /net rw - nfs4 srv:/x rw` and `50 22 0:60 /sub /mnt/win rw - fuseblk /dev/sda1 rw` are not served.
pub(crate) fn mount_roots_in(body: &str) -> Vec<(PathBuf, PathBuf, bool)> {
    flea::mount_table::entries(body)
        .map(|entry| {
            let served = is_local_topdir(&entry);
            (entry.point, entry.root, served)
        })
        .collect()
}

fn is_local_topdir(entry: &flea::mount_table::Mount<'_>) -> bool {
    entry.root != Path::new("/")
        && entry.source.starts_with("/dev/")
        && !entry.kind.starts_with("fuse")
}

// Active trash moves and direct URI restores also serve writable whole-mount fuse.sshfs mounts; passive discovery still skips them.
pub(crate) fn topdir_mounts_in(body: &str) -> Vec<(PathBuf, PathBuf, TopdirKind)> {
    body.lines()
        .filter_map(|line| {
            let entry = flea::mount_table::entries(line).next()?;
            let kind = if is_local_topdir(&entry) {
                TopdirKind::Local
            } else if entry.kind == "fuse.sshfs"
                && entry.root == Path::new("/")
                && !line_is_read_only(line)
            {
                TopdirKind::Sshfs
            } else {
                TopdirKind::None
            };
            Some((entry.point, entry.root, kind))
        })
        .collect()
}

fn line_is_read_only(line: &str) -> bool {
    let Some((mount, fs)) = line.split_once(" - ") else {
        return false;
    };
    let mount_opts = mount.split_ascii_whitespace().nth(5).unwrap_or("");
    let super_opts = fs.split_ascii_whitespace().nth(2).unwrap_or("");
    mount_opts.split(',').any(|opt| opt == "ro")
        || super_opts.split(',').any(|opt| opt == "ro")
}

// The deepest mount holding path, the later line winning a tie as the kernel's own stacking order does.
#[cfg(test)]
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

pub(crate) fn deepest_topdir<'a>(
    path: &Path,
    mounts: &'a [(PathBuf, PathBuf, TopdirKind)],
) -> Option<&'a (PathBuf, PathBuf, TopdirKind)> {
    let mut best: Option<(usize, &(PathBuf, PathBuf, TopdirKind))> = None;
    for entry in mounts.iter().filter(|entry| path.starts_with(&entry.0)) {
        let depth = entry.0.components().count();
        if best.map(|(old, _)| depth >= old).unwrap_or(true) {
            best = Some((depth, entry));
        }
    }
    best.map(|(_, entry)| entry)
}
