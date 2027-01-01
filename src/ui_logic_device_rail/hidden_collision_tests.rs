//! Pre-filter shared-UUID identity stability and linear single-pass collision resolution tests.
use super::devices::parse_devices;
use super::hidden::{matches_hidden, HiddenDevice};

#[test]
fn pre_filter_shared_uuid_identity_survives_unmounted_toggle_and_mount_swap() {
    const DATA_MOUNTED: &str = concat!(
        r#"{"blockdevices":["#,
        r#"{"name":"vg-data","path":"/dev/mapper/vg-data","type":"lvm","label":"Data","mountpoints":["/mnt/data"],"fstype":"ext4","uuid":"shared-lvm-uuid"},"#,
        r#"{"name":"vg-other","path":"/dev/mapper/vg-other","type":"lvm","label":"Other","mountpoints":[null],"fstype":"ext4","uuid":"shared-lvm-uuid"}"#,
        r#"]}"#,
    );
    const OTHER_MOUNTED: &str = concat!(
        r#"{"blockdevices":["#,
        r#"{"name":"vg-data","path":"/dev/mapper/vg-data","type":"lvm","label":"Data","mountpoints":[null],"fstype":"ext4","uuid":"shared-lvm-uuid"},"#,
        r#"{"name":"vg-other","path":"/dev/mapper/vg-other","type":"lvm","label":"Other","mountpoints":["/mnt/other"],"fstype":"ext4","uuid":"shared-lvm-uuid"}"#,
        r#"]}"#,
    );

    // With show_unmounted=false, vg-other is filtered out, yet vg-data must still resolve collision -> device:.
    let mounted_only = parse_devices(DATA_MOUNTED, false);
    assert_eq!(mounted_only.len(), 1);
    assert!(mounted_only[0].uuid_collides);
    let key = mounted_only[0].hide_key().unwrap();
    assert_eq!(key, "device:/dev/mapper/vg-data");

    let hidden = [HiddenDevice {
        id: key,
        label: "Data".into(),
    }];
    // Toggling show_unmounted=true keeps vg-data hidden and vg-other visible.
    let with_unmounted = parse_devices(DATA_MOUNTED, true);
    let shown: Vec<&str> = with_unmounted
        .iter()
        .filter(|r| !matches_hidden(r, &hidden))
        .map(|r| r.device.as_str())
        .collect();
    assert_eq!(shown, vec!["/dev/mapper/vg-other"]);

    // Swapping which sibling is mounted with show_unmounted=false never hides vg-other.
    let swapped = parse_devices(OTHER_MOUNTED, false);
    assert_eq!(swapped.len(), 1);
    assert_eq!(swapped[0].device, "/dev/mapper/vg-other");
    assert!(!matches_hidden(&swapped[0], &hidden));
}

#[test]
fn repeated_dm_node_under_two_partitions_and_unmounted_sibling_resolve_cleanly() {
    const REPEATED_DM: &str = concat!(
        r#"{"blockdevices":[{"name":"sdc","path":"/dev/sdc","mountpoints":[null],"type":"disk","children":["#,
        r#"{"name":"sdc1","path":"/dev/sdc1","mountpoints":[null],"type":"part","children":[{"name":"dm-0","path":"/dev/mapper/vg-data","mountpoints":["/mnt/data"],"type":"lvm","fstype":"ext4","uuid":"shared"}]},"#,
        r#"{"name":"sdc2","path":"/dev/sdc2","mountpoints":[null],"type":"part","children":[{"name":"dm-0","path":"/dev/mapper/vg-data","mountpoints":["/mnt/data"],"type":"lvm","fstype":"ext4","uuid":"shared"},"#,
        r#"{"name":"dm-1","path":"/dev/mapper/vg-other","mountpoints":[null],"type":"lvm","fstype":"ext4","uuid":"shared"}]}]}]}"#,
    );
    let rows = parse_devices(REPEATED_DM, false);
    assert_eq!(rows.len(), 1);
    assert!(rows[0].uuid_collides);
    assert_eq!(
        rows[0].hide_key().as_deref(),
        Some("device:/dev/mapper/vg-data")
    );
}

#[test]
fn many_pair_shared_uuid_resolves_in_single_pass_without_false_matches() {
    let mut nodes = Vec::with_capacity(512);
    for pair in 0..256 {
        for side in ["a", "b"] {
            nodes.push(format!(
                r#"{{"name":"vg-{pair}-{side}","path":"/dev/mapper/vg-{pair}-{side}","type":"lvm","label":"Vol{pair}{side}","mountpoints":["/mnt/v-{pair}-{side}"],"fstype":"ext4","uuid":"shared-{pair:04}"}}"#
            ));
        }
    }
    let body = format!(r#"{{"blockdevices":[{}]}}"#, nodes.join(","));
    let rows = parse_devices(&body, false);
    assert_eq!(rows.len(), 512);
    assert!(rows.iter().all(|row| row.uuid_collides));
    assert_eq!(
        rows[0].hide_key().as_deref(),
        Some("device:/dev/mapper/vg-0-a")
    );
    assert_eq!(
        rows[511].hide_key().as_deref(),
        Some("device:/dev/mapper/vg-255-b")
    );
    let hidden = [
        HiddenDevice {
            id: "device:/dev/mapper/vg-128-a".into(),
            label: "Vol128a".into(),
        },
        HiddenDevice {
            id: "uuid:shared-0000".into(),
            label: "Ambiguous".into(),
        },
    ];
    let matched: Vec<&str> = rows
        .iter()
        .filter(|row| matches_hidden(row, &hidden))
        .map(|row| row.device.as_str())
        .collect();
    assert_eq!(matched, vec!["/dev/mapper/vg-128-a"]);
}

#[test]
fn apfs_mount_swap_keeps_device_key_sibling_visible_and_unmounted_apfs_absent() {
    const DATA_MOUNTED: &str = concat!(
        r#"{"blockdevices":["#,
        r#"{"name":"vg-data","path":"/dev/mapper/vg-data","type":"lvm","label":"Data","mountpoints":["/mnt/data"],"fstype":"apfs","uuid":"shared-lvm-uuid"},"#,
        r#"{"name":"vg-other","path":"/dev/mapper/vg-other","type":"lvm","label":"Other","mountpoints":[null],"fstype":"apfs","uuid":"shared-lvm-uuid"}"#,
        r#"]}"#,
    );
    const OTHER_MOUNTED: &str = concat!(
        r#"{"blockdevices":["#,
        r#"{"name":"vg-data","path":"/dev/mapper/vg-data","type":"lvm","label":"Data","mountpoints":[null],"fstype":"apfs","uuid":"shared-lvm-uuid"},"#,
        r#"{"name":"vg-other","path":"/dev/mapper/vg-other","type":"lvm","label":"Other","mountpoints":["/mnt/other"],"fstype":"apfs","uuid":"shared-lvm-uuid"}"#,
        r#"]}"#,
    );
    const BOTH_MOUNTED: &str = concat!(
        r#"{"blockdevices":["#,
        r#"{"name":"vg-data","path":"/dev/mapper/vg-data","type":"lvm","label":"Data","mountpoints":["/mnt/data"],"fstype":"apfs","uuid":"shared-lvm-uuid"},"#,
        r#"{"name":"vg-other","path":"/dev/mapper/vg-other","type":"lvm","label":"Other","mountpoints":["/mnt/other"],"fstype":"apfs","uuid":"shared-lvm-uuid"}"#,
        r#"]}"#,
    );

    // Unmounted APFS stays absent in both showUnmounted modes, yet still participates in identity collision counting.
    for show_unmounted in [false, true] {
        let rows = parse_devices(DATA_MOUNTED, show_unmounted);
        assert_eq!(
            rows.len(),
            1,
            "unmounted APFS must stay absent (show_unmounted={show_unmounted})"
        );
        assert_eq!(rows[0].device, "/dev/mapper/vg-data");
        assert!(rows[0].uuid_collides);
        assert_eq!(
            rows[0].hide_key().as_deref(),
            Some("device:/dev/mapper/vg-data")
        );
    }

    let hidden = [HiddenDevice {
        id: "device:/dev/mapper/vg-data".into(),
        label: "Data".into(),
    }];

    // Swapping mounts keeps Other visible and unmounted APFS Data absent.
    for show_unmounted in [false, true] {
        let swapped = parse_devices(OTHER_MOUNTED, show_unmounted);
        assert_eq!(swapped.len(), 1);
        assert_eq!(swapped[0].device, "/dev/mapper/vg-other");
        assert!(swapped[0].uuid_collides);
        assert!(!matches_hidden(&swapped[0], &hidden));
    }

    // Mounting both keeps Data hidden and Other visible.
    let both = parse_devices(BOTH_MOUNTED, false);
    let shown: Vec<&str> = both
        .iter()
        .filter(|r| !matches_hidden(r, &hidden))
        .map(|r| r.device.as_str())
        .collect();
    assert_eq!(shown, vec!["/dev/mapper/vg-other"]);
}

#[test]
fn system_only_mount_swap_keeps_device_key_and_sibling_visible() {
    const DATA_MOUNTED: &str = concat!(
        r#"{"blockdevices":["#,
        r#"{"name":"vg-data","path":"/dev/mapper/vg-data","type":"lvm","label":"Data","mountpoints":["/mnt/data"],"fstype":"ext4","uuid":"shared-lvm-uuid"},"#,
        r#"{"name":"vg-other","path":"/dev/mapper/vg-other","type":"lvm","label":"Other","mountpoints":["/mnt"],"fstype":"ext4","uuid":"shared-lvm-uuid"}"#,
        r#"]}"#,
    );
    const OTHER_MOUNTED: &str = concat!(
        r#"{"blockdevices":["#,
        r#"{"name":"vg-data","path":"/dev/mapper/vg-data","type":"lvm","label":"Data","mountpoints":["/mnt"],"fstype":"ext4","uuid":"shared-lvm-uuid"},"#,
        r#"{"name":"vg-other","path":"/dev/mapper/vg-other","type":"lvm","label":"Other","mountpoints":["/mnt/other"],"fstype":"ext4","uuid":"shared-lvm-uuid"}"#,
        r#"]}"#,
    );

    for show_unmounted in [false, true] {
        let rows = parse_devices(DATA_MOUNTED, show_unmounted);
        assert_eq!(rows.len(), 1, "system-only /mnt mount stays hidden");
        assert_eq!(rows[0].device, "/dev/mapper/vg-data");
        assert!(rows[0].uuid_collides);
        assert_eq!(
            rows[0].hide_key().as_deref(),
            Some("device:/dev/mapper/vg-data")
        );
    }

    let hidden = [HiddenDevice {
        id: "device:/dev/mapper/vg-data".into(),
        label: "Data".into(),
    }];
    let swapped = parse_devices(OTHER_MOUNTED, false);
    assert_eq!(swapped.len(), 1);
    assert_eq!(swapped[0].device, "/dev/mapper/vg-other");
    assert!(swapped[0].uuid_collides);
    assert!(!matches_hidden(&swapped[0], &hidden));
}

#[test]
fn btrfs_dedupe_preserves_visible_representative_in_both_orders_and_keeps_mounted_preference() {
    const FIXED_FIRST: &str = concat!(
        r#"{"blockdevices":["#,
        r#"{"name":"sda1","type":"part","fstype":"btrfs","uuid":"pool","partuuid":"fixed","mountpoints":[null],"rm":false},"#,
        r#"{"name":"sdb1","type":"part","fstype":"btrfs","uuid":"pool","partuuid":"usb","mountpoints":[null],"rm":true}"#,
        r#"]}"#,
    );
    const USB_FIRST: &str = concat!(
        r#"{"blockdevices":["#,
        r#"{"name":"sdb1","type":"part","fstype":"btrfs","uuid":"pool","partuuid":"usb","mountpoints":[null],"rm":true},"#,
        r#"{"name":"sda1","type":"part","fstype":"btrfs","uuid":"pool","partuuid":"fixed","mountpoints":[null],"rm":false}"#,
        r#"]}"#,
    );

    for (label, body) in [("fixed-first", FIXED_FIRST), ("usb-first", USB_FIRST)] {
        let rows = parse_devices(body, false);
        assert_eq!(
            rows.len(),
            1,
            "{label}: only removable member should be exposed"
        );
        assert_eq!(
            rows[0].device, "/dev/sdb1",
            "{label}: visible path must be /dev/sdb1"
        );
        assert_eq!(
            rows[0].partuuid, "usb",
            "{label}: visible partuuid must be usb"
        );
        assert!(
            rows[0].removable && rows[0].media_removable,
            "{label}: removable flags preserved"
        );
        assert_eq!(
            rows[0].hide_key().as_deref(),
            Some("partuuid:usb"),
            "{label}: hide key must identify visible member"
        );
    }

    // Mounted preference holds when both members are visible in either input order.
    const MOUNTED_SECOND: &str = concat!(
        r#"{"blockdevices":["#,
        r#"{"name":"sdb1","type":"part","fstype":"btrfs","uuid":"pool","partuuid":"usb","mountpoints":[null],"rm":true},"#,
        r#"{"name":"sda1","type":"part","fstype":"btrfs","uuid":"pool","partuuid":"fixed","mountpoints":["/mnt/pool"],"rm":false}"#,
        r#"]}"#,
    );
    let mounted = parse_devices(MOUNTED_SECOND, false);
    assert_eq!(mounted.len(), 1);
    assert_eq!(mounted[0].device, "/dev/sda1");
    assert!(mounted[0].mounted);
}

#[test]
fn loop_mount_swap_keeps_device_key_sibling_visible_and_unmounted_loop_absent() {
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

    // Unmounted loop1 stays absent from display, yet participates in pre-exclusion collision counting.
    for show_unmounted in [false, true] {
        let rows = parse_devices(LOOP0_MOUNTED, show_unmounted);
        assert_eq!(
            rows.len(),
            1,
            "unmounted loop1 must stay absent (show_unmounted={show_unmounted})"
        );
        assert_eq!(rows[0].device, "/dev/loop0");
        assert!(rows[0].uuid_collides);
        assert_eq!(rows[0].hide_key().as_deref(), Some("device:/dev/loop0"));
    }

    let hidden = [HiddenDevice {
        id: "device:/dev/loop0".into(),
        label: "Data".into(),
    }];

    // Unmount loop0, mount loop1 at /mnt/other -> Other remains visible.
    for show_unmounted in [false, true] {
        let swapped = parse_devices(LOOP1_MOUNTED, show_unmounted);
        assert_eq!(swapped.len(), 1);
        assert_eq!(swapped[0].device, "/dev/loop1");
        assert!(swapped[0].uuid_collides);
        assert!(!matches_hidden(&swapped[0], &hidden));
    }

    // Mount both -> Data stays hidden and ONLY Other is visible in both show_unmounted modes.
    for show_unmounted in [false, true] {
        let both = parse_devices(BOTH_MOUNTED, show_unmounted);
        let shown: Vec<&str> = both
            .iter()
            .filter(|r| !matches_hidden(r, &hidden))
            .map(|r| r.device.as_str())
            .collect();
        assert_eq!(shown, vec!["/dev/loop1"]);
    }
}

#[test]
fn btrfs_dedupe_normalizes_mixed_case_and_padded_uuids() {
    const MIXED_CASE_POOL: &str = concat!(
        r#"{"blockdevices":["#,
        r#"{"name":"sda1","type":"part","fstype":"btrfs","uuid":" Pool-UUID ","partuuid":"first","mountpoints":[null],"rm":true},"#,
        r#"{"name":"sdb1","type":"part","fstype":"btrfs","uuid":"pool-uuid","partuuid":"second","mountpoints":["/mnt/pool"],"rm":true}"#,
        r#"]}"#,
    );
    let rows = parse_devices(MIXED_CASE_POOL, true);
    assert_eq!(
        rows.len(),
        1,
        "mixed-case btrfs pool must collapse to 1 row"
    );
    assert_eq!(rows[0].device, "/dev/sdb1");
    assert!(rows[0].mounted);
    assert!(!rows[0].uuid_collides);
}

#[test]
fn hybrid_iso_parent_loop_mount_swap_keeps_device_key_and_sibling_visible() {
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

    let hidden = [HiddenDevice {
        id: "device:/dev/loop0".into(),
        label: "Data".into(),
    }];
    for show_unmounted in [false, true] {
        let rows = parse_devices(&loop0_mounted, show_unmounted);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].device, "/dev/loop0");
        assert!(rows[0].uuid_collides);
        assert_eq!(rows[0].hide_key().as_deref(), Some("device:/dev/loop0"));

        let swapped = parse_devices(&loop1_mounted, show_unmounted);
        assert_eq!(swapped.len(), 1);
        assert_eq!(swapped[0].device, "/dev/loop1");
        assert!(swapped[0].uuid_collides);
        assert!(!matches_hidden(&swapped[0], &hidden));

        let both = parse_devices(&both_mounted, show_unmounted);
        let shown: Vec<&str> = both
            .iter()
            .filter(|r| !matches_hidden(r, &hidden))
            .map(|r| r.device.as_str())
            .collect();
        assert_eq!(shown, vec!["/dev/loop1"]);
    }
}
