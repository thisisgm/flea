//! Settings > Places "Show only physical devices": which known devices the DEVICES section draws (#531).
use super::RailEntry;
use crate::jsondoc::Json;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DeviceScope {
    /// Every device, mounted disk images and virtual block devices included.
    #[default]
    All,
    /// Loop and non-loop virtual block devices stay off the rail; physical drives and their mapped volumes stay visible.
    Physical,
}

impl DeviceScope {
    /// The stored scope; an absent `places.physicalOnly` reads All.
    pub fn stored(state: &Json) -> Self {
        let only = state
            .get("places")
            .and_then(|places| places.get("physicalOnly"));
        if only.and_then(Json::as_bool) == Some(true) {
            Self::Physical
        } else {
            Self::All
        }
    }

    pub fn draws(self, entry: &RailEntry) -> bool {
        self == Self::All || entry.origin.is_physical()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jsondoc::parse;
    use crate::ui_logic_device_rail::devices::parse_devices;
    use crate::ui_logic_device_rail::DeviceOrigin;

    #[test]
    fn only_a_stored_true_asks_for_physical_devices() {
        for (state, scope) in [
            ("{}", DeviceScope::All),
            (r#"{"places":{}}"#, DeviceScope::All),
            (r#"{"places":{"physicalOnly":false}}"#, DeviceScope::All),
            (r#"{"places":{"physicalOnly":"true"}}"#, DeviceScope::All),
            (r#"{"places":{"physicalOnly":true}}"#, DeviceScope::Physical),
        ] {
            assert_eq!(
                DeviceScope::stored(&parse(state).unwrap()),
                scope,
                "{state}"
            );
        }
    }

    #[test]
    fn physical_hides_loop_and_virtual_entries_and_keeps_physical() {
        let loop_img = RailEntry {
            origin: DeviceOrigin::Loop,
            ..RailEntry::default()
        };
        let virtual_dev = RailEntry {
            origin: DeviceOrigin::Virtual,
            ..RailEntry::default()
        };
        let drive = RailEntry::default();
        assert!(
            DeviceScope::All.draws(&loop_img)
                && DeviceScope::All.draws(&virtual_dev)
                && DeviceScope::All.draws(&drive)
        );
        assert!(
            !DeviceScope::Physical.draws(&loop_img)
                && !DeviceScope::Physical.draws(&virtual_dev)
                && DeviceScope::Physical.draws(&drive)
        );
    }

    fn drawn_labels(listing: &str, scope: DeviceScope) -> Vec<String> {
        parse_devices(listing, false)
            .into_iter()
            .filter(|entry| scope.draws(entry))
            .map(|entry| entry.label)
            .collect()
    }

    #[test]
    fn physical_scope_hides_mounted_non_loop_virtual_devices_and_shows_them_under_all() {
        let listing = concat!(
            r#"{"blockdevices":["#,
            r#"{"name":"nvme0n1","path":"/dev/nvme0n1","type":"disk","size":256000000000,"children":["#,
            r#"{"name":"nvme0n1p1","path":"/dev/nvme0n1p1","type":"part","mountpoints":["/"],"fstype":"ext4"}"#,
            r#"]},"#,
            r#"{"name":"nbd0","path":"/dev/nbd0","type":"disk","size":4000000000,"children":["#,
            r#"{"name":"nbd0p1","path":"/dev/nbd0p1","type":"part","label":"VMImage","mountpoints":["/mnt/vm"],"fstype":"ext4"}"#,
            r#"]},"#,
            r#"{"name":"rbd0","path":"/dev/rbd0","type":"disk","label":"CephVol","mountpoints":["/mnt/ceph"],"fstype":"xfs","size":8000000000},"#,
            r#"{"name":"zram0","path":"/dev/zram0","type":"disk","label":"RamDisk","mountpoints":["/mnt/zram"],"fstype":"ext4","size":2000000000},"#,
            r#"{"name":"ram0","path":"/dev/ram0","type":"disk","label":"BrdVol","mountpoints":["/mnt/ram0"],"fstype":"ext4","size":512000000},"#,
            r#"{"name":"ublkb0","path":"/dev/ublkb0","type":"disk","label":"UblkVol","mountpoints":["/mnt/ublk"],"fstype":"ext4","size":512000000},"#,
            r#"{"name":"aoe0.0","path":"/dev/etherd/e0.0","type":"disk","label":"AoeVol","mountpoints":["/mnt/aoe"],"fstype":"ext4","size":512000000},"#,
            r#"{"name":"drbd0","path":"/dev/drbd0","type":"disk","label":"DrbdVol","mountpoints":["/mnt/drbd"],"fstype":"ext4","size":512000000},"#,
            r#"{"name":"sda","path":"/dev/sda","type":"disk","rm":true,"children":["#,
            r#"{"name":"sda1","path":"/dev/sda1","type":"part","label":"UsbStick","mountpoints":["/run/media/u/UsbStick"],"fstype":"vfat","rm":true}"#,
            r#"]}"#,
            r#"]}"#,
        );
        let rows = parse_devices(listing, false);
        for label in ["VMImage", "CephVol", "RamDisk", "BrdVol", "UblkVol", "AoeVol", "DrbdVol"] {
            let row = rows.iter().find(|e| e.label == label).expect(label);
            assert_eq!(row.origin, DeviceOrigin::Virtual, "{label} is virtual");
            assert!(!row.origin.is_loop(), "{label} is not a loop device");
        }
        assert_eq!(
            drawn_labels(listing, DeviceScope::All),
            [
                "nvme0n1", "VMImage", "CephVol", "RamDisk", "BrdVol", "UblkVol", "AoeVol",
                "DrbdVol", "UsbStick",
            ]
        );
        assert_eq!(
            drawn_labels(listing, DeviceScope::Physical),
            ["nvme0n1", "UsbStick"]
        );
    }

    #[test]
    fn physical_scope_hides_mapped_children_of_virtual_devices_and_keeps_physical_mapped_volumes() {
        let listing = concat!(
            r#"{"blockdevices":["#,
            r#"{"name":"nvme0n1","path":"/dev/nvme0n1","type":"disk","size":512000000000,"children":["#,
            r#"{"name":"nvme0n1p1","path":"/dev/nvme0n1p1","type":"part","mountpoints":["/"],"fstype":"ext4"},"#,
            r#"{"name":"nvme0n1p2","path":"/dev/nvme0n1p2","type":"part","fstype":"crypto_LUKS","children":["#,
            r#"{"name":"rampage","path":"/dev/mapper/rampage","type":"crypt","fstype":"LVM2_member","children":["#,
            r#"{"name":"vg0-data","path":"/dev/mapper/vg0-data","type":"lvm","label":"NvmeData","mountpoints":["/mnt/nvme-data"],"fstype":"ext4"}"#,
            r#"]}"#,
            r#"]}"#,
            r#"]},"#,
            r#"{"name":"sda","path":"/dev/sda","type":"disk","rm":true,"children":["#,
            r#"{"name":"sda1","path":"/dev/sda1","type":"part","fstype":"crypto_LUKS","label":"UsbVault","rm":true,"children":["#,
            r#"{"name":"luks-usb","path":"/dev/mapper/luks-usb","type":"crypt","label":"UsbVaultInner","mountpoints":["/run/media/u/UsbVault"],"fstype":"ext4"}"#,
            r#"]},"#,
            r#"{"name":"sda2","path":"/dev/sda2","type":"part","fstype":"linux_raid_member","children":["#,
            r#"{"name":"md0","path":"/dev/md0","type":"raid1","label":"RaidPool","mountpoints":["/mnt/raid"],"fstype":"ext4"}"#,
            r#"]}"#,
            r#"]},"#,
            r#"{"name":"nbd0","path":"/dev/nbd0","type":"disk","size":8000000000,"children":["#,
            r#"{"name":"nbd0p1","path":"/dev/nbd0p1","type":"part","fstype":"crypto_LUKS","children":["#,
            r#"{"name":"luks-nbd","path":"/dev/mapper/luks-nbd","type":"crypt","label":"NbdCrypt","mountpoints":["/mnt/nbd-crypt"],"fstype":"ext4"}"#,
            r#"]},"#,
            r#"{"name":"nbd0p2","path":"/dev/nbd0p2","type":"part","fstype":"LVM2_member","children":["#,
            r#"{"name":"vg_vm-root","path":"/dev/mapper/vg_vm-root","type":"lvm","label":"NbdLvm","mountpoints":["/mnt/nbd-lvm"],"fstype":"ext4"}"#,
            r#"]},"#,
            r#"{"name":"dm-9","path":"/dev/dm-9","type":"dm","label":"NbdDm","mountpoints":["/mnt/nbd-dm"],"fstype":"ext4"}"#,
            r#"]},"#,
            r#"{"name":"loop0","path":"/dev/loop0","type":"loop","children":["#,
            r#"{"name":"loop0p1","path":"/dev/loop0p1","type":"part","fstype":"crypto_LUKS","children":["#,
            r#"{"name":"luks-loop","path":"/dev/mapper/luks-loop","type":"crypt","label":"LoopCrypt","mountpoints":["/mnt/loop-crypt"],"fstype":"ext4"}"#,
            r#"]}"#,
            r#"]}"#,
            r#"]}"#,
        );
        assert_eq!(
            drawn_labels(listing, DeviceScope::All),
            [
                "nvme0n1",
                "NvmeData",
                "UsbVault",
                "RaidPool",
                "NbdCrypt",
                "NbdLvm",
                "NbdDm",
                "LoopCrypt",
            ]
        );
        assert_eq!(
            drawn_labels(listing, DeviceScope::Physical),
            ["nvme0n1", "NvmeData", "UsbVault", "RaidPool"]
        );
    }
    #[test]
    fn physical_scope_keeps_physical_mapper_named_like_virtual_device() {
        let json = r#"{"blockdevices":[{"name":"nvme0n1","path":"/dev/nvme0n1","type":"disk","children":[{"name":"nvme0n1p2","path":"/dev/nvme0n1p2","type":"part","children":[{"name":"nbd0-data","path":"/dev/mapper/nbd0-data","type":"lvm","label":"Data","mountpoints":["/mnt/nbd0-data"],"fstype":"ext4"}]}]}]}"#;
        let entries = parse_devices(json, false);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].origin, DeviceOrigin::Physical);
        assert!(DeviceScope::Physical.draws(&entries[0]));
    }
}
