//! Settings > Places "Show only physical devices" (#531): loop and virtual block filtering without extra polling or broken releases.
use super::*;
use crate::ipc::{devices::DeviceAdapter, Adapter};

const MIXED_BLOCKS: &str = r#"{"blockdevices":[
{"name":"nvme0n1","path":"/dev/nvme0n1","type":"disk","size":1000000000,"children":[{"name":"nvme0n1p1","path":"/dev/nvme0n1p1","type":"part","mountpoints":["/"],"fstype":"ext4"}]},
{"name":"loop0","path":"/dev/loop0","type":"loop","size":500000000,"children":[{"name":"loop0p1","path":"/dev/loop0p1","type":"part","label":"ArchISO","mountpoints":["/run/media/u/ArchISO"],"fstype":"iso9660","size":500000000}]},
{"name":"sda1","path":"/dev/sda1","type":"part","label":"Archive","mountpoints":["/media/archive"],"fstype":"ext4","rm":true,"size":1000000},
{"name":"sdb1","path":"/dev/sdb1","type":"part","label":"Vault","mountpoints":[null],"fstype":"crypto_LUKS","size":2000000}
]}"#;

fn started_eject(service: &FakeDevices, path: &str, disk: &str) -> bool {
    service.jobs.borrow().iter().any(|(argv, _, _)| {
        argv.first().map(String::as_str) == Some("sh")
            && argv.iter().any(|arg| arg == path)
            && argv.iter().any(|arg| arg == disk)
    })
}

#[gpui::test]
fn physical_only_hides_loop_devices_immediately_without_extra_polling(cx: &mut TestAppContext) {
    let (shell, service, mut cx) = open("{}", cx);
    service.answer("lsblk", 0, MIXED_BLOCKS);
    service.answer("gio", 0, PHONE);
    frame(&mut cx);
    let jobs_before = service.jobs.borrow().len();

    assert_eq!(
        labels(&shell, &mut cx),
        [
            "Home",
            "Downloads",
            "Trash",
            "testhost",
            "ArchISO",
            "Archive",
            "Vault",
            "Pixel 8"
        ]
    );

    let on = flea::jsondoc::parse(r#"{"places":{"physicalOnly":true}}"#).unwrap();
    shell.update(&mut cx, |shell, cx| shell.rail_state(&on, cx));
    frame(&mut cx);

    assert_eq!(
        labels(&shell, &mut cx),
        [
            "Home",
            "Downloads",
            "Trash",
            "testhost",
            "Archive",
            "Vault",
            "Pixel 8"
        ]
    );
    assert_eq!(
        service.jobs.borrow().len(),
        jobs_before,
        "toggling physicalOnly filters in memory with zero extra polling"
    );

    // Picker rail and IPC device listing follow the same drawn device set.
    let picker_labels: Vec<String> = source(&shell, &mut cx).read_with(&cx, |src, _| {
        src.picker_sections()
            .into_iter()
            .flat_map(|section| section.rows)
            .map(|row| row.label)
            .collect()
    });
    assert_eq!(picker_labels, ["testhost", "Archive", "Vault", "Pixel 8"]);

    let ipc_rows = source(&shell, &mut cx).read_with(&cx, |src, _| {
        DeviceAdapter { source: Some(src) }
            .call("deviceEntries", &[])
            .unwrap()
            .stdout
    });
    assert!(!ipc_rows.contains("ArchISO") && ipc_rows.contains("Archive"));

    // Turning it back off restores the loop image immediately with zero extra polling.
    let off = flea::jsondoc::parse(r#"{"places":{"physicalOnly":false}}"#).unwrap();
    shell.update(&mut cx, |shell, cx| shell.rail_state(&off, cx));
    frame(&mut cx);
    assert_eq!(
        labels(&shell, &mut cx),
        [
            "Home",
            "Downloads",
            "Trash",
            "testhost",
            "ArchISO",
            "Archive",
            "Vault",
            "Pixel 8"
        ]
    );
    assert_eq!(service.jobs.borrow().len(), jobs_before);
}

#[gpui::test]
fn physical_only_filters_launch_seed_and_keeps_cursor_and_unlock_indices_aligned(
    cx: &mut TestAppContext,
) {
    let seed = crate::g2::device_rail::source::seed::Seed {
        listing: MIXED_BLOCKS.into(),
        hostname: "testhost\n".into(),
        witness: None,
    };
    let (shell, _service, mut cx) =
        open_seeded(r#"{"places":{"physicalOnly":true}}"#, Some(seed), cx);
    frame(&mut cx);
    assert_eq!(
        labels(&shell, &mut cx),
        ["Home", "Downloads", "Trash", "testhost", "Archive", "Vault"],
        "frame-one seeded launch omits loop devices when physicalOnly is on"
    );

    // Unlock rail omits the hidden loop device so Vault's index matches its drawn row.
    let unlock = shell.read_with(&cx, |shell, cx| shell.unlock_rail(cx).unwrap());
    let unlock_labels: Vec<&str> = unlock.devices.iter().map(|e| e.label.as_str()).collect();
    assert_eq!(unlock_labels, ["testhost", "Archive", "Vault"]);
}

#[gpui::test]
fn physical_only_clears_vanished_rail_cursor_and_keeps_ctrl_e_release_working(
    cx: &mut TestAppContext,
) {
    let (shell, service, mut cx) = open("{}", cx);
    service.answer("lsblk", 0, MIXED_BLOCKS);
    service.answer("gio", 0, PHONE);
    frame(&mut cx);

    // Park the rail cursor on the last row ("Pixel 8", index 7), then hide ArchISO.
    let last = labels(&shell, &mut cx).len() - 1;
    producer(&shell, &mut cx).update(&mut cx, |producer, cx| producer.set_cursor(last, cx));
    let on = flea::jsondoc::parse(r#"{"places":{"physicalOnly":true}}"#).unwrap();
    shell.update(&mut cx, |shell, cx| shell.rail_state(&on, cx));
    frame(&mut cx);

    let after_labels = labels(&shell, &mut cx);
    let cursor = producer(&shell, &mut cx).read_with(&cx, |producer, _| producer.cursor());
    assert_eq!(
        cursor.and_then(|i| after_labels.get(i).map(String::as_str)),
        Some("Pixel 8"),
        "cursor follows its row identity across the removed loop entry"
    );

    // Cursor directly on the hidden loop row clears to None, matching drive unplug behaviour.
    let off = flea::jsondoc::parse(r#"{"places":{"physicalOnly":false}}"#).unwrap();
    shell.update(&mut cx, |shell, cx| shell.rail_state(&off, cx));
    frame(&mut cx);
    let iso_at = labels(&shell, &mut cx)
        .iter()
        .position(|label| label == "ArchISO")
        .unwrap();
    producer(&shell, &mut cx).update(&mut cx, |producer, cx| producer.set_cursor(iso_at, cx));
    shell.update(&mut cx, |shell, cx| shell.rail_state(&on, cx));
    frame(&mut cx);
    let now_cursor = producer(&shell, &mut cx).read_with(&cx, |producer, _| producer.cursor());
    assert_eq!(
        now_cursor, None,
        "cursor on a vanished loop row clears when hidden"
    );

    // Ctrl+E from a pane inside the hidden loop mount still starts its release job.
    source(&shell, &mut cx).update(&mut cx, |src, cx| {
        src.release("/run/media/u/ArchISO", false, None, false, 0, cx);
    });
    frame(&mut cx);
    assert!(
        started_eject(&service, "/run/media/u/ArchISO", "/dev/loop0"),
        "a hidden loop device stays releasable from its open folder"
    );
}

#[gpui::test]
fn physical_only_keeps_ctrl_e_release_working_when_sidebar_is_hidden(cx: &mut TestAppContext) {
    let (shell, service, mut cx) = open(r#"{"places":{"physicalOnly":true,"rail":"hidden"}}"#, cx);
    assert_eq!(
        service.jobs.borrow().len(),
        0,
        "a hidden sidebar starts no device polling jobs"
    );

    source(&shell, &mut cx).update(&mut cx, |src, cx| {
        src.release("/run/media/u/ArchISO", false, None, false, 0, cx);
    });
    frame(&mut cx);
    service.answer("lsblk", 0, MIXED_BLOCKS);
    frame(&mut cx);

    assert!(
        started_eject(&service, "/run/media/u/ArchISO", "/dev/loop0"),
        "Ctrl+E on a hidden loop mount starts its eject job while the sidebar is hidden"
    );
}

const VIRTUAL_AND_MAPPED_BLOCKS: &str = r#"{"blockdevices":[
{"name":"nvme0n1","path":"/dev/nvme0n1","type":"disk","size":1000000000,"children":[
  {"name":"nvme0n1p1","path":"/dev/nvme0n1p1","type":"part","mountpoints":["/"],"fstype":"ext4"},
  {"name":"nvme0n1p2","path":"/dev/nvme0n1p2","type":"part","fstype":"crypto_LUKS","children":[
    {"name":"vg0-data","path":"/dev/mapper/vg0-data","type":"lvm","label":"NvmeCrypt","mountpoints":["/mnt/nvme-crypt"],"fstype":"ext4"}
  ]}
]},
{"name":"nbd0","path":"/dev/nbd0","type":"disk","size":500000000,"children":[
  {"name":"nbd0p1","path":"/dev/nbd0p1","type":"part","label":"NbdDisk","mountpoints":["/mnt/nbd-disk"],"fstype":"ext4"},
  {"name":"nbd0p2","path":"/dev/nbd0p2","type":"part","fstype":"crypto_LUKS","children":[
    {"name":"luks-nbd","path":"/dev/mapper/luks-nbd","type":"crypt","label":"NbdCrypt","mountpoints":["/mnt/nbd-crypt"],"fstype":"ext4"}
  ]}
]},
{"name":"rbd0","path":"/dev/rbd0","type":"disk","label":"CephVol","mountpoints":["/mnt/ceph"],"fstype":"xfs","size":500000000},
{"name":"zram0","path":"/dev/zram0","type":"disk","label":"RamDisk","mountpoints":["/mnt/zram"],"fstype":"ext4","size":256000000}
]}"#;

#[gpui::test]
fn physical_only_hides_non_loop_virtual_devices_and_keeps_physical_mapped_volumes(
    cx: &mut TestAppContext,
) {
    let (shell, service, mut cx) = open("{}", cx);
    service.answer("lsblk", 0, VIRTUAL_AND_MAPPED_BLOCKS);
    service.answer("gio", 0, PHONE);
    frame(&mut cx);

    assert_eq!(
        labels(&shell, &mut cx),
        [
            "Home",
            "Downloads",
            "Trash",
            "testhost",
            "NvmeCrypt",
            "NbdDisk",
            "NbdCrypt",
            "CephVol",
            "RamDisk",
            "Pixel 8"
        ]
    );

    let on = flea::jsondoc::parse(r#"{"places":{"physicalOnly":true}}"#).unwrap();
    shell.update(&mut cx, |shell, cx| shell.rail_state(&on, cx));
    frame(&mut cx);

    assert_eq!(
        labels(&shell, &mut cx),
        [
            "Home",
            "Downloads",
            "Trash",
            "testhost",
            "NvmeCrypt",
            "Pixel 8"
        ]
    );

    // Ctrl+E from a pane inside a hidden virtual mount still unmounts it cleanly.
    source(&shell, &mut cx).update(&mut cx, |src, cx| {
        src.release("/mnt/nbd-disk", false, None, false, 0, cx);
    });
    frame(&mut cx);
    let unmounted_nbd = service.jobs.borrow().iter().any(|(argv, _, _)| {
        argv.iter().map(String::as_str).collect::<Vec<_>>()
            == ["gio", "mount", "-u", "/mnt/nbd-disk"]
    });
    assert!(
        unmounted_nbd,
        "Ctrl+E on a hidden non-loop virtual mount still runs gio mount -u"
    );
}
