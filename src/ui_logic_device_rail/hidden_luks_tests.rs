//! Cloned crypto_LUKS shared-UUID identity stability tests across open/closed child mappings.
use super::devices::parse_devices;
use super::hidden::{matches_hidden, HiddenDevice};

const LUKS_SDB_OPEN: &str = concat!(
    r#"{"blockdevices":["#,
    r#"{"name":"sda","path":"/dev/sda","type":"disk","label":"Data","mountpoints":[null],"fstype":"crypto_LUKS","uuid":"shared"},"#,
    r#"{"name":"sdb","path":"/dev/sdb","type":"disk","label":"Other","mountpoints":[null],"fstype":"crypto_LUKS","uuid":"shared","#,
    r#""children":[{"name":"other","path":"/dev/mapper/other","type":"crypt","mountpoints":["/mnt/other"],"fstype":"ext4","uuid":"other-inner"}]}"#,
    r#"]}"#,
);

const LUKS_BOTH_CLOSED: &str = concat!(
    r#"{"blockdevices":["#,
    r#"{"name":"sda","path":"/dev/sda","type":"disk","label":"Data","mountpoints":[null],"fstype":"crypto_LUKS","uuid":"shared"},"#,
    r#"{"name":"sdb","path":"/dev/sdb","type":"disk","label":"Other","mountpoints":[null],"fstype":"crypto_LUKS","uuid":"shared"}"#,
    r#"]}"#,
);

const LUKS_SDA_OPEN: &str = concat!(
    r#"{"blockdevices":["#,
    r#"{"name":"sda","path":"/dev/sda","type":"disk","label":"Data","mountpoints":[null],"fstype":"crypto_LUKS","uuid":"shared","#,
    r#""children":[{"name":"data","path":"/dev/mapper/data","type":"crypt","mountpoints":["/mnt/data"],"fstype":"ext4","uuid":"data-inner"}]},"#,
    r#"{"name":"sdb","path":"/dev/sdb","type":"disk","label":"Other","mountpoints":[null],"fstype":"crypto_LUKS","uuid":"shared"}"#,
    r#"]}"#,
);

#[test]
fn cloned_luks_open_child_keeps_device_key_and_sibling_visible() {
    for show_unmounted in [false, true] {
        // 1. sda unmounted locked + sdb open child /dev/mapper/other: hide Data -> device:/dev/sda.
        let initial = parse_devices(LUKS_SDB_OPEN, show_unmounted);
        let data = initial
            .iter()
            .find(|r| r.device == "/dev/sda")
            .expect("locked Data row must be present");
        assert!(
            data.uuid_collides,
            "open crypto_LUKS parent sdb must contribute to shared UUID collision (show_unmounted={show_unmounted})"
        );
        let key = data.hide_key().expect("hide key for Data");
        assert_eq!(key, "device:/dev/sda");

        let hidden = [HiddenDevice {
            id: key,
            label: "Data".into(),
        }];

        // 2. Close sdb mapping (drop children): Data stays hidden and Other is visible.
        let closed = parse_devices(LUKS_BOTH_CLOSED, show_unmounted);
        let shown_closed: Vec<&str> = closed
            .iter()
            .filter(|r| !matches_hidden(r, &hidden))
            .map(|r| r.device.as_str())
            .collect();
        assert_eq!(
            shown_closed,
            vec!["/dev/sdb"],
            "closing sdb must keep Data hidden and Other visible (show_unmounted={show_unmounted})"
        );

        // 3. Open mapping on sda alone: Other remains visible.
        let sda_open = parse_devices(LUKS_SDA_OPEN, show_unmounted);
        let shown_sda_open: Vec<&str> = sda_open
            .iter()
            .filter(|r| !matches_hidden(r, &hidden))
            .map(|r| r.device.as_str())
            .collect();
        assert!(
            shown_sda_open.contains(&"/dev/sdb"),
            "opening sda mapping must keep Other (/dev/sdb) visible: {shown_sda_open:?}"
        );
    }
}
