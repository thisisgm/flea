//! GUI device_rail two-loop-image shared-UUID collision and mount-swap regression tests.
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

#[gpui::test]
fn gui_source_loop_mount_swap_keeps_device_key_and_sibling_visible(cx: &mut TestAppContext) {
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
    assert_gui_loop_swap(cx, LOOP0_MOUNTED, LOOP1_MOUNTED, BOTH_MOUNTED);
}

#[gpui::test]
fn gui_source_hybrid_iso_parent_loop_swap_keeps_device_key_and_sibling_visible(
    cx: &mut TestAppContext,
) {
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
    assert_gui_loop_swap(cx, &loop0_mounted, &loop1_mounted, &both_mounted);
}

fn assert_gui_loop_swap(
    cx: &mut TestAppContext,
    loop0_mounted: &str,
    loop1_mounted: &str,
    both_mounted: &str,
) {
    for show_unmounted in [false, true] {
        let initial = parse(&format!(
            r#"{{"places":{{"showUnmounted":{show_unmounted}}}}}"#
        ))
        .unwrap();
        let source = cx.new(|_| Source::new(Rc::new(StaticRunner), Some("host".into()), &initial));
        let key = source.update(cx, |source, _| {
            source.devices.listing = loop0_mounted.into();
            source.devices.rebuild();
            assert_eq!(
                source.devices.entries.len(),
                1,
                "unmounted loop1 stays absent (show_unmounted={show_unmounted})"
            );
            source.hide_key(&source.devices.entries[0]).unwrap()
        });
        assert_eq!(key, "device:/dev/loop0");

        let hidden_state = parse(&format!(
            r#"{{"places":{{"showUnmounted":{show_unmounted},"hiddenDevices":[{{"id":"{key}","label":"Data"}}]}}}}"#
        ))
        .unwrap();
        source.update(cx, |source, cx| {
            source.adopt_state(&hidden_state, cx);
            assert_eq!(source.drawn_devices().count(), 0);

            source.devices.listing = loop1_mounted.into();
            source.devices.rebuild();
            let swapped: Vec<&str> = source.drawn_devices().map(|e| e.device.as_str()).collect();
            assert_eq!(swapped, vec!["/dev/loop1"]);

            source.devices.listing = both_mounted.into();
            source.devices.rebuild();
            let both: Vec<&str> = source.drawn_devices().map(|e| e.device.as_str()).collect();
            assert_eq!(both, vec!["/dev/loop1"]);
        });
    }
}

#[gpui::test]
fn gui_source_cloned_luks_open_child_keeps_device_key_and_sibling_visible(cx: &mut TestAppContext) {
    const SDB_OPEN: &str = concat!(
        r#"{"blockdevices":["#,
        r#"{"name":"sda","path":"/dev/sda","type":"disk","label":"Data","mountpoints":[null],"fstype":"crypto_LUKS","uuid":"shared"},"#,
        r#"{"name":"sdb","path":"/dev/sdb","type":"disk","label":"Other","mountpoints":[null],"fstype":"crypto_LUKS","uuid":"shared","#,
        r#""children":[{"name":"other","path":"/dev/mapper/other","type":"crypt","mountpoints":["/mnt/other"],"fstype":"ext4","uuid":"other-inner"}]}"#,
        r#"]}"#,
    );
    const BOTH_CLOSED: &str = concat!(
        r#"{"blockdevices":["#,
        r#"{"name":"sda","path":"/dev/sda","type":"disk","label":"Data","mountpoints":[null],"fstype":"crypto_LUKS","uuid":"shared"},"#,
        r#"{"name":"sdb","path":"/dev/sdb","type":"disk","label":"Other","mountpoints":[null],"fstype":"crypto_LUKS","uuid":"shared"}"#,
        r#"]}"#,
    );
    const SDA_OPEN: &str = concat!(
        r#"{"blockdevices":["#,
        r#"{"name":"sda","path":"/dev/sda","type":"disk","label":"Data","mountpoints":[null],"fstype":"crypto_LUKS","uuid":"shared","#,
        r#""children":[{"name":"data","path":"/dev/mapper/data","type":"crypt","mountpoints":["/mnt/data"],"fstype":"ext4","uuid":"data-inner"}]},"#,
        r#"{"name":"sdb","path":"/dev/sdb","type":"disk","label":"Other","mountpoints":[null],"fstype":"crypto_LUKS","uuid":"shared"}"#,
        r#"]}"#,
    );

    for show_unmounted in [false, true] {
        let initial = parse(&format!(
            r#"{{"places":{{"showUnmounted":{show_unmounted}}}}}"#
        ))
        .unwrap();
        let source = cx.new(|_| Source::new(Rc::new(StaticRunner), Some("host".into()), &initial));
        let key = source.update(cx, |source, _| {
            source.devices.listing = SDB_OPEN.into();
            source.devices.rebuild();
            let data = source
                .devices
                .entries
                .iter()
                .find(|e| e.device == "/dev/sda")
                .expect("locked Data row");
            source.hide_key(data).unwrap()
        });
        assert_eq!(key, "device:/dev/sda");

        let hidden_state = parse(&format!(
            r#"{{"places":{{"showUnmounted":{show_unmounted},"hiddenDevices":[{{"id":"{key}","label":"Data"}}]}}}}"#
        ))
        .unwrap();
        source.update(cx, |source, cx| {
            source.adopt_state(&hidden_state, cx);
            source.devices.listing = BOTH_CLOSED.into();
            source.devices.rebuild();
            let closed: Vec<&str> = source.drawn_devices().map(|e| e.device.as_str()).collect();
            assert_eq!(closed, vec!["/dev/sdb"]);

            source.devices.listing = SDA_OPEN.into();
            source.devices.rebuild();
            let sda_open: Vec<&str> = source.drawn_devices().map(|e| e.device.as_str()).collect();
            assert!(
                sda_open.contains(&"/dev/sdb"),
                "Other (/dev/sdb) must remain visible when sda mapping opens: {sda_open:?}"
            );
        });
    }
}
