use super::*;

fn on_system(path: &str, body: &str) -> bool {
    mount_entry_in(Path::new(path), body).is_some_and(|entry| on_system_volume(&entry, body))
}

#[test]
fn deepest_mount_identifies_rclone_and_decodes_its_path() {
    let info = "1 0 8:1 / / rw - ext4 /dev/a rw\n\
                2 1 0:9 / /home/pi/My\\040Drive rw - fuse.rclone remote: rw\n\
                3 2 0:10 / /home/pi/My\\040Drive/nested rw - tmpfs tmpfs rw\n";
    assert_eq!(
        mount_type_in(Path::new("/home/pi/My Drive/file"), info).as_deref(),
        Some("fuse.rclone")
    );
    assert_eq!(
        mount_type_in(Path::new("/home/pi/My Drive/nested/file"), info).as_deref(),
        Some("tmpfs")
    );
    assert_eq!(
        mount_type_in(Path::new("/elsewhere"), info).as_deref(),
        Some("ext4")
    );
}

#[test]
fn a_device_lookup_names_the_fstype_for_the_slow_pass_gate() {
    let info = "1 0 8:1 / / rw - ext4 /dev/a rw\n\
                30 1 8:17 / /media/stick rw - vfat /dev/sdb1 rw\n\
                31 1 0:45 / /media/nas rw - nfs nas:/share rw\n\
                32 1 0:46 / /media/cloud rw - fuse.rclone remote: rw\n";
    // Sample dev numbers: makedev(8,17) is 0x811, makedev(0,45) is 45.
    assert_eq!(fstype_for_dev(0x811, info).as_deref(), Some("vfat"));
    assert_eq!(fstype_for_dev(45, info).as_deref(), Some("nfs"));
    assert_eq!(fstype_for_dev(46, info).as_deref(), Some("fuse.rclone"));
    assert_eq!(fstype_for_dev(0x812, info), None);
}

#[test]
fn the_system_mountpoints_are_the_set_the_rail_hides() {
    let script = include_str!("../../ui/js/Devices.js");
    let list = script
        .split("var exact = [")
        .nth(1)
        .and_then(|rest| rest.split(']').next())
        .expect("isSystemPath keeps its exact list");
    let named: Vec<&str> = list.split('"').skip(1).step_by(2).collect();
    assert_eq!(
        named, SYSTEM_MOUNTS,
        "ui/js/Devices.js and this list name the same mountpoints"
    );
    let rules = script
        .split("function isSystemPath(p) {")
        .nth(1)
        .and_then(|body| body.split("var exact").next())
        .expect("isSystemPath keeps its rules above its list");
    let literals: Vec<&str> = rules.split('"').skip(1).step_by(2).collect();
    assert_eq!(
        literals,
        ["/", "/.", "/dev", "/proc", "/sys", "/dev/", "/proc/", "/sys/"],
        "isSystemPath's other rules are the ones is_system_mount mirrors"
    );
    for path in [
        "/",
        "/home",
        "/boot",
        "/var",
        "/dev",
        "/dev/shm",
        "/proc/1",
        "/sys/fs",
        "/home/gm/.mnt/x",
    ] {
        assert!(
            is_system_mount(Path::new(path)),
            "{path} is a system mountpoint"
        );
    }
    for path in [
        "/mnt/data",
        "/home/gm/Data",
        "/home/gm/gdrive",
        "/run/media/gm/stick",
        "/devices",
        "/boot/efi",
    ] {
        assert!(!is_system_mount(Path::new(path)), "{path} is not");
    }
}

#[test]
fn a_volume_is_the_system_volume_when_a_mount_of_its_device_sits_on_a_system_path() {
    // Sample: sdb1 (8:17) is mounted twice.
    let info = "1 0 8:1 / / rw - ext4 /dev/sda1 rw\n\
                30 1 8:17 / /mnt/data rw - ext4 /dev/sdb1 rw\n\
                31 1 8:17 /sub /home/gm/Data rw - ext4 /dev/sdb1 rw\n\
                32 1 0:50 / /home/gm/gdrive rw - fuse.rclone remote: rw\n";
    assert!(
        on_system("/etc", info),
        "the device holding / is the system volume"
    );
    assert!(
        !on_system("/mnt/data/x", info),
        "a data volume mounted twice, on no system path"
    );
    assert!(
        !on_system("/home/gm/gdrive/x", info),
        "a FUSE mount under home is no system volume"
    );
    assert!(
        !on_system(
            "/elsewhere",
            "30 1 8:17 / /mnt/data rw - ext4 /dev/sdb1 rw\n"
        ),
        "a path no mount owns is no claim"
    );
    assert!(
        on_system(
            "/mnt/data/x",
            &format!("{info}33 1 8:17 / /srv rw - ext4 /dev/sdb1 rw\n")
        ),
        "any one mount of the device on a system path decides"
    );
}

#[test]
fn every_btrfs_subvolume_of_the_root_filesystem_is_on_the_system_volume() {
    // Sample from a btrfs root: stat gives / 0:31 and /home/flea-sandbox 0:73, while every line of that one filesystem names 0:29.
    let info = "1 0 0:29 /@ / rw - btrfs /dev/mapper/root rw\n\
                2 1 0:29 /@home /home rw - btrfs /dev/mapper/root rw\n\
                3 1 0:29 /@log /var/log rw - btrfs /dev/mapper/root rw\n\
                4 2 0:29 /@home/flea-sandbox /home/flea-sandbox rw - btrfs /dev/mapper/root rw\n\
                5 1 0:52 / /mnt/backup rw - btrfs /dev/sdc1 rw\n";
    assert!(on_system("/etc", info), "the root subvolume");
    assert!(
        on_system("/home/flea-sandbox/cap-sysrefusal/listing", info),
        "a subvolume mounted under home shares the filesystem's number with /"
    );
    assert!(
        !on_system("/mnt/backup/photos", info),
        "a second btrfs filesystem has its own number and is judged alone"
    );
}

#[test]
fn malformed_mountinfo_is_ignored() {
    assert_eq!(mount_type_in(Path::new("/home/pi"), "junk\n"), None);
}

#[test]
fn the_entry_names_the_fstype_the_device_and_the_source() {
    let info = "1 0 8:1 / / rw - ext4 /dev/a rw\n\
                30 1 8:17 / /media/stick rw - vfat /dev/sdb1 rw\n";
    let entry = mount_entry_in(Path::new("/media/stick/photo.jpg"), info)
        .expect("the stick owns its files");
    assert_eq!(entry.fstype, "vfat");
    assert_eq!(entry.majmin, "8:17");
    assert_eq!(
        entry.source, "/dev/sdb1",
        "the source rides the entry for the batch gate"
    );
    let root = mount_entry_in(Path::new("/elsewhere"), info).expect("the root owns the rest");
    assert_eq!(
        (root.fstype.as_str(), root.majmin.as_str()),
        ("ext4", "8:1")
    );
    assert!(mount_entry_in(Path::new("/home/pi"), "junk\n").is_none());
}

// The kernel escapes only \040, \011, \012 and \134, but this is a parser at a trust boundary.
#[test]
fn an_octal_escape_above_255_is_refused_rather_than_overflowing() {
    assert_eq!(unescape("\\040"), b" ".to_vec());
    assert_eq!(unescape("\\134"), b"\\".to_vec());
    assert_eq!(unescape("\\400"), b"\\400".to_vec());
    assert_eq!(unescape("\\777"), b"\\777".to_vec());
}

#[test]
fn the_deepest_mount_names_its_options_for_the_noexec_rule() {
    let info = "1 0 8:1 / / rw - ext4 /dev/a rw\n\
                30 1 8:17 / /media/stick rw,noexec - vfat /dev/sdb1 rw\n";
    assert_eq!(
        raw_mount_options_in(Path::new("/media/stick/photo.jpg"), info).as_deref(),
        Some("rw,noexec")
    );
    assert_eq!(
        raw_mount_options_in(Path::new("/elsewhere"), info).as_deref(),
        Some("rw")
    );
    assert_eq!(raw_mount_options_in(Path::new("/home/pi"), "junk\n"), None);
}

#[test]
fn modes_are_real_only_where_a_file_keeps_its_own_mode() {
    for fstype in ["ext4", "btrfs", "xfs", "tmpfs"] {
        let body = format!("1 0 8:1 / / rw - {fstype} /dev/a rw\n");
        assert!(
            modes_are_real(Path::new("/file"), &body),
            "{fstype} stores POSIX modes"
        );
    }
    for fstype in [
        "vfat", "exfat", "msdos", "fat", "fat12", "fat16", "fat32", "ntfs", "ntfs3", "fuseblk",
        "cifs", "smb3", "smbfs",
    ] {
        let body = format!("1 0 8:1 / / rw - {fstype} /dev/a rw\n");
        assert!(
            !modes_are_real(Path::new("/file"), &body),
            "{fstype} reports a mount default for every file, not the file's own mode"
        );
    }
    assert!(
        modes_are_real(Path::new("/file"), "junk\n"),
        "an unknown mount preserves the reported mode"
    );
}

#[test]
fn smb_modes_use_only_the_owning_mounts_super_options() {
    for fstype in ["cifs", "smb3"] {
        let body = format!(
            "1 0 0:30 / / rw - {fstype} //server/root rw,posix\n\
                            2 1 0:31 / /share rw,posix,unix - {fstype} //server/share rw\n\
                            3 2 0:32 / /share/unix rw - {fstype} //server/unix rw,unix\n"
        );
        assert!(modes_are_real(Path::new("/file"), &body));
        assert!(
            !modes_are_real(Path::new("/share/file"), &body),
            "raw or parent options cannot enable real modes"
        );
        assert!(modes_are_real(Path::new("/share/unix/file"), &body));
        let stacked = format!("{body}4 1 0:33 / /share/unix rw - {fstype} //server/fixed rw\n");
        assert!(
            !modes_are_real(Path::new("/share/unix/file"), &stacked),
            "the later mount wins the same depth"
        );
    }
}
