// The /proc/self/mountinfo parser: the filesystem type of the mount that owns a path, from a body the caller has read.
use crate::mount_fields::{parse_line, unescape};
use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};

// Sample: `2 1 0:9 / /home/pi/My\040Drive rw - fuse.rclone remote: rw`; longest enclosing mount wins after octal unescaping.
pub(crate) fn mount_type_in(path: &Path, body: &str) -> Option<String> {
    mount_entry_in(path, body).map(|entry| entry.fstype)
}

// FAT and NTFS report fixed modes; CIFS and SMB3 keep per-file modes with POSIX, Unix, ACL or SID mode options.
pub(crate) fn modes_are_real(path: &Path, body: &str) -> bool {
    #[cfg(test)]
    LEXICAL_LOOKUPS.with(|lookups| lookups.set(lookups.get() + 1));
    if let Some(real) = super::gvfsroot::gvfs_modes_are_real(path) {
        return real;
    }
    mount_type_in(path, body).is_none_or(|fstype| {
        modes_for_mount(&fstype, &mount_options_in(path, body).unwrap_or_default())
    })
}

// Sample input: dev 0x811 finds a "8:17 ... - cifs ... rw,posix" entry and answers Some(true), with no path syscall.
pub(crate) fn modes_are_real_for_dev(dev: u64, body: &str) -> Option<bool> {
    #[cfg(test)]
    DEV_LOOKUPS.with(|lookups| lookups.set(lookups.get() + 1));
    if dev == 0 {
        return None;
    }
    let want = dev_majmin(dev);
    body.lines().find_map(|line| {
        let (_, fstype, majmin, _) = parse_line(line)?;
        (majmin == want).then(|| modes_for_mount(&fstype, &super_options(line)))
    })
}

// Sample input: cifs with "rw,cifsacl" or "rw,modefromsid" keeps modes, while "rw,cifsacl=0,modefromsid=0" does not.
fn modes_for_mount(fstype: &str, options: &str) -> bool {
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
    let want = dev_majmin(dev);
    body.lines()
        .filter_map(parse_line)
        .find(|(_, _, majmin, _)| *majmin == want)
        .map(|(_, fstype, _, _)| fstype)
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
fn is_system_mount(mount: &Path) -> bool {
    let p = mount.to_string_lossy();
    let under = |dir: &str| {
        p == dir
            || p.strip_prefix(dir)
                .is_some_and(|rest| rest.starts_with('/'))
    };
    p == "/"
        || p.contains("/.")
        || under("/dev")
        || under("/proc")
        || under("/sys")
        || SYSTEM_MOUNTS.contains(&&*p)
}

// Sample: against `1 0 0:29 /@ / rw - btrfs /dev/mapper/root rw` an entry on 0:29 answers true, as a mount of its device sits on "/".
pub(crate) fn on_system_volume(entry: &MountEntry, body: &str) -> bool {
    body.lines()
        .filter_map(parse_line)
        .any(|(mount, _, majmin, _)| majmin == entry.majmin && is_system_mount(&mount))
}

// The mount that owns a path: its mount point, its filesystem type, its device numbers and its source.
pub(crate) struct MountEntry {
    pub mount: PathBuf,
    pub fstype: String,
    pub majmin: String,
    pub source: String,
}

// Sample: the line above answers mount "/home/pi/My Drive", fstype "fuse.rclone" and majmin "0:9".
pub(crate) fn mount_entry_in(path: &Path, body: &str) -> Option<MountEntry> {
    let path = &*crate::backend::opsreq::destdir::spelled(path);
    let mut best: Option<(usize, MountEntry)> = None;
    for (mount, fstype, majmin, source) in body.lines().filter_map(parse_line) {
        if !path.starts_with(&mount) {
            continue;
        }
        let depth = mount.components().count();
        if best.as_ref().map(|(old, _)| depth >= *old).unwrap_or(true) {
            best = Some((
                depth,
                MountEntry {
                    mount,
                    fstype,
                    majmin,
                    source,
                },
            ));
        }
    }
    best.map(|(_, entry)| entry)
}

// Every mount point with whether its filesystem can wedge a syscall, a later line winning a point mounted twice as mount_entry_in does.
pub(crate) fn wedge_points_in(body: &str) -> std::collections::HashMap<PathBuf, bool> {
    body.lines()
        .filter_map(parse_line)
        .map(|(mount, fstype, _, _)| (mount, super::netfs::can_wedge(&fstype)))
        .collect()
}

// The super options of the deepest mount owning path, so a caller can read windows_names off ntfs3.
pub(crate) fn mount_options_in(path: &Path, body: &str) -> Option<String> {
    let path = &*crate::backend::opsreq::destdir::spelled(path);
    let mut best: Option<(usize, String)> = None;
    for line in body.lines() {
        let Some((mount, _, _, _)) = parse_line(line) else {
            continue;
        };
        if !path.starts_with(&mount) {
            continue;
        }
        let depth = mount.components().count();
        if best.as_ref().map(|(old, _)| depth >= *old).unwrap_or(true) {
            best = Some((depth, super_options(line)));
        }
    }
    best.map(|(_, opts)| opts)
}

// The raw mount options (field 5) of the deepest mount owning path, for the run card's noexec rule: "2 1 0:9 / /mnt/stick rw,noexec - vfat /dev/sdb1 rw" answers "rw,noexec".
pub(crate) fn raw_mount_options_in(path: &Path, body: &str) -> Option<String> {
    let mut best: Option<(usize, String)> = None;
    for line in body.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if !fields.contains(&"-") {
            continue;
        }
        if fields.len() < 6 {
            continue;
        }
        let mount = PathBuf::from(OsString::from_vec(unescape(fields[4])));
        if !path.starts_with(&mount) {
            continue;
        }
        let depth = mount.components().count();
        if best.as_ref().map(|(old, _)| depth >= *old).unwrap_or(true) {
            best = Some((depth, fields[5].to_string()));
        }
    }
    best.map(|(_, options)| options)
}

mod topdir;
pub(crate) use topdir::{deepest, mount_roots_in, mounts_in};

// Sample line as above: the fields after the source are the filesystem's super options.
fn super_options(line: &str) -> String {
    let fields: Vec<&str> = line.split_whitespace().collect();
    let Some(split) = fields.iter().position(|field| *field == "-") else {
        return String::new();
    };
    fields
        .iter()
        .skip(split + 3)
        .copied()
        .collect::<Vec<_>>()
        .join(" ")
}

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
    std::fs::read_to_string("/proc/self/mountinfo").unwrap_or_default()
}

// Thread-local, so parallel suites never see each other's reads; tests reset it with test_reset.
#[cfg(test)]
thread_local! {
    static READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static DEV_LOOKUPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub(crate) static LEXICAL_LOOKUPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

// Counted reads since the last reset, so a session walk asserts at most one over a known walk.
#[cfg(test)]
pub(crate) fn test_reset() {
    READS.with(|reads| reads.set(0));
    DEV_LOOKUPS.with(|lookups| lookups.set(0));
    LEXICAL_LOOKUPS.with(|lookups| lookups.set(0));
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

// Device lookups on this thread, so a window proves it decides each distinct device only once.
#[cfg(test)]
pub(crate) fn test_device_lookups() -> usize {
    DEV_LOOKUPS.with(|lookups| lookups.get())
}

#[cfg(test)]
#[path = "mountinfo_tests.rs"]
mod tests;
