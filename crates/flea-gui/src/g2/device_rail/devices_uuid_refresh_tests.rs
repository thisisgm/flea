//! Regression tests for UUID-only device refresh and shared-UUID LVM disambiguation in GUI device_rail.
use super::devices::Devices;
use super::process::{Event, Handle, Job, Outcome, Runner};
use super::source::Source;
use flea::jsondoc::parse;
use gpui::{AppContext, TestAppContext};
use std::rc::Rc;

struct StaticRunner;

impl Runner for StaticRunner {
    fn start(&self, _job: Job) -> Handle {
        let (handle, sender) = Handle::detached();
        let _ = sender.try_send(Event::Exited(Outcome::default()));
        handle
    }
}

fn mapper_listing(uuid: Option<&str>) -> String {
    let uuid_json = match uuid {
        Some(u) => format!(r#""{u}""#),
        None => "null".to_owned(),
    };
    format!(
        r#"{{"blockdevices":[{{"name":"vg-data","path":"/dev/mapper/vg-data","type":"lvm","label":"Data","mountpoints":["/mnt/data"],"fstype":"ext4","uuid":{uuid_json}}}]}}"#
    )
}

#[gpui::test]
fn devices_rebuild_and_drawn_devices_refresh_when_only_uuid_changes(cx: &mut TestAppContext) {
    let state_hide_a =
        parse(r#"{"places":{"hiddenDevices":[{"id":"uuid:aaaa-1111","label":"Data"}]}}"#).unwrap();
    let source = cx.new(|_| Source::new(Rc::new(StaticRunner), Some("host".into()), &state_hide_a));

    source.update(cx, |source, _| {
        source.devices.listing = mapper_listing(Some("aaaa-1111"));
        source.devices.rebuild();
        assert_eq!(source.devices.entries.len(), 1);
        assert_eq!(source.devices.entries[0].uuid, "aaaa-1111");
        assert_eq!(source.drawn_devices().count(), 0, "uuid A is hidden");

        // Replace UUID A -> B with identical path, label, size, fstype.
        let rev_before = source.devices.revision;
        source.devices.listing = mapper_listing(Some("bbbb-2222"));
        source.devices.rebuild();
        assert_eq!(source.devices.revision, rev_before + 1);
        assert_eq!(source.devices.entries[0].uuid, "bbbb-2222");
        assert_eq!(
            source.drawn_devices().count(),
            1,
            "replacement uuid B must appear immediately"
        );

        // Missing UUID -> A hides it again.
        source.devices.listing = mapper_listing(None);
        source.devices.rebuild();
        assert_eq!(source.devices.entries[0].uuid, "");
        assert_eq!(source.drawn_devices().count(), 1);

        source.devices.listing = mapper_listing(Some("aaaa-1111"));
        source.devices.rebuild();
        assert_eq!(source.devices.entries[0].uuid, "aaaa-1111");
        assert_eq!(
            source.drawn_devices().count(),
            0,
            "empty -> hidden uuid A must hide immediately"
        );
    });

    // Reverse direction: hiding B while A is shown, then A -> B hides B.
    let state_hide_b =
        parse(r#"{"places":{"hiddenDevices":[{"id":"uuid:bbbb-2222","label":"Data"}]}}"#).unwrap();
    let mut devices = Devices::new("host");
    devices.listing = mapper_listing(Some("aaaa-1111"));
    devices.rebuild();
    let rev = devices.revision;
    devices.listing = mapper_listing(Some("bbbb-2222"));
    devices.rebuild();
    assert_eq!(devices.revision, rev + 1);
    assert_eq!(devices.entries[0].uuid, "bbbb-2222");
    let hidden_b = flea::ui_logic_device_rail::hidden::hidden_devices(&state_hide_b);
    assert!(flea::ui_logic_device_rail::hidden::matches_hidden(
        &devices.entries[0],
        &hidden_b
    ));
}

#[gpui::test]
fn gui_source_shared_uuid_mapped_volumes_hide_reload_and_show_independently(
    cx: &mut TestAppContext,
) {
    const MAPPED: &str = concat!(
        r#"{"blockdevices":["#,
        r#"{"name":"vg-data","path":"/dev/mapper/vg-data","type":"lvm","label":"Data","mountpoints":["/mnt/data"],"fstype":"ext4","uuid":"shared-lvm-uuid"},"#,
        r#"{"name":"vg-other","path":"/dev/mapper/vg-other","type":"lvm","label":"Other","mountpoints":["/mnt/other"],"fstype":"ext4","uuid":"shared-lvm-uuid"}"#,
        r#"]}"#,
    );
    let empty = parse("{}").unwrap();
    let source = cx.new(|_| Source::new(Rc::new(StaticRunner), Some("host".into()), &empty));
    let key = source.update(cx, |source, _| {
        source.devices.listing = MAPPED.into();
        source.devices.rebuild();
        assert_eq!(source.drawn_devices().count(), 2);
        source.hide_key(&source.devices.entries[0]).unwrap()
    });
    assert_eq!(key, "device:/dev/mapper/vg-data");

    let hide_patch = flea::ui_logic_device_rail::hidden::hide_patch(&empty, &key, "Data").unwrap();
    let after_hide = flea::uistate::patched(&empty, &hide_patch).unwrap();
    source.update(cx, |source, cx| {
        source.adopt_state(&after_hide, cx);
        let drawn: Vec<&str> = source.drawn_devices().map(|e| e.device.as_str()).collect();
        assert_eq!(drawn, vec!["/dev/mapper/vg-other"]);
    });

    // Reload into a fresh Source with the saved state preserves independent hiding.
    let reloaded = cx.new(|_| Source::new(Rc::new(StaticRunner), Some("host".into()), &after_hide));
    reloaded.update(cx, |source, _| {
        source.devices.listing = MAPPED.into();
        source.devices.rebuild();
        let drawn: Vec<&str> = source.drawn_devices().map(|e| e.device.as_str()).collect();
        assert_eq!(drawn, vec!["/dev/mapper/vg-other"]);
    });

    let show_patch = flea::ui_logic_device_rail::hidden::show_patch(&after_hide, &key);
    let after_show = flea::uistate::patched(&after_hide, &show_patch).unwrap();
    reloaded.update(cx, |source, cx| {
        source.adopt_state(&after_show, cx);
        let drawn: Vec<&str> = source.drawn_devices().map(|e| e.device.as_str()).collect();
        assert_eq!(drawn, vec!["/dev/mapper/vg-data", "/dev/mapper/vg-other"]);
    });
}

#[gpui::test]
fn gui_source_shared_uuid_identity_stable_across_unmounted_toggle_and_mount_swap(
    cx: &mut TestAppContext,
) {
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

    let off = parse(r#"{"places":{"showUnmounted":false}}"#).unwrap();
    let source = cx.new(|_| Source::new(Rc::new(StaticRunner), Some("host".into()), &off));
    let key = source.update(cx, |source, _| {
        source.devices.listing = DATA_MOUNTED.into();
        source.devices.rebuild();
        assert_eq!(source.devices.entries.len(), 1);
        source.hide_key(&source.devices.entries[0]).unwrap()
    });
    assert_eq!(key, "device:/dev/mapper/vg-data");

    // Hide vg-data with showUnmounted=false, then switch showUnmounted=true: vg-data stays hidden, vg-other shows.
    let on_hidden = parse(&format!(
        r#"{{"places":{{"showUnmounted":true,"hiddenDevices":[{{"id":"{key}","label":"Data"}}]}}}}"#
    ))
    .unwrap();
    source.update(cx, |source, cx| {
        source.adopt_state(&on_hidden, cx);
        source.devices.rebuild();
        let drawn: Vec<&str> = source.drawn_devices().map(|e| e.device.as_str()).collect();
        assert_eq!(drawn, vec!["/dev/mapper/vg-other"]);
    });

    // Swap mounted sibling with showUnmounted=false: vg-other must NOT be hidden.
    let off_hidden = parse(&format!(
        r#"{{"places":{{"showUnmounted":false,"hiddenDevices":[{{"id":"{key}","label":"Data"}}]}}}}"#
    ))
    .unwrap();
    source.update(cx, |source, cx| {
        source.adopt_state(&off_hidden, cx);
        source.devices.listing = OTHER_MOUNTED.into();
        source.devices.rebuild();
        let drawn: Vec<&str> = source.drawn_devices().map(|e| e.device.as_str()).collect();
        assert_eq!(drawn, vec!["/dev/mapper/vg-other"]);
    });
}

#[gpui::test]
fn gui_source_live_hide_key_rejects_unplugged_or_uuid_replaced_target(cx: &mut TestAppContext) {
    const TWO: &str = concat!(
        r#"{"blockdevices":["#,
        r#"{"name":"vg-data","path":"/dev/mapper/vg-data","type":"lvm","label":"Data","mountpoints":["/mnt/data"],"fstype":"ext4","uuid":"shared-lvm-uuid"},"#,
        r#"{"name":"vg-other","path":"/dev/mapper/vg-other","type":"lvm","label":"Other","mountpoints":["/mnt/other"],"fstype":"ext4","uuid":"shared-lvm-uuid"}"#,
        r#"]}"#,
    );
    const ONLY_OTHER: &str = concat!(
        r#"{"blockdevices":["#,
        r#"{"name":"vg-other","path":"/dev/mapper/vg-other","type":"lvm","label":"Other","mountpoints":["/mnt/other"],"fstype":"ext4","uuid":"shared-lvm-uuid"}"#,
        r#"]}"#,
    );
    const REPLACED_UUID: &str = concat!(
        r#"{"blockdevices":["#,
        r#"{"name":"vg-data","path":"/dev/mapper/vg-data","type":"lvm","label":"Data","mountpoints":["/mnt/data"],"fstype":"ext4","uuid":"brand-new-uuid"},"#,
        r#"{"name":"vg-other","path":"/dev/mapper/vg-other","type":"lvm","label":"Other","mountpoints":["/mnt/other"],"fstype":"ext4","uuid":"shared-lvm-uuid"}"#,
        r#"]}"#,
    );

    let empty = parse("{}").unwrap();
    let source = cx.new(|_| Source::new(Rc::new(StaticRunner), Some("host".into()), &empty));
    let captured = source.update(cx, |source, _| {
        source.devices.listing = TWO.into();
        source.devices.rebuild();
        source.devices.entries[0].clone()
    });
    source.update(cx, |source, _| {
        assert_eq!(
            source.hide_key(&captured).as_deref(),
            Some("device:/dev/mapper/vg-data")
        );
        // Unplug vg-data -> captured target must be rejected.
        source.devices.listing = ONLY_OTHER.into();
        source.devices.rebuild();
        assert_eq!(source.hide_key(&captured), None);
        // Reappear at same path with replaced UUID -> captured target must be rejected.
        source.devices.listing = REPLACED_UUID.into();
        source.devices.rebuild();
        assert_eq!(source.hide_key(&captured), None);
    });
}

#[gpui::test]
fn gui_source_apfs_and_system_mount_swaps_preserve_device_key_and_visibility(
    cx: &mut TestAppContext,
) {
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

    for (name, first, swapped) in [
        ("apfs", APFS_DATA_MOUNTED, APFS_OTHER_MOUNTED),
        ("sys-mnt", SYS_DATA_MOUNTED, SYS_OTHER_MOUNTED),
    ] {
        let on = parse(r#"{"places":{"showUnmounted":true}}"#).unwrap();
        let source = cx.new(|_| Source::new(Rc::new(StaticRunner), Some("host".into()), &on));
        let key = source.update(cx, |source, _| {
            source.devices.listing = first.into();
            source.devices.rebuild();
            assert_eq!(
                source.devices.entries.len(),
                1,
                "{name}: excluded sibling stays absent"
            );
            source.hide_key(&source.devices.entries[0]).unwrap()
        });
        assert_eq!(
            key, "device:/dev/mapper/vg-data",
            "{name}: must save device: key"
        );

        let hidden_state = parse(&format!(
            r#"{{"places":{{"showUnmounted":true,"hiddenDevices":[{{"id":"{key}","label":"Data"}}]}}}}"#
        ))
        .unwrap();
        source.update(cx, |source, cx| {
            source.adopt_state(&hidden_state, cx);
            source.devices.listing = swapped.into();
            source.devices.rebuild();
            let drawn: Vec<&str> = source.drawn_devices().map(|e| e.device.as_str()).collect();
            assert_eq!(
                drawn,
                vec!["/dev/mapper/vg-other"],
                "{name}: Other stays visible after swap"
            );
        });
    }
}

#[gpui::test]
fn gui_btrfs_invisible_first_member_activates_and_hides_visible_usb_member_both_orders(
    cx: &mut TestAppContext,
) {
    use super::devices::{Effect, Proc};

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

    let off = parse(r#"{"places":{"showUnmounted":false}}"#).unwrap();
    for (order, body) in [("fixed-first", FIXED_FIRST), ("usb-first", USB_FIRST)] {
        let source = cx.new(|_| Source::new(Rc::new(StaticRunner), Some("host".into()), &off));
        source.update(cx, |source, _| {
            source.devices.listing = body.into();
            source.devices.rebuild();
            assert_eq!(
                source.devices.entries.len(),
                1,
                "{order}: one visible btrfs row"
            );
            let entry = source.devices.entries[0].clone();
            assert_eq!(
                entry.device, "/dev/sdb1",
                "{order}: visible path must be /dev/sdb1"
            );
            assert_eq!(
                source.hide_key(&entry).as_deref(),
                Some("partuuid:usb"),
                "{order}: hide key must be partuuid:usb"
            );
            let effects = source.devices.activate(0);
            let mount_argv = effects.into_iter().find_map(|effect| match effect {
                Effect::Start(Proc::Mount, job) => Some(job.argv),
                _ => None,
            });
            assert_eq!(
                mount_argv,
                Some(vec![
                    "gio".to_owned(),
                    "mount".to_owned(),
                    "-d".to_owned(),
                    "/dev/sdb1".to_owned(),
                ]),
                "{order}: mount must target /dev/sdb1"
            );
        });
    }
}
