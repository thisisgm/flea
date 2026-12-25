use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TopdirKind {
    None,
    Local,
    WholeLocal,
    Remote,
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

// Writable whole local disks with real modes serve Replace moves and direct restores only; GIO lists no Trash on its system-internal paths or on cluster kinds, so those are left out.
fn is_whole_local_topdir(entry: &flea::mount_table::Mount<'_>, line: &str) -> bool {
    entry.root == Path::new("/")
        && entry.source.starts_with("/dev/")
        && entry.kind != "autofs"
        && !crate::backend::netfs::inotify_blind(entry.kind)
        && modes_for_mount(entry.kind, "")
        && !is_system_mount(&entry.point)
        && !line_is_read_only(line)
}

// Active trash moves and direct URI restores also serve writable whole local disks and whole-mount sshfs or kernel NFS mounts; passive discovery still skips them.
pub(crate) fn topdir_mounts_in(body: &str) -> Vec<(PathBuf, PathBuf, TopdirKind)> {
    body.lines()
        .filter_map(|line| {
            let entry = flea::mount_table::entries(line).next()?;
            let kind = if is_local_topdir(&entry) {
                TopdirKind::Local
            } else if is_whole_local_topdir(&entry, line) {
                TopdirKind::WholeLocal
            } else if matches!(entry.kind, "fuse.sshfs" | "nfs" | "nfs4")
                && entry.root == Path::new("/")
                && !line_is_read_only(line)
            {
                TopdirKind::Remote
            } else {
                TopdirKind::None
            };
            Some((entry.point, entry.root, kind))
        })
        .collect()
}

// Whether utab or fstab gives this mount x-gvfs-notrash, which the kernel's table never carries; GIO then neither trashes nor lists there.
// Sample: utab `ID=56 SRC=/dev/sdb1 TARGET=/mnt/My\040Disk ROOT=/ OPTS=x-gvfs-notrash`, fstab `/dev/sdb1 /mnt/My\040Disk ext4 rw,x-gvfs-notrash 0 2`.
pub(crate) fn opts_out_of_trash(mount: &Path, utab: &str, fstab: &str) -> bool {
    let names = |target: Option<&str>, options: Option<&str>| {
        target.is_some_and(|field| unescape_path(field) == mount)
            && options.is_some_and(|field| field.contains("x-gvfs-notrash"))
    };
    utab.lines().any(|line| {
        let field = |key| {
            line.split_ascii_whitespace()
                .find_map(|part| part.strip_prefix(key))
        };
        names(field("TARGET="), field("OPTS="))
    }) || fstab
        .lines()
        .filter(|line| !line.trim_start().starts_with('#'))
        .any(|line| {
            let mut fields = line.split_ascii_whitespace().skip(1);
            names(fields.next(), fields.nth(1))
        })
}

// A missing table names no options; one that cannot be read answers None, so the caller cannot rule an opt-out out.
pub(crate) fn read_options(table: &Path) -> Option<String> {
    match std::fs::read_to_string(table) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some(String::new()),
        body => body.ok(),
    }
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

#[cfg(test)]
#[path = "topdir_tests.rs"]
mod tests;
