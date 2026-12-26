use super::*;
use crate::backend::mountinfo::read_options;

fn kind_of(point: &str, fstype: &str) -> TopdirKind {
    let body = format!("29 22 259:1 / {point} rw,relatime - {fstype} /dev/sdb1 rw\n");
    topdir_mounts_in(&body)[0].2
}

// GLib's system_mount_paths (gio/gunixmounts-private.h) plus its /var, /run, /dev, /proc, /sys and .gvfs rules.
#[test]
fn a_whole_disk_on_a_path_gio_calls_system_internal_is_not_served() {
    for point in [
        "/",
        "/bin",
        "/boot",
        "/compat/linux/proc",
        "/compat/linux/sys",
        "/dev",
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
        "/proc",
        "/rescue",
        "/root",
        "/sbin",
        "/srv",
        "/sys",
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
        "/run",
        "/dev/x",
        "/proc/x",
        "/sys/x",
        "/home/u/.gvfs",
    ] {
        assert_eq!(kind_of(point, "ext4"), TopdirKind::None, "{point}");
    }
    for point in [
        "/mnt/data",
        "/data",
        "/run/media/u/X",
        "/media/u/X",
        "/srv/files",
        "/opt/games",
        "/home/u/Data",
        "/mnt/My\\040Disk",
    ] {
        assert_eq!(kind_of(point, "ext4"), TopdirKind::WholeLocal, "{point}");
    }
}

#[test]
fn a_whole_disk_without_real_modes_or_shared_by_a_cluster_is_not_served() {
    for fstype in [
        "vfat", "exfat", "msdos", "ntfs", "ntfs3", "fuseblk", "gfs2", "ocfs2",
    ] {
        assert_eq!(
            kind_of("/run/media/u/X", fstype),
            TopdirKind::None,
            "{fstype}"
        );
    }
    for fstype in ["ext4", "xfs", "btrfs", "f2fs"] {
        assert_eq!(
            kind_of("/run/media/u/X", fstype),
            TopdirKind::WholeLocal,
            "{fstype}"
        );
    }
}

#[test]
fn x_gvfs_notrash_is_read_from_utab_and_fstab_for_that_mount_only() {
    let disk = Path::new("/mnt/My Disk");
    let utab = "ID=56 SRC=/dev/sdb1 TARGET=/mnt/My\\040Disk ROOT=/ OPTS=uhelper=x,x-gvfs-notrash\n";
    let fstab = "# disks\nUUID=1 /mnt/My\\040Disk/ ext4 rw,x-gvfs-notrash 0 2\n";
    assert!(opts_out_of_trash(disk, utab, ""));
    assert!(opts_out_of_trash(disk, "", fstab));
    for other in ["/mnt", "/mnt/My", "/mnt/My Disk/in", "/data"] {
        assert!(!opts_out_of_trash(Path::new(other), utab, fstab), "{other}");
    }
    let plain = [
        ("", ""),
        (
            "SRC=/dev/sdb1 TARGET=/mnt/My\\040Disk ROOT=/ OPTS=x-gvfs-trash\n",
            "",
        ),
        ("SRC=/dev/sdb1 TARGET=/mnt/My\\040Disk ROOT=/\n", "short\n"),
        ("", "#UUID=1 /mnt/My\\040Disk ext4 x-gvfs-notrash 0 2\n"),
        ("", "UUID=1 /mnt/My\\040Disk ext4 defaults 0 2\n"),
    ];
    for (utab, fstab) in plain {
        assert!(!opts_out_of_trash(disk, utab, fstab), "{utab}{fstab}");
    }
}

#[test]
fn a_missing_options_table_is_empty_and_an_unreadable_one_is_unknown() {
    let d = crate::backend::testdir::TestDir::new("mount-options");
    let table = d.file("utab", "TARGET=/data OPTS=x-gvfs-notrash\n");
    assert!(read_options(&table).is_some_and(|body| body.contains("TARGET=/data")));
    assert_eq!(read_options(&d.join("absent")), Some(String::new()));
    assert_eq!(read_options(d.path()), None);
}
