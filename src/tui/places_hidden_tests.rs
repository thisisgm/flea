//! TUI Places hidden-devices tests: pre-lsblk mount flash prevention, lsblk timeout, and shared-UUID LVM disambiguation.
use super::*;
use crate::jsondoc::{self, Json};

#[path = "places_hidden_swap_tests.rs"]
mod swap_tests;
use crate::tui::{
    model::Model,
    render,
    wire::{self, text},
};
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

fn listing_at(wire: &mut wire::Wire, path: PathBuf, settings: &Json) -> Model {
    let mut m = Model::new(path, settings);
    m.columns = 90;
    m.resize_body(render::body_height(24));
    m.open(m.path.clone(), wire).unwrap();
    m.receive(jsondoc::parse(r#"{"t":"listed","n":1}"#).unwrap(), wire)
        .unwrap();
    m.receive(
        jsondoc::parse(r#"{"t":"rows","start":0,"rows":[{"n":"a","d":true}]}"#).unwrap(),
        wire,
    )
    .unwrap();
    wire.send(vec![("c", wire::word("fence"))]).unwrap();
    loop {
        let value = wire
            .events
            .recv_timeout(Duration::from_secs(10))
            .unwrap()
            .unwrap();
        if text(&value, "c") == "fence" {
            break;
        }
    }
    m
}

fn attach_probe(m: &mut Model) -> mpsc::Sender<probe::ProbeUpdate> {
    let (tx, rx) = mpsc::channel();
    m.places.open.as_mut().unwrap().probe = Some(probe::Probe::from_receiver(rx));
    tx
}

fn device_labels(m: &Model) -> Vec<String> {
    m.places
        .picker()
        .unwrap()
        .entries
        .iter()
        .filter(|e| e.section == Section::Devices)
        .map(|e| e.label.clone())
        .collect()
}

fn device_paths(m: &Model) -> Vec<PathBuf> {
    m.places
        .picker()
        .unwrap()
        .entries
        .iter()
        .filter(|e| e.section == Section::Devices)
        .filter_map(|e| match &e.target {
            Target::Path(p) => Some(p.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn tui_split_probe_never_flashes_partuuid_or_uuid_hidden_mount_before_lsblk_or_on_timeout() {
    let home = Snapshot::immediate()
        .home
        .unwrap_or_else(|| PathBuf::from("/home/gm"));
    let mountinfo = concat!(
        "22 1 254:0 / / rw - ext4 /dev/nvme0n1p5 rw\n",
        "41 22 8:1 / /run/media/gm/WorkSSD rw - ext4 /dev/sda1 rw\n",
        "42 22 8:2 / /run/media/gm/Media rw - exfat /dev/sda2 rw\n",
        "43 22 0:99 / /mnt/virtio-share rw - 9p hostshare rw\n",
    );
    let lsblk = concat!(
        r#"{"blockdevices":["#,
        r#"{"name":"nvme0n1","path":"/dev/nvme0n1","type":"disk","children":["#,
        r#"{"name":"nvme0n1p5","path":"/dev/nvme0n1p5","type":"part","mountpoints":["/"],"fstype":"ext4"}"#,
        r#"]},"#,
        r#"{"name":"sda1","path":"/dev/sda1","type":"part","label":"WorkSSD","mountpoints":["/run/media/gm/WorkSSD"],"fstype":"ext4","partuuid":"aaaa1111-2222-3333-4444-555566667777","uuid":"1111-aaaa"},"#,
        r#"{"name":"sda2","path":"/dev/sda2","type":"part","label":"Media","mountpoints":["/run/media/gm/Media"],"fstype":"exfat","partuuid":"bbbb1111-2222-3333-4444-555566667777","uuid":"2222-bbbb"}"#,
        r#"]}"#,
    );

    for hidden_id in [
        "partuuid:aaaa1111-2222-3333-4444-555566667777",
        "uuid:1111-aaaa",
    ] {
        let settings = jsondoc::parse(&format!(
            r#"{{"places":{{"hiddenDevices":[{{"id":"{hidden_id}","label":"WorkSSD"}}]}}}}"#
        ))
        .unwrap();
        let (mut wire, reader) = wire::echo_wire();
        let mut m = listing_at(&mut wire, home.clone(), &settings);
        open(&mut m);
        let tx = attach_probe(&mut m);

        // Stage 1: mountinfo arrives first with empty lsblk.
        let stage1 = Snapshot {
            home: Some(home.clone()),
            mountinfo: mountinfo.into(),
            lsblk: String::new(),
            ..Snapshot::default()
        };
        tx.send(probe::ProbeUpdate {
            settings_json: None,
            snap: stage1.clone(),
        })
        .unwrap();
        poll(&mut m);

        let stage1_paths = device_paths(&m);
        assert!(
            stage1_paths.contains(&PathBuf::from("/")),
            "{hidden_id}: root stays visible during stage 1"
        );
        assert!(
            stage1_paths.contains(&PathBuf::from("/mnt/virtio-share")),
            "{hidden_id}: unrelated non-/dev mount stays visible during stage 1"
        );
        assert!(
            !stage1_paths.contains(&PathBuf::from("/run/media/gm/WorkSSD")),
            "{hidden_id}: hidden mount must NOT flash before lsblk resolves: {stage1_paths:?}"
        );

        // Stage 2a: lsblk arrives -> WorkSSD remains hidden, Media appears.
        tx.send(probe::ProbeUpdate {
            settings_json: None,
            snap: Snapshot {
                lsblk: lsblk.into(),
                ..stage1.clone()
            },
        })
        .unwrap();
        poll(&mut m);
        let stage2_labels = device_labels(&m);
        assert!(!stage2_labels.contains(&"WorkSSD".to_string()));
        assert!(stage2_labels.contains(&"Media".to_string()));

        // Stage 2b: lsblk timeout/failure (empty lsblk on final update + channel close) never leaks WorkSSD.
        let mut m_fail = listing_at(&mut wire, home.clone(), &settings);
        open(&mut m_fail);
        let tx_fail = attach_probe(&mut m_fail);
        tx_fail
            .send(probe::ProbeUpdate {
                settings_json: None,
                snap: stage1.clone(),
            })
            .unwrap();
        tx_fail
            .send(probe::ProbeUpdate {
                settings_json: None,
                snap: stage1,
            })
            .unwrap();
        drop(tx_fail);
        poll(&mut m_fail);
        let fail_paths = device_paths(&m_fail);
        assert!(fail_paths.contains(&PathBuf::from("/")));
        assert!(fail_paths.contains(&PathBuf::from("/mnt/virtio-share")));
        assert!(
            !fail_paths.contains(&PathBuf::from("/run/media/gm/WorkSSD")),
            "{hidden_id}: lsblk failure must never leak hidden mount"
        );

        wire::finish(wire, reader);
    }
}

#[test]
fn tui_places_shared_uuid_mapped_volumes_hide_reload_and_show_independently() {
    let lsblk = concat!(
        r#"{"blockdevices":["#,
        r#"{"name":"vg-data","path":"/dev/mapper/vg-data","type":"lvm","label":"Data","mountpoints":["/mnt/data"],"fstype":"ext4","uuid":"shared-lvm-uuid"},"#,
        r#"{"name":"vg-other","path":"/dev/mapper/vg-other","type":"lvm","label":"Other","mountpoints":["/mnt/other"],"fstype":"ext4","uuid":"shared-lvm-uuid"}"#,
        r#"]}"#,
    );
    let snap = Snapshot {
        mountinfo: concat!(
            "41 1 254:1 / /mnt/data rw - ext4 /dev/mapper/vg-data rw\n",
            "42 1 254:2 / /mnt/other rw - ext4 /dev/mapper/vg-other rw\n",
        )
        .into(),
        lsblk: lsblk.into(),
        ..Snapshot::default()
    };
    let parsed = flea::ui_logic_device_rail::devices::parse_devices(lsblk, false);
    let data_key = parsed[0].hide_key().unwrap();
    assert_eq!(data_key, "device:/dev/mapper/vg-data");

    let empty = flea::jsondoc::parse("{}").unwrap();
    let hide = flea::ui_logic_device_rail::hidden::hide_patch(&empty, &data_key, "Data").unwrap();
    let hidden_state = flea::uistate::patched(&empty, &hide).unwrap();
    let hidden_entries = sources::collect(&hidden_state, &snap);
    let devs_hidden: Vec<&str> = hidden_entries
        .iter()
        .filter(|e| e.section == Section::Devices)
        .map(|e| e.label.as_str())
        .collect();
    assert_eq!(devs_hidden, vec!["Other"]);

    let show = flea::ui_logic_device_rail::hidden::show_patch(&hidden_state, &data_key);
    let restored_state = flea::uistate::patched(&hidden_state, &show).unwrap();
    let restored_entries = sources::collect(&restored_state, &snap);
    let devs_restored: Vec<&str> = restored_entries
        .iter()
        .filter(|e| e.section == Section::Devices)
        .map(|e| e.label.as_str())
        .collect();
    assert_eq!(devs_restored, vec!["Data", "Other"]);
}

#[test]
fn tui_shared_uuid_unmounted_sibling_and_mount_swap_keep_sibling_visible() {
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

    let parsed = flea::ui_logic_device_rail::devices::parse_devices(DATA_MOUNTED, false);
    let data_key = parsed[0].hide_key().unwrap();
    assert_eq!(data_key, "device:/dev/mapper/vg-data");

    let empty = flea::jsondoc::parse("{}").unwrap();
    let hide = flea::ui_logic_device_rail::hidden::hide_patch(&empty, &data_key, "Data").unwrap();
    let hidden_state = flea::uistate::patched(&empty, &hide).unwrap();

    let snap_data = Snapshot {
        mountinfo: "41 1 254:1 / /mnt/data rw - ext4 /dev/mapper/vg-data rw\n".into(),
        lsblk: DATA_MOUNTED.into(),
        ..Snapshot::default()
    };
    let devs_data: Vec<&str> = sources::collect(&hidden_state, &snap_data)
        .into_iter()
        .filter(|e| e.section == Section::Devices)
        .map(|e| if e.label == "Data" { "Data" } else { "Other" })
        .collect();
    assert!(devs_data.is_empty(), "vg-data stays hidden in TUI");

    let snap_other = Snapshot {
        mountinfo: "42 1 254:2 / /mnt/other rw - ext4 /dev/mapper/vg-other rw\n".into(),
        lsblk: OTHER_MOUNTED.into(),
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
        "swapped sibling stays visible in TUI"
    );
}

#[test]
fn tui_device_fallback_defers_dm_alias_before_lsblk_and_on_timeout() {
    let home = Snapshot::immediate()
        .home
        .unwrap_or_else(|| PathBuf::from("/home/gm"));
    // mountinfo spells /dev/mapper/vg-data as /dev/dm-0 (maj:min 254:1).
    let mountinfo = concat!(
        "22 1 254:0 / / rw - ext4 /dev/nvme0n1p5 rw\n",
        "41 22 254:1 / /mnt/data rw - ext4 /dev/dm-0 rw\n",
        "42 22 254:2 / /mnt/other rw - ext4 /dev/dm-1 rw\n",
        "43 22 0:99 / /mnt/virtio-share rw - 9p hostshare rw\n",
    );
    let lsblk = concat!(
        r#"{"blockdevices":["#,
        r#"{"name":"nvme0n1","path":"/dev/nvme0n1","type":"disk","children":["#,
        r#"{"name":"nvme0n1p5","path":"/dev/nvme0n1p5","type":"part","mountpoints":["/"],"fstype":"ext4"}"#,
        r#"]},"#,
        r#"{"name":"vg-data","path":"/dev/mapper/vg-data","type":"lvm","label":"Data","mountpoints":["/mnt/data"],"fstype":"ext4","uuid":"shared-lvm-uuid"},"#,
        r#"{"name":"vg-other","path":"/dev/mapper/vg-other","type":"lvm","label":"Other","mountpoints":["/mnt/other"],"fstype":"ext4","uuid":"shared-lvm-uuid"}"#,
        r#"]}"#,
    );
    let settings = jsondoc::parse(
        r#"{"places":{"hiddenDevices":[{"id":"device:/dev/mapper/vg-data","label":"Data"}]}}"#,
    )
    .unwrap();
    let (mut wire, reader) = wire::echo_wire();
    let mut m = listing_at(&mut wire, home.clone(), &settings);
    open(&mut m);
    let tx = attach_probe(&mut m);

    let stage1 = Snapshot {
        home: Some(home.clone()),
        mountinfo: mountinfo.into(),
        lsblk: String::new(),
        ..Snapshot::default()
    };
    tx.send(probe::ProbeUpdate {
        settings_json: None,
        snap: stage1.clone(),
    })
    .unwrap();
    poll(&mut m);
    let stage1_paths = device_paths(&m);
    assert!(stage1_paths.contains(&PathBuf::from("/")));
    assert!(stage1_paths.contains(&PathBuf::from("/mnt/virtio-share")));
    assert!(
        !stage1_paths.contains(&PathBuf::from("/mnt/data")),
        "device:/dev/mapper/vg-data must not flash via /dev/dm-0 alias before lsblk: {stage1_paths:?}"
    );

    // Stage 2a: lsblk finishes -> Data stays hidden, Other appears.
    tx.send(probe::ProbeUpdate {
        settings_json: None,
        snap: Snapshot {
            lsblk: lsblk.into(),
            ..stage1.clone()
        },
    })
    .unwrap();
    poll(&mut m);
    let labels = device_labels(&m);
    assert!(!labels.contains(&"Data".to_string()));
    assert!(labels.contains(&"Other".to_string()));

    // Stage 2b: lsblk fails/times out with empty output -> /dev/dm-0 never leaks.
    let mut m_fail = listing_at(&mut wire, home, &settings);
    open(&mut m_fail);
    let tx_fail = attach_probe(&mut m_fail);
    tx_fail
        .send(probe::ProbeUpdate {
            settings_json: None,
            snap: stage1.clone(),
        })
        .unwrap();
    tx_fail
        .send(probe::ProbeUpdate {
            settings_json: None,
            snap: stage1,
        })
        .unwrap();
    drop(tx_fail);
    poll(&mut m_fail);
    let fail_paths = device_paths(&m_fail);
    assert!(fail_paths.contains(&PathBuf::from("/")));
    assert!(fail_paths.contains(&PathBuf::from("/mnt/virtio-share")));
    assert!(
        !fail_paths.contains(&PathBuf::from("/mnt/data")),
        "empty lsblk timeout must never leak /dev/dm-0 alias for device:/dev/mapper/vg-data"
    );
    wire::finish(wire, reader);
}
