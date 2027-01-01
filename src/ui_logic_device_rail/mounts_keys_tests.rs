//! Poll equality, holding volume, and action route tests split from mounts_tests.
use super::super::menu::RailAction;
use super::super::mounts::{holding, same_entries};
use super::super::rail::{action_by_id, route, Route};
use super::super::{Group, Kind, RailEntry};

#[test]
fn same_entries_compares_rail_lists_for_an_unchanged_poll() {
    let nas = RailEntry {
        label: "NAS".into(),
        group: Group::Network,
        kind: Kind::Share,
        uri: "smb://example.com/data".into(),
        glyph: "server".into(),
        ..RailEntry::default()
    };
    let again = nas.clone();
    assert!(same_entries(
        std::slice::from_ref(&nas),
        std::slice::from_ref(&again)
    ));
    let mounted = RailEntry {
        mounted: true,
        ..nas.clone()
    };
    assert!(!same_entries(std::slice::from_ref(&nas), &[mounted]));
    let relabelled = RailEntry {
        label: "Homelab".into(),
        ..nas.clone()
    };
    assert!(!same_entries(std::slice::from_ref(&nas), &[relabelled]));
    let photos = RailEntry {
        uri: "smb://example.com/photos".into(),
        ..nas.clone()
    };
    assert!(!same_entries(std::slice::from_ref(&nas), &[photos]));
    assert!(!same_entries(
        std::slice::from_ref(&nas),
        &[nas.clone(), again]
    ));
    assert!(same_entries(&[], &[]));
    let vol = RailEntry {
        path: "/run/media/user/128GB".into(),
        label: "128GB".into(),
        group: Group::Device,
        kind: Kind::Volume,
        device: "/dev/sda1".into(),
        mounted: true,
        glyph: "drive".into(),
        ..RailEntry::default()
    };
    assert!(same_entries(
        std::slice::from_ref(&vol),
        std::slice::from_ref(&vol)
    ));
    let capacity = RailEntry {
        size: Some(1),
        ..vol.clone()
    };
    let grown = RailEntry {
        size: Some(2),
        ..vol.clone()
    };
    assert!(!same_entries(&[capacity], &[grown]));
    let unplugged = RailEntry {
        path: String::new(),
        mounted: false,
        ..vol.clone()
    };
    assert!(!same_entries(std::slice::from_ref(&vol), &[unplugged]));
    assert!(!same_entries(&[], std::slice::from_ref(&nas)));
}

#[test]
fn holding_names_the_volume_a_listing_sits_inside() {
    let stick = RailEntry {
        label: "128GB".into(),
        group: Group::Device,
        kind: Kind::Volume,
        device: "/dev/sda1".into(),
        path: "/run/media/user/128GB".into(),
        mounted: true,
        removable: true,
        ..RailEntry::default()
    };
    let pulled = RailEntry {
        label: "128GB".into(),
        group: Group::Device,
        kind: Kind::Volume,
        device: "/dev/sda1".into(),
        removable: true,
        ..RailEntry::default()
    };
    let disk = RailEntry {
        label: "nvme0n1".into(),
        group: Group::Device,
        kind: Kind::Disk,
        device: "/dev/nvme0n1".into(),
        path: "/".into(),
        mounted: true,
        ..RailEntry::default()
    };
    let houses = [disk.clone(), stick.clone()];
    assert_eq!(
        holding(&houses, "/run/media/user/128GB/photos"),
        Some(&stick)
    );
    assert_eq!(holding(&houses, "/run/media/user/128GB"), Some(&stick));
    assert_eq!(holding(&houses, "/run/media/user/128GB-old"), None);
    assert_eq!(holding(&houses, "/etc"), None);
    let pulled_rail = [disk, pulled];
    assert_eq!(holding(&pulled_rail, "/run/media/user/128GB"), None);
    let pathless = [RailEntry {
        label: "isos".into(),
        group: Group::Network,
        kind: Kind::Share,
        uri: "smb://example.com/isos/".into(),
        mounted: true,
        ..RailEntry::default()
    }];
    assert_eq!(holding(&pathless, "/run/user/1000/gvfs/x"), None);
    assert_eq!(holding(&[], "/x"), None);
}

#[test]
fn route_resolves_a_chosen_key_to_its_own_row_only() {
    let disk = RailEntry {
        label: "nvme0n1".into(),
        group: Group::Device,
        kind: Kind::Disk,
        device: "/dev/nvme0n1".into(),
        path: "/".into(),
        mounted: true,
        ..RailEntry::default()
    };
    let stick = RailEntry {
        label: "128GB".into(),
        group: Group::Device,
        kind: Kind::Volume,
        device: "/dev/sda1".into(),
        path: "/run/media/user/128GB".into(),
        mounted: true,
        removable: true,
        ..RailEntry::default()
    };
    let devices = [disk, stick];
    let network = [RailEntry {
        label: "isos".into(),
        group: Group::Network,
        kind: Kind::Share,
        uri: "smb://x/isos/".into(),
        mounted: true,
        ..RailEntry::default()
    }];
    assert_eq!(
        route(RailAction::Eject, "/dev/sda1", &devices, &network),
        Route::Eject(1)
    );
    assert_eq!(
        route(RailAction::Unmount, "smb://x/isos/", &devices, &network),
        Route::UnmountShare(0)
    );
    assert_eq!(
        route(RailAction::Eject, "/dev/sdz9", &devices, &network),
        Route::Nothing
    );
    assert_eq!(action_by_id("forget"), None);
}
