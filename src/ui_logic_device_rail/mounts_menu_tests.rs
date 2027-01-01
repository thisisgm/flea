//! Rail menu, eject eligibility, and key lookup tests split from mounts_tests.
use super::super::menu::rail_menu;
use super::super::mounts::{rail_key, row_by_key};
use super::super::{DeviceOrigin, Group, Kind, RailEntry};
use super::ids;

#[test]
fn rail_menu_offers_nothing_or_only_fixed_rows_where_no_release_applies() {
    let internal = RailEntry {
        label: "nvme0n1".into(),
        group: Group::Device,
        kind: Kind::Disk,
        device: "/dev/nvme0n1".into(),
        mounted: true,
        ..RailEntry::default()
    };
    let fixed = RailEntry {
        label: "Vault".into(),
        group: Group::Device,
        kind: Kind::Volume,
        device: "/dev/sdb1".into(),
        mounted: true,
        ..RailEntry::default()
    };
    let dropbox = RailEntry {
        label: "Dropbox".into(),
        group: Group::Network,
        kind: Kind::Dropbox,
        mounted: true,
        ..RailEntry::default()
    };
    let favourite = RailEntry {
        label: "Home".into(),
        group: Group::Favourite,
        kind: Kind::Favourite,
        path: "/home/user".into(),
        ..RailEntry::default()
    };
    let idle = RailEntry {
        label: "128GB".into(),
        group: Group::Device,
        kind: Kind::Volume,
        device: "/dev/sda1".into(),
        removable: true,
        ..RailEntry::default()
    };
    let bookmark = RailEntry {
        label: "NAS".into(),
        group: Group::Network,
        kind: Kind::Share,
        uri: "smb://example.com/".into(),
        ..RailEntry::default()
    };
    assert_eq!(rail_menu(&internal).len(), 0);
    assert_eq!(ids(&fixed), vec!["open", "unmountVolume", "hideDevice"]);
    assert_eq!(rail_menu(&dropbox).len(), 0);
    assert_eq!(ids(&favourite), vec!["removeFavourite"]);
    assert_eq!(ids(&idle), vec!["mountVolume", "flashImage", "hideDevice"]);
    assert_eq!(ids(&bookmark), vec!["rename", "editPlace", "remove"]);
    assert_eq!(rail_menu(&RailEntry::default()).len(), 0);
}

#[test]
fn eject_reaches_only_mounted_removable_or_loop_volume() {
    let idle = RailEntry {
        label: "128GB".into(),
        group: Group::Device,
        kind: Kind::Volume,
        device: "/dev/sda1".into(),
        removable: true,
        ..RailEntry::default()
    };
    let internal = RailEntry {
        label: "nvme0n1".into(),
        group: Group::Device,
        kind: Kind::Disk,
        device: "/dev/nvme0n1".into(),
        mounted: true,
        ..RailEntry::default()
    };
    let fixed = RailEntry {
        label: "Vault".into(),
        group: Group::Device,
        kind: Kind::Volume,
        device: "/dev/sdb1".into(),
        mounted: true,
        ..RailEntry::default()
    };
    let dropbox = RailEntry {
        label: "Dropbox".into(),
        group: Group::Network,
        kind: Kind::Dropbox,
        mounted: true,
        ..RailEntry::default()
    };
    let favourite = RailEntry {
        label: "Home".into(),
        group: Group::Favourite,
        kind: Kind::Favourite,
        path: "/home/user".into(),
        ..RailEntry::default()
    };
    let bookmark = RailEntry {
        label: "NAS".into(),
        group: Group::Network,
        kind: Kind::Share,
        uri: "smb://example.com/".into(),
        ..RailEntry::default()
    };
    let share = RailEntry {
        label: "isos".into(),
        group: Group::Network,
        kind: Kind::Share,
        uri: "smb://example.com/isos/".into(),
        mounted: true,
        ..RailEntry::default()
    };
    let loop_row = RailEntry {
        label: "OMARCHY_202608".into(),
        group: Group::Device,
        kind: Kind::Volume,
        device: "/dev/loop0p1".into(),
        mounted: true,
        origin: DeviceOrigin::Loop,
        ..RailEntry::default()
    };
    let never = [
        idle,
        internal,
        fixed,
        dropbox,
        favourite,
        bookmark,
        share,
        RailEntry::default(),
    ];
    assert!(!never.iter().any(|e| ids(e).contains(&"eject")));
    assert!(ids(&loop_row).contains(&"eject"));
}

#[test]
fn rail_key_names_each_row_by_its_stable_handle() {
    let volume = RailEntry {
        label: "128GB".into(),
        group: Group::Device,
        kind: Kind::Volume,
        device: "/dev/sda1".into(),
        mounted: true,
        removable: true,
        ..RailEntry::default()
    };
    let share = RailEntry {
        label: "isos".into(),
        group: Group::Network,
        kind: Kind::Share,
        uri: "smb://example.com/isos/".into(),
        mounted: true,
        ..RailEntry::default()
    };
    let internal = RailEntry {
        label: "nvme0n1".into(),
        group: Group::Device,
        kind: Kind::Disk,
        device: "/dev/nvme0n1".into(),
        mounted: true,
        ..RailEntry::default()
    };
    let dropbox = RailEntry {
        label: "Dropbox".into(),
        group: Group::Network,
        kind: Kind::Dropbox,
        mounted: true,
        ..RailEntry::default()
    };
    let favourite = RailEntry {
        label: "Home".into(),
        group: Group::Favourite,
        kind: Kind::Favourite,
        path: "/home/user".into(),
        ..RailEntry::default()
    };
    assert_eq!(rail_key(&volume), "/dev/sda1");
    assert_eq!(rail_key(&share), "smb://example.com/isos/");
    assert_eq!(rail_key(&internal), "");
    assert_eq!(rail_key(&dropbox), "");
    assert_eq!(rail_key(&favourite), "");
    assert_eq!(rail_key(&RailEntry::default()), "");
}

#[test]
fn row_by_key_resolves_a_key_to_its_position_or_none() {
    let share = RailEntry {
        label: "isos".into(),
        group: Group::Network,
        kind: Kind::Share,
        uri: "smb://example.com/isos/".into(),
        mounted: true,
        ..RailEntry::default()
    };
    let bookmark = RailEntry {
        label: "NAS".into(),
        group: Group::Network,
        kind: Kind::Share,
        uri: "smb://example.com/".into(),
        ..RailEntry::default()
    };
    let dropbox = RailEntry {
        label: "Dropbox".into(),
        group: Group::Network,
        kind: Kind::Dropbox,
        mounted: true,
        ..RailEntry::default()
    };
    let internal = RailEntry {
        label: "nvme0n1".into(),
        group: Group::Device,
        kind: Kind::Disk,
        device: "/dev/nvme0n1".into(),
        mounted: true,
        ..RailEntry::default()
    };
    let volume = RailEntry {
        label: "128GB".into(),
        group: Group::Device,
        kind: Kind::Volume,
        device: "/dev/sda1".into(),
        mounted: true,
        removable: true,
        ..RailEntry::default()
    };
    let rail = [share.clone(), bookmark.clone(), dropbox.clone()];
    assert_eq!(row_by_key(&rail, "smb://example.com/isos/"), Some(0));
    let moved = [bookmark.clone(), dropbox.clone(), share.clone()];
    assert_eq!(row_by_key(&moved, "smb://example.com/isos/"), Some(2));
    let gone = [bookmark.clone(), dropbox.clone()];
    assert_eq!(row_by_key(&gone, "smb://example.com/isos/"), None);
    assert_eq!(row_by_key(&rail, ""), None);
    assert_eq!(row_by_key(&[], "/dev/sda1"), None);
    let volumes = [internal, volume];
    assert_eq!(row_by_key(&volumes, "/dev/sda1"), Some(1));
    assert_eq!(row_by_key(&volumes, "/dev/nvme0n1"), None);
}
