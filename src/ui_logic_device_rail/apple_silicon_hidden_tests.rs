//! Apple Silicon APFS/system auto-hide and user-hidden DEVICES volume tests.
use super::devices::{hidden, parse_devices, LSBLK_ARGV};
use super::hidden::{hidden_devices, hide_patch, matches_hidden, show_patch, HiddenDevice};
use super::lsblk::parse_nodes;
use super::menu::{rail_menu, MenuRow, RailAction};
use super::{Group, Kind, RailEntry};
use crate::jsondoc::parse;

/// Live Apple Silicon M5 Pro lsblk shape with ISC, unmounted APFS, Recovery, btrfs root,
/// plus a mounted APFS volume, a FileVault 2 volume, and a regular removable ext4 volume.
const APPLE_SILICON_M5_PRO: &str = concat!(
    r#"{"blockdevices":["#,
    r#"{"name":"nvme0n1","path":"/dev/nvme0n1","label":null,"mountpoints":[null],"fsroots":[null],"rm":false,"ro":false,"tran":"nvme","size":2000398934016,"type":"disk","model":"APPLE SSD AP2048Z","fstype":null,"fsver":null,"parttypename":null,"parttype":null,"pttype":"gpt","partn":null,"uuid":null,"partuuid":null,"children":["#,
    r#"{"name":"nvme0n1p1","path":"/dev/nvme0n1p1","label":"iSCPreboot","mountpoints":[null],"fsroots":[null],"rm":false,"ro":false,"tran":null,"size":524288000,"type":"part","model":null,"fstype":"apfs","fsver":null,"parttypename":"Apple APFS ISC","parttype":"69646961-6700-11aa-aa11-00306543ecac","pttype":"gpt","partn":1,"uuid":"11111111-1111-1111-1111-111111111111","partuuid":"aaaa0001-0000-11aa-aa11-00306543ecac"},"#,
    r#"{"name":"nvme0n1p2","path":"/dev/nvme0n1p2","label":"Macintosh HD","mountpoints":[null],"fsroots":[null],"rm":false,"ro":false,"tran":null,"size":900000000000,"type":"part","model":null,"fstype":"apfs","fsver":null,"parttypename":"Apple APFS","parttype":"7c3457ef-0000-11aa-aa11-00306543ecac","pttype":"gpt","partn":2,"uuid":"22222222-2222-2222-2222-222222222222","partuuid":"aaaa0002-0000-11aa-aa11-00306543ecac"},"#,
    r#"{"name":"nvme0n1p3","path":"/dev/nvme0n1p3","label":null,"mountpoints":[null],"fsroots":[null],"rm":false,"ro":false,"tran":null,"size":100000000000,"type":"part","model":null,"fstype":"apfs","fsver":null,"parttypename":"Apple APFS","parttype":"7c3457ef-0000-11aa-aa11-00306543ecac","pttype":"gpt","partn":3,"uuid":"33333333-3333-3333-3333-333333333333","partuuid":"aaaa0003-0000-11aa-aa11-00306543ecac"},"#,
    r#"{"name":"nvme0n1p4","path":"/dev/nvme0n1p4","label":"EFI","mountpoints":["/boot"],"fsroots":["/"],"rm":false,"ro":false,"tran":null,"size":524288000,"type":"part","model":null,"fstype":"vfat","fsver":"FAT32","parttypename":"EFI System","parttype":"c12a7328-f81f-11d2-ba4b-00a0c93ec93b","pttype":"gpt","partn":4,"uuid":"4444-4444","partuuid":"aaaa0004-0000-11aa-aa11-00306543ecac"},"#,
    r#"{"name":"nvme0n1p5","path":"/dev/nvme0n1p5","label":"omarchy","mountpoints":["/"],"fsroots":["/"],"rm":false,"ro":false,"tran":null,"size":990000000000,"type":"part","model":null,"fstype":"btrfs","fsver":null,"parttypename":"Linux filesystem","parttype":"0fc63daf-8483-4772-8e79-3d69d8477de4","pttype":"gpt","partn":5,"uuid":"55555555-5555-5555-5555-555555555555","partuuid":"aaaa0005-0000-11aa-aa11-00306543ecac"},"#,
    r#"{"name":"nvme0n1p7","path":"/dev/nvme0n1p7","label":"RecoveryOS","mountpoints":[null],"fsroots":[null],"rm":false,"ro":false,"tran":null,"size":5368709120,"type":"part","model":null,"fstype":"apfs","fsver":null,"parttypename":"Apple APFS Recovery","parttype":"52637672-7900-11aa-aa11-00306543ecac","pttype":"gpt","partn":7,"uuid":"77777777-7777-7777-7777-777777777777","partuuid":"aaaa0007-0000-11aa-aa11-00306543ecac"}"#,
    r#"]},"#,
    r#"{"name":"sda","path":"/dev/sda","label":null,"mountpoints":[null],"fsroots":[null],"rm":true,"ro":false,"tran":"usb","size":512000000000,"type":"disk","model":"External SSD","fstype":null,"fsver":null,"parttypename":null,"parttype":null,"pttype":"gpt","partn":null,"uuid":null,"partuuid":null,"children":["#,
    r#"{"name":"sda1","path":"/dev/sda1","label":"MacData","mountpoints":["/run/media/gm/MacData"],"fsroots":["/"],"rm":true,"ro":false,"tran":null,"size":200000000000,"type":"part","model":null,"fstype":"apfs","fsver":null,"parttypename":"Apple APFS","parttype":"7c3457ef-0000-11aa-aa11-00306543ecac","pttype":"gpt","partn":1,"uuid":"88888888-8888-8888-8888-888888888888","partuuid":"bbbb0001-0000-11aa-aa11-00306543ecac"},"#,
    r#"{"name":"sda2","path":"/dev/sda2","label":"FileVaultBackup","mountpoints":[null],"fsroots":[null],"rm":true,"ro":false,"tran":null,"size":200000000000,"type":"part","model":null,"fstype":"cs_fvault2","fsver":null,"parttypename":"Apple Core Storage","parttype":"53746f72-6167-11aa-aa11-00306543ecac","pttype":"gpt","partn":2,"uuid":"99999999-9999-9999-9999-999999999999","partuuid":"bbbb0002-0000-11aa-aa11-00306543ecac"},"#,
    r#"{"name":"sda3","path":"/dev/sda3","label":"WorkSSD","mountpoints":[null],"fsroots":[null],"rm":true,"ro":false,"tran":null,"size":112000000000,"type":"part","model":null,"fstype":"ext4","fsver":"1.0","parttypename":"Linux filesystem","parttype":"0fc63daf-8483-4772-8e79-3d69d8477de4","pttype":"gpt","partn":3,"uuid":"cccccccc-cccc-cccc-cccc-cccccccccccc","partuuid":"bbbb0003-0000-11aa-aa11-00306543ecac"}"#,
    r#"]}]}"#,
);

#[test]
fn lsblk_argv_requests_partuuid() {
    let cols = LSBLK_ARGV.last().expect("columns");
    assert!(
        cols.split(',').any(|col| col == "PARTUUID"),
        "columns: {cols}"
    );
}

#[test]
fn apple_silicon_m5_pro_hides_system_and_unmounted_apfs_keeps_mounted_apfs_filevault_and_root() {
    for show_unmounted in [false, true] {
        let rows = parse_devices(APPLE_SILICON_M5_PRO, show_unmounted);
        let devices: Vec<&str> = rows.iter().map(|r| r.device.as_str()).collect();
        assert_eq!(
            devices,
            vec!["/dev/nvme0n1", "/dev/sda1", "/dev/sda2", "/dev/sda3"],
            "show_unmounted={show_unmounted}: leaked Apple partitions: {devices:?}"
        );
        for leaked in [
            "/dev/nvme0n1p1",
            "/dev/nvme0n1p2",
            "/dev/nvme0n1p3",
            "/dev/nvme0n1p7",
        ] {
            assert!(
                !devices.contains(&leaked),
                "unmounted/system Apple partition {leaked} must stay hidden"
            );
        }
        assert_eq!(rows[0].kind, Kind::Disk);
        assert_eq!(rows[1].label, "MacData");
        assert!(rows[1].mounted);
        assert_eq!(rows[1].partuuid, "bbbb0001-0000-11aa-aa11-00306543ecac");
        assert_eq!(rows[2].label, "FileVaultBackup");
        assert!(rows[2].locked);
        assert_eq!(rows[3].label, "WorkSSD");
    }
}

#[test]
fn apple_silicon_isc_and_recovery_guids_hide_regardless_of_fstype_or_mount() {
    let body = concat!(
        r#"{"blockdevices":["#,
        r#"{"name":"nvme0n1p1","path":"/dev/nvme0n1p1","mountpoints":["/mnt/isc"],"type":"part","fstype":"vfat","parttype":"69646961-6700-11AA-AA11-00306543ECAC"},"#,
        r#"{"name":"nvme0n1p7","path":"/dev/nvme0n1p7","mountpoints":["/mnt/rec"],"type":"part","fstype":"hfsplus","parttype":"52637672-7900-11AA-AA11-00306543ECAC"}"#,
        r#"]}"#,
    );
    let nodes = parse_nodes(body).expect("parse");
    assert!(hidden(&nodes[0]), "Apple_APFS_ISC GUID must stay hidden");
    assert!(
        hidden(&nodes[1]),
        "Apple_APFS_Recovery GUID must stay hidden"
    );
    assert!(parse_devices(body, true).is_empty());
}

#[test]
fn hide_key_prefers_partuuid_then_uuid_then_device() {
    let mut entry = RailEntry {
        group: Group::Device,
        kind: Kind::Volume,
        partuuid: "AABB-1122".into(),
        uuid: "CCDD-3344".into(),
        device: "/dev/sdb1".into(),
        ..RailEntry::default()
    };
    assert_eq!(entry.hide_key().as_deref(), Some("partuuid:aabb-1122"));
    entry.partuuid.clear();
    assert_eq!(entry.hide_key().as_deref(), Some("uuid:ccdd-3344"));
    entry.uuid.clear();
    assert_eq!(entry.hide_key().as_deref(), Some("device:/dev/sdb1"));
    entry.device.clear();
    assert_eq!(entry.hide_key(), None);
}

#[test]
fn matches_hidden_checks_exact_and_legacy_without_sibling_false_positives() {
    let part2 = RailEntry {
        group: Group::Device,
        kind: Kind::Volume,
        label: "DataA".into(),
        partuuid: "AAAA-0002".into(),
        uuid: "1111-0002".into(),
        device: "/dev/nvme0n1p2".into(),
        ..RailEntry::default()
    };
    let part3 = RailEntry {
        group: Group::Device,
        kind: Kind::Volume,
        label: "DataB".into(),
        partuuid: "AAAA-0003".into(),
        uuid: "1111-0003".into(),
        device: "/dev/nvme0n1p3".into(),
        ..RailEntry::default()
    };
    let disk = RailEntry {
        group: Group::Device,
        kind: Kind::Disk,
        label: "host".into(),
        device: "/dev/nvme0n1".into(),
        ..RailEntry::default()
    };

    for id in [
        "partuuid:aaaa-0002",
        "uuid:1111-0002",
        "device:/dev/nvme0n1p2",
        "aaaa-0002",
        "1111-0002",
        "/dev/nvme0n1p2",
    ] {
        let list = [HiddenDevice {
            id: id.into(),
            label: "DataA".into(),
        }];
        assert!(matches_hidden(&part2, &list), "id={id} must match part2");
        assert!(
            !matches_hidden(&part3, &list),
            "id={id} must not match sibling part3"
        );
        assert!(
            !matches_hidden(&disk, &list),
            "id={id} must never hide Kind::Disk"
        );
    }

    let disk_id = [HiddenDevice {
        id: "device:/dev/nvme0n1".into(),
        label: "host".into(),
    }];
    assert!(
        !matches_hidden(&disk, &disk_id),
        "root system disk is never hidden"
    );
    assert!(
        !matches_hidden(&part2, &disk_id),
        "disk path never matches partition path"
    );
}

#[test]
fn rail_menu_offers_hide_only_on_device_volumes_with_eye_off_and_separator() {
    let volume = RailEntry {
        group: Group::Device,
        kind: Kind::Volume,
        device: "/dev/sda3".into(),
        label: "WorkSSD".into(),
        ..RailEntry::default()
    };
    let disk = RailEntry {
        group: Group::Device,
        kind: Kind::Disk,
        device: "/dev/nvme0n1".into(),
        ..RailEntry::default()
    };
    let phone = RailEntry {
        group: Group::Device,
        kind: Kind::Phone,
        uri: "mtp://phone/".into(),
        ..RailEntry::default()
    };
    let share = RailEntry {
        group: Group::Network,
        kind: Kind::Share,
        uri: "smb://nas/share".into(),
        ..RailEntry::default()
    };
    let fav = RailEntry {
        group: Group::Favourite,
        kind: Kind::Favourite,
        path: "/home/gm/Work".into(),
        ..RailEntry::default()
    };

    assert!(RailAction::HideDevice.available(&volume));
    assert!(!RailAction::HideDevice.available(&disk));
    assert!(!RailAction::HideDevice.available(&phone));
    assert!(!RailAction::HideDevice.available(&share));
    assert!(!RailAction::HideDevice.available(&fav));
    assert_eq!(RailAction::HideDevice.id(), "hideDevice");
    assert_eq!(RailAction::HideDevice.glyph(), "eye-off");
    assert_eq!(RailAction::HideDevice.group(), "rhide");
    assert_eq!(RailAction::HideDevice.label_key(), Some("device.menu.hide"));

    let rows = rail_menu(&volume);
    assert_eq!(
        rows,
        vec![
            MenuRow::Action(RailAction::MountVolume),
            MenuRow::Separator,
            MenuRow::Action(RailAction::HideDevice),
        ]
    );
}

#[test]
fn hide_and_show_patches_deduplicate_and_round_trip() {
    let empty = parse("{}").unwrap();
    let patch1 = hide_patch(&empty, "partuuid:aaaa-0002", "WorkSSD").unwrap();
    let state1 = crate::uistate::patched(&empty, &patch1).unwrap();
    assert_eq!(
        hidden_devices(&state1),
        vec![HiddenDevice {
            id: "partuuid:aaaa-0002".into(),
            label: "WorkSSD".into(),
        }]
    );
    assert!(hide_patch(&state1, "partuuid:aaaa-0002", "WorkSSD").is_none());
    let patch2 = show_patch(&state1, "partuuid:aaaa-0002");
    let state2 = crate::uistate::patched(&state1, &patch2).unwrap();
    assert!(hidden_devices(&state2).is_empty());
}

#[test]
fn same_entries_detects_uuid_only_changes() {
    use super::mounts::same_entries;
    let base = RailEntry {
        group: Group::Device,
        kind: Kind::Volume,
        label: "Data".into(),
        device: "/dev/mapper/vg-data".into(),
        path: "/mnt/data".into(),
        mounted: true,
        fstype: "ext4".into(),
        uuid: "1111-aaaa".into(),
        ..RailEntry::default()
    };
    let changed = RailEntry {
        uuid: "2222-bbbb".into(),
        ..base.clone()
    };
    let empty_uuid = RailEntry {
        uuid: String::new(),
        ..base.clone()
    };
    assert!(same_entries(
        std::slice::from_ref(&base),
        std::slice::from_ref(&base)
    ));
    assert!(!same_entries(
        std::slice::from_ref(&base),
        std::slice::from_ref(&changed)
    ));
    assert!(!same_entries(
        std::slice::from_ref(&empty_uuid),
        std::slice::from_ref(&base)
    ));
    assert!(!same_entries(
        std::slice::from_ref(&base),
        std::slice::from_ref(&empty_uuid)
    ));
}

#[test]
fn shared_uuid_mapped_volumes_disambiguate_by_device_path_without_hiding_sibling() {
    const MAPPED: &str = concat!(
        r#"{"blockdevices":["#,
        r#"{"name":"vg-data","path":"/dev/mapper/vg-data","type":"lvm","label":"Data","mountpoints":["/mnt/data"],"fstype":"ext4","uuid":"shared-uuid-1111"},"#,
        r#"{"name":"vg-other","path":"/dev/mapper/vg-other","type":"lvm","label":"Other","mountpoints":["/mnt/other"],"fstype":"ext4","uuid":"shared-uuid-1111"},"#,
        r#"{"name":"sda1","path":"/dev/sda1","type":"part","label":"Unique","mountpoints":["/mnt/unique"],"fstype":"ext4","uuid":"unique-uuid-2222"}"#,
        r#"]}"#,
    );
    let rows = parse_devices(MAPPED, true);
    assert_eq!(rows.len(), 3);
    assert_eq!(
        rows[0].hide_key().as_deref(),
        Some("device:/dev/mapper/vg-data")
    );
    assert_eq!(
        rows[1].hide_key().as_deref(),
        Some("device:/dev/mapper/vg-other")
    );
    assert_eq!(
        rows[2].hide_key().as_deref(),
        Some("uuid:unique-uuid-2222"),
        "unique uuid preserves normal uuid precedence"
    );

    let empty = parse("{}").unwrap();
    let hide_data = hide_patch(&empty, &rows[0].hide_key().unwrap(), "Data").unwrap();
    let after_hide = crate::uistate::patched(&empty, &hide_data).unwrap();
    let hidden_list = hidden_devices(&after_hide);
    let visible_after_hide: Vec<&str> = rows
        .iter()
        .filter(|r| !matches_hidden(r, &hidden_list))
        .map(|r| r.device.as_str())
        .collect();
    assert_eq!(
        visible_after_hide,
        vec!["/dev/mapper/vg-other", "/dev/sda1"],
        "hiding vg-data leaves sibling vg-other visible"
    );

    // An ambiguous uuid:shared record must not sweep away colliding siblings.
    let ambiguous = [HiddenDevice {
        id: "uuid:shared-uuid-1111".into(),
        label: "Data".into(),
    }];
    assert!(!matches_hidden(&rows[0], &ambiguous));
    assert!(!matches_hidden(&rows[1], &ambiguous));

    // Show restores vg-data cleanly.
    let restore = show_patch(&after_hide, "device:/dev/mapper/vg-data");
    let after_show = crate::uistate::patched(&after_hide, &restore).unwrap();
    let hidden_after_show = hidden_devices(&after_show);
    let visible_after_show: Vec<&str> = rows
        .iter()
        .filter(|r| !matches_hidden(r, &hidden_after_show))
        .map(|r| r.device.as_str())
        .collect();
    assert_eq!(
        visible_after_show,
        vec!["/dev/mapper/vg-data", "/dev/mapper/vg-other", "/dev/sda1"]
    );
}
