// The /proc/self/mountinfo parser: the filesystem type of the mount that owns a path, from a body the caller has read.
#[cfg(test)]
use crate::mount_fields::unescape;
use crate::mount_fields::{parse_borrowed, unescape_path};
use std::path::{Path, PathBuf};

mod resolve;
mod table;
pub(crate) use resolve::{body_has_mounts, has_trailing_follow, is_read_only_nofollow_in, stops_in_body, ByParent};
#[cfg(test)]
pub(crate) use resolve::{test_link_reads, test_reset_link_reads};
pub(crate) use table::{fold_name, MountRef, MountTable};
#[cfg(test)]
pub(crate) use table::take_rows_visited;

// Sample: `2 1 0:9 / /home/pi/My\040Drive rw - fuse.rclone remote: rw`; longest enclosing mount wins after octal unescaping.
pub(crate) fn mount_type_in(path: &Path, body: &str) -> Option<String> {
    if let Some(table) = super::iomount::cached_table_for(body) {
        return table.enclosing_spelled(path).map(|e| e.fstype().to_string());
    }
    mount_entry_in(path, body).map(|entry| entry.fstype)
}

// FAT and NTFS report fixed modes; CIFS and SMB3 keep per-file modes with POSIX, Unix, ACL or SID mode options.
pub(crate) fn modes_are_real(path: &Path, body: &str) -> bool {
    if let Some(table) = super::iomount::cached_table_for(body) {
        return modes_are_real_in(path, &table);
    }
    #[cfg(test)]
    LEXICAL_LOOKUPS.with(|lookups| lookups.set(lookups.get() + 1));
    if let Some(real) = super::gvfsroot::gvfs_modes_are_real(path) {
        return real;
    }
    let resolved = resolve_in(path, body);
    if let Some(real) = super::gvfsroot::gvfs_modes_are_real(&resolved) {
        return real;
    }
    let path = resolved.as_ref();
    let mut best: Option<(usize, &str, &str)> = None;
    for raw in body.lines().filter_map(parse_borrowed) {
        let mount = unescape_path(raw.mount_escaped);
        if !path.starts_with(mount.as_ref()) {
            continue;
        }
        let depth = mount.components().count();
        if best.as_ref().is_none_or(|(old, _, _)| depth >= *old) {
            best = Some((depth, raw.fstype, raw.super_options));
        }
    }
    best.is_none_or(|(_, fstype, options)| modes_for_mount(fstype, options))
}

pub(crate) fn modes_are_real_in(path: &Path, table: &MountTable) -> bool {
    #[cfg(test)]
    LEXICAL_LOOKUPS.with(|lookups| lookups.set(lookups.get() + 1));
    if let Some(real) = super::gvfsroot::gvfs_modes_are_real(path) {
        return real;
    }
    let resolved = table.resolve_path(path);
    if let Some(real) = super::gvfsroot::gvfs_modes_are_real(&resolved) {
        return real;
    }
    table
        .enclosing_raw(&resolved)
        .is_none_or(MountRef::modes_real)
}

// Sample input: dev 0x811 finds a "8:17 ... - cifs ... rw,posix" entry and answers Some(true), with no path syscall.
pub(crate) fn modes_are_real_for_dev(dev: u64, body: &str) -> Option<bool> {
    if let Some(table) = super::iomount::cached_table_for(body) {
        return modes_are_real_for_dev_in(dev, &table);
    }
    #[cfg(test)]
    DEV_LOOKUPS.with(|lookups| lookups.set(lookups.get() + 1));
    if dev == 0 {
        return None;
    }
    let want = dev_majmin(dev);
    body.lines().find_map(|line| {
        let raw = parse_borrowed(line)?;
        (raw.majmin == want).then(|| modes_for_mount(raw.fstype, raw.super_options))
    })
}

pub(crate) fn modes_are_real_for_dev_in(dev: u64, table: &MountTable) -> Option<bool> {
    #[cfg(test)]
    DEV_LOOKUPS.with(|lookups| lookups.set(lookups.get() + 1));
    table.by_dev(dev).map(MountRef::modes_real)
}

// Block-backed fuseblk keeps inode numbers on NTFS and exFAT.
pub(crate) fn is_fuse_fstype(fstype: &str) -> bool {
    fstype == "fuse" || fstype.starts_with("fuse.")
}

// Sample input: cifs with "rw,cifsacl" or "rw,modefromsid" keeps modes, while "rw,cifsacl=0,modefromsid=0" does not.
pub(super) fn modes_for_mount(fstype: &str, options: &str) -> bool {
    match fstype {
        "cifs" | "smb3" => options
            .split(',')
            .any(|option| matches!(option, "posix" | "unix" | "cifsacl" | "modefromsid")),
        // One proxy device serves every gvfs backend, so it cannot vouch for execute bits; gvfs-spelled paths decide by backend first.
        "fuse.gvfsd-fuse" => false,
        "vfat" | "exfat" | "msdos" | "fat" | "fat12" | "fat16" | "fat32" | "ntfs" | "ntfs3"
        | "fuseblk" | "smbfs" => false,
        _ => true,
    }
}

// Sample dev: makedev(8,17) is 0x811 and answers "8:17"; the glibc major/minor packing, see sys/sysmacros.h.
pub(crate) fn dev_majmin(dev: u64) -> String {
    let major = ((dev >> 8) & 0xfff) | ((dev >> 32) & 0xffff_f000);
    let minor = (dev & 0xff) | ((dev >> 12) & 0xffff_ff00);
    format!("{major}:{minor}")
}

// Sample input: dev 0x811 against a line carrying "8:17 ... - vfat ..." answers Some("vfat").
pub(crate) fn fstype_for_dev(dev: u64, body: &str) -> Option<String> {
    if let Some(table) = super::iomount::cached_table_for(body) {
        return table.by_dev(dev).map(|e| e.fstype().to_string());
    }
    let want = dev_majmin(dev);
    body.lines()
        .filter_map(parse_borrowed)
        .find(|raw| raw.majmin == want)
        .map(|raw| raw.fstype.to_string())
}

// The mountpoints ui/js/Devices.js isSystemPath names exactly; a test reads that script's list, so the two cannot drift.
const SYSTEM_MOUNTS: &[&str] = &[
    "/bin",
    "/boot",
    "/compat/linux/proc",
    "/compat/linux/sys",
    "/etc",
    "/home",
    "/lib",
    "/lib64",
    "/libexec",
    "/live/cow",
    "/live/image",
    "/media",
    "/mnt",
    "/net",
    "/opt",
    "/rescue",
    "/root",
    "/run",
    "/sbin",
    "/srv",
    "/tmp",
    "/usr",
    "/usr/X11R6",
    "/usr/local",
    "/usr/obj",
    "/usr/ports",
    "/usr/src",
    "/usr/xobj",
    "/var",
    "/var/crash",
    "/var/local",
    "/var/log",
    "/var/log/audit",
    "/var/mail",
    "/var/run",
    "/var/tmp",
];

// Sample: "/" and "/home" answer true, "/home/gm/Data" and "/mnt/data" false; ui/js/Devices.js isSystemPath, rule for rule.
pub(super) fn is_system_mount(mount: &Path) -> bool {
    let p = mount.to_string_lossy();
    p.contains("/.") || is_system_path(&p)
}

// GIO's own rule for a mount whose Trash it neither fills nor lists: the system paths, but not every hidden folder, so sshfs on ~/.mnt/nas still counts.
pub(crate) fn gio_skips_trash_of(mount: &Path) -> bool {
    mount.ends_with(".gvfs") || mount.to_str().is_some_and(is_system_path)
}

fn is_system_path(p: &str) -> bool {
    let under = |dir: &str| {
        p == dir
            || p.strip_prefix(dir)
                .is_some_and(|rest| rest.starts_with('/'))
    };
    p == "/"
        || under("/dev")
        || under("/proc")
        || under("/sys")
        || SYSTEM_MOUNTS.contains(&p)
}

// Sample: against `1 0 0:29 /@ / rw - btrfs /dev/mapper/root rw` an entry on 0:29 answers true, as a mount of its device sits on "/".
pub(crate) fn on_system_volume(entry: &MountEntry, body: &str) -> bool {
    if let Some(table) = super::iomount::cached_table_for(body) {
        return table.on_system_volume(&entry.majmin);
    }
    body.lines().filter_map(parse_borrowed).any(|raw| {
        raw.majmin == entry.majmin && is_system_mount(unescape_path(raw.mount_escaped).as_ref())
    })
}

// The mount that owns a path: its mount point, its filesystem type, its device numbers and its source.
pub(crate) struct MountEntry {
    pub mount: PathBuf,
    pub fstype: String,
    pub majmin: String,
    pub source: String,
}

pub(crate) fn mount_entry_raw(path: &Path, body: &str) -> Option<MountEntry> {
    resolve::enclosing_raw_in_body(path, body).map(|(_, raw)| MountEntry {
        mount: unescape_path(raw.mount_escaped).into_owned(),
        fstype: raw.fstype.to_string(),
        majmin: raw.majmin.to_string(),
        source: raw.source.to_string(),
    })
}

pub(crate) fn resolve_in<'a>(path: &'a Path, body: &str) -> std::borrow::Cow<'a, Path> {
    if let Some(table) = super::iomount::cached_table_for(body) {
        return table.resolve_path(path);
    }
    if !body_has_mounts(body) {
        return std::borrow::Cow::Borrowed(path);
    }
    resolve::resolve_spelled(path, |next, ahead| stops_in_body(next, ahead, body))
}

pub(crate) fn resolve_nofollow_in<'a>(path: &'a Path, body: &str) -> std::borrow::Cow<'a, Path> {
    if let Some(table) = super::iomount::cached_table_for(body) {
        return table.resolve_nofollow(path);
    }
    if !body_has_mounts(body) {
        return std::borrow::Cow::Borrowed(path);
    }
    resolve::resolve_nofollow_spelled(path, |next, ahead| stops_in_body(next, ahead, body))
}

pub(crate) fn resolve_in_mounts<'a>(
    path: &'a Path,
    mounts: &[(PathBuf, String)],
) -> std::borrow::Cow<'a, Path> {
    if mounts.is_empty() {
        return std::borrow::Cow::Borrowed(path);
    }
    resolve::resolve_spelled(path, |next, ahead| resolve::stops_in_mounts(next, ahead, mounts))
}

// Sample: the line above answers mount "/home/pi/My Drive", fstype "fuse.rclone" and majmin "0:9".
pub(crate) fn mount_entry_in(path: &Path, body: &str) -> Option<MountEntry> {
    if let Some(table) = super::iomount::cached_table_for(body) {
        return table.enclosing_spelled(path).map(MountRef::to_entry);
    }
    let resolved = resolve_in(path, body);
    mount_entry_raw(&resolved, body)
}

// Every mount point with whether its filesystem can wedge a syscall, a later line winning a point mounted twice as mount_entry_in does.
pub(crate) fn wedge_points_in(body: &str) -> std::collections::HashMap<PathBuf, bool> {
    body.lines()
        .filter_map(parse_borrowed)
        .map(|raw| {
            (
                unescape_path(raw.mount_escaped).into_owned(),
                super::netfs::can_wedge(raw.fstype),
            )
        })
        .collect()
}

// The super options of the deepest mount owning path, so a caller can read windows_names off ntfs3.
pub(crate) fn mount_options_in(path: &Path, body: &str) -> Option<String> {
    if let Some(table) = super::iomount::cached_table_for(body) {
        return table
            .enclosing_spelled(path)
            .map(|e| e.super_options().to_string());
    }
    let resolved = resolve_in(path, body);
    let path = resolved.as_ref();
    let mut best: Option<(usize, &str)> = None;
    for raw in body.lines().filter_map(parse_borrowed) {
        let mount = unescape_path(raw.mount_escaped);
        if !path.starts_with(mount.as_ref()) {
            continue;
        }
        let depth = mount.components().count();
        if best.as_ref().is_none_or(|(old, _)| depth >= *old) {
            best = Some((depth, raw.super_options));
        }
    }
    best.map(|(_, opts)| opts.to_string())
}

// The raw mount options (field 5) of the deepest mount owning path, for the run card's noexec rule: "2 1 0:9 / /mnt/stick rw,noexec - vfat /dev/sdb1 rw" answers "rw,noexec".
pub(crate) fn raw_mount_options_in(path: &Path, body: &str) -> Option<String> {
    if let Some(table) = super::iomount::cached_table_for(body) {
        return table
            .enclosing_spelled(path)
            .filter(|e| !e.raw_options().is_empty())
            .map(|e| e.raw_options().to_string());
    }
    let resolved = resolve_in(path, body);
    let path = resolved.as_ref();
    let mut best: Option<(usize, &str)> = None;
    for raw in body.lines().filter_map(parse_borrowed) {
        if raw.raw_options.is_empty() {
            continue;
        }
        let mount = unescape_path(raw.mount_escaped);
        if !path.starts_with(mount.as_ref()) {
            continue;
        }
        let depth = mount.components().count();
        if best.as_ref().is_none_or(|(old, _)| depth >= *old) {
            best = Some((depth, raw.raw_options));
        }
    }
    best.map(|(_, options)| options.to_string())
}

mod topdir;
#[cfg(test)]
pub(crate) use topdir::deepest;
pub(crate) use topdir::{
    deepest_topdir, mount_roots_in, mounts_in, opts_out_of_trash, read_options, topdir_mounts_in,
    TopdirKind,
};

// The deepest mount holding path, the later line winning a tie as the kernel's own stacking order does.
pub(crate) fn enclosing<'a>(
    path: &Path,
    mounts: &'a [(PathBuf, String)],
) -> Option<&'a (PathBuf, String)> {
    let mut best: Option<(usize, &(PathBuf, String))> = None;
    for mount in mounts {
        if !path.starts_with(&mount.0) {
            continue;
        }
        let depth = mount.0.components().count();
        if best.map(|(old, _)| depth >= old).unwrap_or(true) {
            best = Some((depth, mount));
        }
    }
    best.map(|(_, mount)| mount)
}

// One counted read of the mount table, so a walk pays one read and passes the body down.
pub(crate) fn read_body() -> String {
    #[cfg(test)]
    count_read();
    flea::mount_table::read().unwrap_or_default()
}

// Thread-local, so parallel suites never see each other's reads; tests reset it with test_reset.
#[cfg(test)]
thread_local! {
    static READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub(crate) static DEV_LOOKUPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub(crate) static LEXICAL_LOOKUPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

// Counted reads since the last reset, so a session walk asserts at most one over a known walk.
#[cfg(test)]
pub(crate) fn test_reset() {
    READS.with(|reads| reads.set(0));
    DEV_LOOKUPS.with(|lookups| lookups.set(0));
    LEXICAL_LOOKUPS.with(|lookups| lookups.set(0));
    table::reset_parses();
}

#[cfg(test)]
pub(crate) fn count_read() {
    READS.with(|reads| reads.set(reads.get() + 1));
}

// The counted reads since the last reset.
#[cfg(test)]
pub(crate) fn test_reads() -> usize {
    READS.with(|reads| reads.get())
}

// The counted mountinfo parses since the last reset.
#[cfg(test)]
pub(crate) fn test_parses() -> usize { table::test_parses() }

// Device lookups on this thread, so a window proves it decides each distinct device only once.
#[cfg(test)]
pub(crate) fn test_device_lookups() -> usize {
    DEV_LOOKUPS.with(|lookups| lookups.get())
}

#[cfg(test)]
#[path = "mountinfo_tests.rs"]
mod tests;
