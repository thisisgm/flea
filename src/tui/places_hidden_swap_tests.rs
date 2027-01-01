//! TUI mount-dependent exclusion swap tests (unmounted APFS and system-only /mnt siblings).
use super::*;

#[test]
fn tui_apfs_and_system_mount_swaps_keep_sibling_visible_and_unmounted_apfs_absent() {
    const APFS_DATA_MOUNTED: &str = concat!(
        r#"{"blockdevices":["#,
        r#"{"name":"vg-data","path":"/dev/mapper/vg-data","type":"lvm","label":"Data","mountpoints":["/mnt/data"],"fstype":"apfs","uuid":"shared-lvm-uuid"},"#,
        r#"{"name":"vg-other","path":"/dev/mapper/vg-other","type":"lvm","label":"Other","mountpoints":[null],"fstype":"apfs","uuid":"shared-lvm-uuid"}"#,
        r#"]}"#,
    );
    const APFS_OTHER_MOUNTED: &str = concat!(
        r#"{"blockdevices":["#,
        r#"{"name":"vg-data","path":"/dev/mapper/vg-data","type":"lvm","label":"Data","mountpoints":[null],"fstype":"apfs","uuid":"shared-lvm-uuid"},"#,
        r#"{"name":"vg-other","path":"/dev/mapper/vg-other","type":"lvm","label":"Other","mountpoints":["/mnt/other"],"fstype":"apfs","uuid":"shared-lvm-uuid"}"#,
        r#"]}"#,
    );
    const SYS_DATA_MOUNTED: &str = concat!(
        r#"{"blockdevices":["#,
        r#"{"name":"vg-data","path":"/dev/mapper/vg-data","type":"lvm","label":"Data","mountpoints":["/mnt/data"],"fstype":"ext4","uuid":"shared-lvm-uuid"},"#,
        r#"{"name":"vg-other","path":"/dev/mapper/vg-other","type":"lvm","label":"Other","mountpoints":["/mnt"],"fstype":"ext4","uuid":"shared-lvm-uuid"}"#,
        r#"]}"#,
    );
    const SYS_OTHER_MOUNTED: &str = concat!(
        r#"{"blockdevices":["#,
        r#"{"name":"vg-data","path":"/dev/mapper/vg-data","type":"lvm","label":"Data","mountpoints":["/mnt"],"fstype":"ext4","uuid":"shared-lvm-uuid"},"#,
        r#"{"name":"vg-other","path":"/dev/mapper/vg-other","type":"lvm","label":"Other","mountpoints":["/mnt/other"],"fstype":"ext4","uuid":"shared-lvm-uuid"}"#,
        r#"]}"#,
    );

    let empty = flea::jsondoc::parse("{}").unwrap();
    for (case, fs, first, swapped) in [
        ("apfs", "apfs", APFS_DATA_MOUNTED, APFS_OTHER_MOUNTED),
        ("sys-mnt", "ext4", SYS_DATA_MOUNTED, SYS_OTHER_MOUNTED),
    ] {
        let parsed = flea::ui_logic_device_rail::devices::parse_devices(first, true);
        assert_eq!(parsed.len(), 1, "{case}: excluded sibling stays absent");
        let data_key = parsed[0].hide_key().unwrap();
        assert_eq!(
            data_key, "device:/dev/mapper/vg-data",
            "{case}: device key required"
        );

        let hide =
            flea::ui_logic_device_rail::hidden::hide_patch(&empty, &data_key, "Data").unwrap();
        let hidden_state = flea::uistate::patched(&empty, &hide).unwrap();

        let snap_data = Snapshot {
            mountinfo: format!("41 1 254:1 / /mnt/data rw - {fs} /dev/mapper/vg-data rw\n"),
            lsblk: first.into(),
            ..Snapshot::default()
        };
        let devs_data: Vec<String> = sources::collect(&hidden_state, &snap_data)
            .into_iter()
            .filter(|e| e.section == Section::Devices)
            .map(|e| e.label)
            .collect();
        assert!(
            devs_data.is_empty(),
            "{case}: hidden Data stays absent in TUI"
        );

        let snap_other = Snapshot {
            mountinfo: format!("42 1 254:2 / /mnt/other rw - {fs} /dev/mapper/vg-other rw\n"),
            lsblk: swapped.into(),
            ..Snapshot::default()
        };
        let devs_other: Vec<String> = sources::collect(&hidden_state, &snap_other)
            .into_iter()
            .filter(|e| e.section == Section::Devices)
            .map(|e| e.label)
            .collect();
        assert_eq!(
            devs_other,
            vec!["Other"],
            "{case}: swapped sibling stays visible in TUI"
        );
    }
}

#[test]
fn tui_loop_mount_swap_keeps_sibling_visible_and_unmounted_loop_absent() {
    const LOOP0_MOUNTED: &str = concat!(
        r#"{"blockdevices":["#,
        r#"{"name":"loop0","path":"/dev/loop0","type":"loop","label":"Data","mountpoints":["/mnt/data"],"fstype":"ext4","uuid":"shared"},"#,
        r#"{"name":"loop1","path":"/dev/loop1","type":"loop","label":"Other","mountpoints":[null],"fstype":"ext4","uuid":"shared"}"#,
        r#"]}"#,
    );
    const LOOP1_MOUNTED: &str = concat!(
        r#"{"blockdevices":["#,
        r#"{"name":"loop0","path":"/dev/loop0","type":"loop","label":"Data","mountpoints":[null],"fstype":"ext4","uuid":"shared"},"#,
        r#"{"name":"loop1","path":"/dev/loop1","type":"loop","label":"Other","mountpoints":["/mnt/other"],"fstype":"ext4","uuid":"shared"}"#,
        r#"]}"#,
    );
    const BOTH_MOUNTED: &str = concat!(
        r#"{"blockdevices":["#,
        r#"{"name":"loop0","path":"/dev/loop0","type":"loop","label":"Data","mountpoints":["/mnt/data"],"fstype":"ext4","uuid":"shared"},"#,
        r#"{"name":"loop1","path":"/dev/loop1","type":"loop","label":"Other","mountpoints":["/mnt/other"],"fstype":"ext4","uuid":"shared"}"#,
        r#"]}"#,
    );

    assert_tui_loop_swap("ext4", LOOP0_MOUNTED, LOOP1_MOUNTED, BOTH_MOUNTED);
}

#[test]
fn tui_hybrid_iso_parent_loop_mount_swap_keeps_sibling_visible() {
    let make = |m0: &str, m1: &str| {
        format!(
            concat!(
                r#"{{"blockdevices":["#,
                r#"{{"name":"loop0","path":"/dev/loop0","type":"loop","label":"Data","mountpoints":[{m0}],"fstype":"iso9660","uuid":"shared","#,
                r#""children":[{{"name":"loop0p1","path":"/dev/loop0p1","type":"part","mountpoints":[null]}}]}},"#,
                r#"{{"name":"loop1","path":"/dev/loop1","type":"loop","label":"Other","mountpoints":[{m1}],"fstype":"iso9660","uuid":"shared","#,
                r#""children":[{{"name":"loop1p1","path":"/dev/loop1p1","type":"part","mountpoints":[null]}}]}}"#,
                r#"]}}"#,
            ),
            m0 = m0,
            m1 = m1,
        )
    };
    let loop0_mounted = make(r#""/mnt/data""#, "null");
    let loop1_mounted = make("null", r#""/mnt/other""#);
    let both_mounted = make(r#""/mnt/data""#, r#""/mnt/other""#);
    assert_tui_loop_swap("iso9660", &loop0_mounted, &loop1_mounted, &both_mounted);
}

fn assert_tui_loop_swap(fs: &str, loop0_mounted: &str, loop1_mounted: &str, both_mounted: &str) {
    let parsed = flea::ui_logic_device_rail::devices::parse_devices(loop0_mounted, true);
    assert_eq!(parsed.len(), 1);
    let data_key = parsed[0].hide_key().unwrap();
    assert_eq!(data_key, "device:/dev/loop0");

    for show_unmounted in [false, true] {
        let base = flea::jsondoc::parse(&format!(
            r#"{{"places":{{"showUnmounted":{show_unmounted}}}}}"#
        ))
        .unwrap();
        let hide =
            flea::ui_logic_device_rail::hidden::hide_patch(&base, &data_key, "Data").unwrap();
        let hidden_state = flea::uistate::patched(&base, &hide).unwrap();

        let snap_loop0 = Snapshot {
            mountinfo: format!("51 1 7:0 / /mnt/data rw - {fs} /dev/loop0 rw\n"),
            lsblk: loop0_mounted.into(),
            ..Snapshot::default()
        };
        let devs0: Vec<String> = sources::collect(&hidden_state, &snap_loop0)
            .into_iter()
            .filter(|e| e.section == Section::Devices)
            .map(|e| e.label)
            .collect();
        assert!(
            devs0.is_empty(),
            "{fs}: loop0 hidden and unmounted loop1 absent (show_unmounted={show_unmounted})"
        );

        let snap_loop1 = Snapshot {
            mountinfo: format!("52 1 7:1 / /mnt/other rw - {fs} /dev/loop1 rw\n"),
            lsblk: loop1_mounted.into(),
            ..Snapshot::default()
        };
        let devs1: Vec<String> = sources::collect(&hidden_state, &snap_loop1)
            .into_iter()
            .filter(|e| e.section == Section::Devices)
            .map(|e| e.label)
            .collect();
        assert_eq!(
            devs1,
            vec!["Other"],
            "{fs}: loop1 visible after swap (show_unmounted={show_unmounted})"
        );

        let snap_both = Snapshot {
            mountinfo: format!(
                "51 1 7:0 / /mnt/data rw - {fs} /dev/loop0 rw\n52 1 7:1 / /mnt/other rw - {fs} /dev/loop1 rw\n"
            ),
            lsblk: both_mounted.into(),
            ..Snapshot::default()
        };
        let devs_both: Vec<String> = sources::collect(&hidden_state, &snap_both)
            .into_iter()
            .filter(|e| e.section == Section::Devices)
            .map(|e| e.label)
            .collect();
        assert_eq!(
            devs_both,
            vec!["Other"],
            "{fs}: both mounted keeps Data hidden and ONLY Other visible (show_unmounted={show_unmounted})"
        );
    }
}
