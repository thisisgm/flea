//! Power-off queues, multiboot siblings, and fsroots selection tests split from devices_b_tests.
use super::super::devices::{mount_timer_start, parse_devices};
use super::super::devices_tests::{LIVE, UNMOUNTED};
use super::super::eject::blockers;
use super::super::mounts::holding;
use super::super::power::{drives_holding, power_off_queue, sys_base, written_sectors, Queued};
use super::super::Kind;
use super::{field_list, menu_ids, rail_queue, rail_volumes, CRYPT, MANY, MAPPED, MULTIBOOT, VOLS};

#[test]
fn unmounted_stick_is_still_a_row() {
    let u = parse_devices(UNMOUNTED, false);
    assert_eq!(u.len(), 1, "an unmounted stick is still a row");
    assert!(!u[0].mounted, "an unmounted volume reads as unmounted");
    assert_eq!(u[0].path, "", "an unmounted volume has no path to open yet");
    assert_eq!(
        u[0].device, "/dev/sda1",
        "an unmounted volume still carries the device node its mount needs"
    );
    assert_eq!(
        u[0].size,
        Some(124656812032),
        "an unmounted volume keeps its capacity separate from its label"
    );
}

#[test]
fn blockers_name_what_still_holds_the_drive() {
    assert_eq!(
        blockers(LIVE, "/dev/sda1").join(","),
        "",
        "a row still mounted itself names no blocker, a re-press is the next step"
    );
    assert_eq!(
        blockers(MANY, "/dev/sda2").join(","),
        "first",
        "an unmounted row names the mounted sibling by its label"
    );
    assert_eq!(
        blockers(CRYPT, "/dev/sda1").join(","),
        "vault",
        "an unmounted partition names its mounted crypt child"
    );
    let gone = r#"{"blockdevices":[{"name":"nvme0n1","path":"/dev/nvme0n1","label":null,"mountpoints":[null],"rm":false,"size":256060514304,"type":"disk","model":"KBG40ZNS256G"}]}"#;
    assert_eq!(
        blockers(gone, "/dev/sda1").join(","),
        "",
        "a vanished device names nothing"
    );
    assert_eq!(
        blockers("not json", "/dev/sda1").join(","),
        "",
        "garbage names nothing"
    );
}

#[test]
fn mount_wait_starts_only_when_gio_exits_zero() {
    assert!(mount_timer_start(0), "an exited gio starts the wait");
    assert!(!mount_timer_start(1), "a refused gio never starts it");
    assert!(!mount_timer_start(137), "a killed gio never starts it");
}

#[test]
fn power_off_queues_every_mounted_node_on_the_disk() {
    let queue = power_off_queue(VOLS, "/dev/sda", &[]);
    assert_eq!(
        queue.iter().map(|q| q.device.as_str()).collect::<Vec<_>>(),
        vec!["/dev/sda1", "/dev/sda2"],
        "both mounted volumes on the disk queue, the hidden ESP too"
    );
    assert_eq!(
        queue[1].path, "/run/media/u/DATA",
        "a queued leg carries its mountpoint from the listing"
    );
    assert_eq!(
        power_off_queue(VOLS, "/dev/sdb", &[])
            .iter()
            .map(|q| q.device.as_str())
            .collect::<Vec<_>>(),
        vec!["/dev/sdb"],
        "the other disk queues only its own"
    );
    assert_eq!(
        power_off_queue("", "/dev/sda", &[]).len(),
        0,
        "no listing queues nothing"
    );
}

#[test]
fn drives_holding_names_every_drive_under_a_volume() {
    let crypt = r#"{"blockdevices":[{"name":"sdb","path":"/dev/sdb","children":[{"name":"sdb2","path":"/dev/sdb2","children":[{"name":"luks-x","path":"/dev/mapper/luks-x","type":"crypt"}]}]},{"name":"sdc","path":"/dev/sdc"}]}"#;
    assert_eq!(
        drives_holding(crypt, "/dev/mapper/luks-x"),
        vec!["/dev/sdb"],
        "an open crypt names the drive under its container"
    );
    assert_eq!(
        drives_holding(crypt, "/dev/sdc"),
        vec!["/dev/sdc"],
        "a whole disk names itself"
    );
    let spanned = r#"{"blockdevices":[{"name":"sdb","path":"/dev/sdb","children":[{"name":"md0","path":"/dev/md0"}]},{"name":"sdc","path":"/dev/sdc","children":[{"name":"md0","path":"/dev/md0"}]}]}"#;
    assert_eq!(
        drives_holding(spanned, "/dev/md0"),
        vec!["/dev/sdb", "/dev/sdc"],
        "an array lsblk repeats under each member names both drives"
    );
    assert!(
        drives_holding("not json", "/dev/sdb1").is_empty(),
        "an unparsable listing names no drive"
    );
}

#[test]
fn power_off_falls_back_to_rail_volumes_when_the_listing_fails() {
    let rails = rail_volumes();
    assert_eq!(
        power_off_queue("not json", "/dev/sda", &rails),
        rail_queue(),
        "an unparsable listing falls back to mounted rail volumes on this disk"
    );
    assert_eq!(
        power_off_queue(&VOLS[..VOLS.len() - 1], "/dev/sda", &rails),
        rail_queue(),
        "a truncated listing keeps the same rail fallback"
    );
    assert_eq!(
        power_off_queue("", "/dev/sda", &rails),
        rail_queue(),
        "an empty listing keeps the same rail fallback"
    );
    assert_eq!(
        power_off_queue(VOLS, "/dev/sda", &rails)[0].path,
        "/run/media/u/EFI",
        "a valid listing keeps hidden nodes and its own mountpoints instead of the fallback"
    );
}

#[test]
fn power_off_dedupes_a_dm_node_repeated_under_two_partitions() {
    assert_eq!(
        power_off_queue(MAPPED, "/dev/sdc", &[]),
        vec![
            Queued {
                device: "/dev/mapper/vg-data".into(),
                path: "/mnt/data".into(),
            },
            Queued {
                device: "/dev/mapper/vg-other".into(),
                path: "/mnt/other".into(),
            },
        ],
        "a dm node repeated under two partitions queues once, distinct device paths both stay"
    );
}

#[test]
fn sysfs_helpers_answer_block_name_and_written_sectors() {
    assert_eq!(
        sys_base("/dev/sda"),
        "sda",
        "a disk path answers its sysfs block name"
    );
    assert_eq!(
        sys_base("/dev/nvme0n1"),
        "nvme0n1",
        "an nvme disk answers whole"
    );
    assert_eq!(sys_base(""), "", "a non-device answers nothing");
    assert_eq!(
        written_sectors("   1 0 2 3 0 0 42 0 0 0 0 0 0 0 0"),
        "42",
        "a stat read answers its written sectors"
    );
    assert_eq!(written_sectors("1 2 3"), "", "a short read answers nothing");
}

#[test]
fn multiboot_windows_data_stays_visible_and_other_siblings_follow_the_switch() {
    let with = parse_devices(MULTIBOOT, true);
    let without = parse_devices(MULTIBOOT, false);
    assert_eq!(
        field_list(&with, |e| e.label.as_str()),
        "nvme0n1,Acer,Micron_2450,ryoku",
        "with the switch on, the system disk lists its real volumes beside the disk row"
    );
    assert_eq!(
        if with.len() > 2 {
            with[2].label.as_str()
        } else {
            ""
        },
        "Micron_2450",
        "an unlabeled sibling falls back to the drive's product name"
    );
    assert_eq!(
        field_list(&without, |e| e.label.as_str()),
        "nvme0n1,Acer,Micron_2450",
        "usable Windows data volumes stay visible with the switch off"
    );
    assert!(
        !(with
            .iter()
            .any(|e| e.label == "ESP" || e.label == "OMARCHY_EFI")),
        "both ESPs stay out with the switch on"
    );
    assert!(
        !(without
            .iter()
            .any(|e| e.label == "ESP" || e.label == "OMARCHY_EFI")),
        "and they stay out with the switch off"
    );
    assert!(
        !(with.iter().any(|e| e.device == "/dev/nvme0n1p2")
            || without.iter().any(|e| e.device == "/dev/nvme0n1p2")),
        "the reserved partition stays out on either switch value"
    );
    assert!(
        !(with.iter().any(|e| e.label == "Recovery")
            || without.iter().any(|e| e.label == "Recovery")),
        "the Recovery partition stays out on either switch value"
    );
    assert!(
        !(with.iter().any(|e| e.label == "RYOKUBOOT")
            || without.iter().any(|e| e.label == "RYOKUBOOT")),
        "RYOKUBOOT stays out on either switch value"
    );
    assert!(
        !(with.iter().any(|e| e.path == "/" && e.kind == Kind::Volume)),
        "the root leaf itself is not a second row, the disk row above already opens it"
    );
    assert!(
        !(without
            .iter()
            .any(|e| e.path == "/" && e.kind == Kind::Volume)),
        "and it stays out with the switch off too"
    );
    assert!(
        !(if with.len() > 1 {
            with[1].removable
        } else {
            true
        }),
        "a sibling volume is not offered an eject"
    );
    assert_eq!(
        menu_ids(&with[1]),
        vec!["mountVolume", "hideDevice"],
        "an unmounted sibling offers Mount and Hide"
    );
}

#[test]
fn mounted_siblings_are_rows_only_off_the_system_mounts() {
    let win_disk = r#"{"blockdevices":[{"name":"nvme0n1","path":"/dev/nvme0n1","label":null,"mountpoints":[],"rm":false,"size":256060514304,"type":"disk","model":"KBG40ZNS256G","children":[{"name":"nvme0n1p1","path":"/dev/nvme0n1p1","label":null,"mountpoints":["/"],"rm":false,"size":128060514304,"type":"part","model":null,"fstype":"btrfs","parttypename":"Linux filesystem","parttype":"0fc63daf-8483-4772-8e79-3d69d8477de4"},{"name":"nvme0n1p2","path":"/dev/nvme0n1p2","label":"Win","mountpoints":["/mnt/win"],"rm":false,"size":128000000000,"type":"part","model":null,"fstype":"ntfs","parttypename":"Microsoft basic data","parttype":"ebd0a0a2-b9e5-4433-87c0-68b6b72699c7"}]}]}"#;
    let home_disk = r#"{"blockdevices":[{"name":"nvme0n1","path":"/dev/nvme0n1","label":null,"mountpoints":[],"rm":false,"size":256060514304,"type":"disk","model":"KBG40ZNS256G","children":[{"name":"nvme0n1p1","path":"/dev/nvme0n1p1","label":null,"mountpoints":["/"],"rm":false,"size":128060514304,"type":"part","model":null,"fstype":"btrfs","parttypename":"Linux filesystem","parttype":"0fc63daf-8483-4772-8e79-3d69d8477de4"},{"name":"nvme0n1p2","path":"/dev/nvme0n1p2","label":"homevol","mountpoints":["/home"],"rm":false,"size":128000000000,"type":"part","model":null,"fstype":"ext4","parttypename":"Linux filesystem","parttype":"0fc63daf-8483-4772-8e79-3d69d8477de4"}]}]}"#;
    let win = parse_devices(win_disk, false);
    assert_eq!(
        field_list(&win, |e| e.label.as_str()),
        "nvme0n1,Win",
        "a sibling mounted at /mnt/win is a row with the switch off"
    );
    let win_row = win.iter().find(|e| e.label == "Win");
    assert_eq!(
        win_row.map(menu_ids).unwrap_or_default(),
        vec!["open", "unmountVolume", "hideDevice"],
        "a mounted sibling offers Open, Unmount and Hide"
    );
    assert_eq!(
        parse_devices(home_disk, false).len(),
        1,
        "a sibling mounted only at /home is no row with the switch off"
    );
    assert_eq!(
        parse_devices(home_disk, true).len(),
        1,
        "and it stays out with the switch on"
    );
}

#[test]
fn fsroots_selects_the_volume_mount_in_issue_515() {
    let listing = r#"{"blockdevices":[{"name":"sdb1","fstype":"ext4",
        "mountpoints":["/home/u/PROJECTS","/home/u/Projects","/home/u/Work","/mnt/data"],
        "fsroots":["/PROJECTS","/Projects","/Work","/"]}]}"#;
    let rows = parse_devices(listing, false);
    assert_eq!(field_list(&rows, |e| e.path.as_str()), "/mnt/data");
    assert_eq!(
        holding(&rows, "/mnt/data/projects").map(|e| e.device.as_str()),
        Some("/dev/sdb1")
    );
}

#[test]
fn fsroots_prefers_the_root_over_a_shorter_bind_mount() {
    let listing = r#"{"blockdevices":[{"name":"sdb1","fstype":"ext4",
        "mountpoints":["/srv","/mnt/data/fast"],"fsroots":["/srv","/"]}]}"#;
    let rows = parse_devices(listing, false);
    assert_eq!(field_list(&rows, |e| e.path.as_str()), "/mnt/data/fast");
}

#[test]
fn fsroots_preserves_indices_and_picks_the_shortest_absolute_root_mount() {
    let listing = r#"{"blockdevices":[{"name":"sdb1","fstype":"ext4",
        "mountpoints":[null,"[SWAP]","/mnt/data/fast","/mnt/data","/srv"],
        "fsroots":[null,"/","/","/","/srv"]}]}"#;
    let rows = parse_devices(listing, false);
    assert_eq!(field_list(&rows, |e| e.path.as_str()), "/mnt/data");
}

#[test]
fn fsroots_falls_back_to_the_shortest_btrfs_subvolume_mount() {
    let listing = r#"{"blockdevices":[{"name":"sdb1","fstype":"btrfs",
        "mountpoints":["/mnt/data/archive","/mnt/data"],"fsroots":["/@archive","/@data"]}]}"#;
    let rows = parse_devices(listing, false);
    assert_eq!(field_list(&rows, |e| e.path.as_str()), "/mnt/data");
}

#[test]
fn missing_fsroots_falls_back_to_the_first_shortest_absolute_mount() {
    let listing = r#"{"blockdevices":[{"name":"sdb1","fstype":"ext4",
        "mountpoints":[null,"[SWAP]","/mnt/data/archive","/mnt/b","/mnt/a"]}]}"#;
    let rows = parse_devices(listing, false);
    assert_eq!(field_list(&rows, |e| e.path.as_str()), "/mnt/b");
}
