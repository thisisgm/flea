//! The DEVICES half of the rail: one lsblk listing turned into disk and volume rows.
#[path = "devices_tables.rs"]
mod tables;

use super::encrypted::{cannot_unlock, is_container};
use super::lsblk::{
    bytes, children, device_path, has, is_true, mount_of, mountpoints, parse_hex, parse_nodes,
    raw_name, text,
};
use super::{DeviceOrigin, Group, Kind, RailEntry};
use crate::jsondoc::Json;
use tables::{GPT_HIDDEN, MBR_HIDDEN, RECOVERY_LABELS, SYSTEM_EXACT};

/// The lsblk call whose columns every reader here expects.
pub const LSBLK_ARGV: &[&str] = &[
    "lsblk",
    "--bytes",
    "--json",
    "-o",
    "NAME,PATH,LABEL,MOUNTPOINTS,FSROOTS,RM,RO,TRAN,SIZE,TYPE,MODEL,FSTYPE,FSVER,PARTTYPENAME,PARTTYPE,PTTYPE,PARTN,UUID,PARTUUID",
];

/// One disk row for the disk carrying /, then a volume row per browsable volume; an unparsable body is no rows.
pub fn parse_devices(body: &str, unmounted: bool) -> Vec<RailEntry> {
    let Some(nodes) = parse_nodes(body) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut identities = Vec::new();
    if let Some(system) = nodes.iter().find(|n| has(n, "name") && holds_root(n)) {
        out.push(RailEntry {
            kind: Kind::Disk,
            group: Group::Device,
            label: raw_name(system),
            device: device_path(system),
            path: "/".into(),
            mounted: true,
            size: bytes(system),
            glyph: "drive".into(),
            ..RailEntry::default()
        });
    }
    for node in &nodes {
        if !has(node, "name") {
            continue;
        }
        let walk = Walk {
            unmounted,
            removable_disk: unpluggable(node),
            holder: "",
            origin: DeviceOrigin::Physical,
            display: !is_pseudo(node),
        };
        collect_volumes(
            std::slice::from_ref(node),
            "",
            false,
            &mut out,
            &mut identities,
            &walk,
        );
    }
    let mut entries = dedupe(out);
    super::hidden::resolve_collisions_with_identities(&mut entries, &identities);
    entries
}

const VIRTUAL_BLOCK_PREFIXES: &[&str] = &["nbd", "rbd", "zram", "ram", "ublkb", "aoe", "drbd"];

fn numbered(name: &str, prefix: &str) -> bool {
    name.strip_prefix(prefix)
        .and_then(|rest| rest.as_bytes().first())
        .is_some_and(u8::is_ascii_digit)
}

fn is_virtual_block(name: &str, path: &str) -> bool {
    let dev_name = path.strip_prefix("/dev/").unwrap_or("");
    let has_prefix = |s: &str| {
        VIRTUAL_BLOCK_PREFIXES
            .iter()
            .any(|prefix| numbered(s, prefix))
    };
    has_prefix(name)
        || has_prefix(dev_name)
        || name.starts_with("etherd/")
        || name.starts_with("etherd!")
        || path.starts_with("/dev/etherd/")
}

fn node_origin(n: &Json, parent: DeviceOrigin) -> DeviceOrigin {
    if !parent.is_physical() {
        return parent;
    }
    let path = device_path(n);
    if path.starts_with("/dev/mapper/")
        || matches!(text(n, "type").as_str(), "crypt" | "lvm" | "dm")
    {
        return DeviceOrigin::Physical;
    }
    let name = text(n, "name");
    if numbered(&name, "loop") {
        return DeviceOrigin::Loop;
    }
    if is_virtual_block(&name, &path) {
        return DeviceOrigin::Virtual;
    }
    DeviceOrigin::Physical
}

/// zram and loop devices count only while the node or a child is mounted.
pub fn is_pseudo(node: &Json) -> bool {
    let name = text(node, "name");
    (numbered(&name, "zram") || numbered(&name, "loop")) && !holds_mount(node)
}

fn holds_mount(node: &Json) -> bool {
    !mount_of(node).is_empty() || children(node).iter().any(holds_mount)
}

/// Whether / is mounted on this node or anything under it.
pub fn holds_root(node: &Json) -> bool {
    mountpoints(node).iter().any(|p| p == "/") || children(node).iter().any(holds_root)
}

struct Walk<'a> {
    unmounted: bool,
    removable_disk: bool,
    holder: &'a str,
    origin: DeviceOrigin,
    display: bool,
}

fn collect_volumes(
    nodes: &[Json],
    model: &str,
    unplugs: bool,
    out: &mut Vec<RailEntry>,
    identities: &mut Vec<super::hidden::VolumeIdentity>,
    walk: &Walk,
) {
    for n in nodes {
        let kids = children(n);
        let own = if has(n, "model") {
            text(n, "model")
        } else {
            model.to_string()
        };
        let pulls = unpluggable(n) || (unplugs && text(n, "type") == "part");
        let origin = node_origin(n, walk.origin);
        let mounted = !mount_of(n).is_empty();
        let windows_data = text(n, "fstype").to_lowercase() == "ntfs";
        let browsable_node = browsable(n);
        let browsable_non_loop = browsable_node && !origin.is_loop();
        let locked = is_locked_node(n);
        let eligible = pulls || mounted || browsable_node || locked;
        let visible =
            pulls || mounted || ((walk.unmounted || windows_data) && browsable_non_loop) || locked;
        if has(n, "name") {
            let (uuid, partuuid) = (text(n, "uuid"), text(n, "partuuid"));
            if !uuid.is_empty() || !partuuid.is_empty() {
                identities.push(super::hidden::VolumeIdentity {
                    device: device_path(n),
                    fstype: text(n, "fstype"),
                    uuid,
                    partuuid,
                });
            }
            let emit = !holds_root(n) && eligible && (kids.is_empty() || mounted);
            if emit && walk.display && !hidden(n) && visible {
                out.push(volume_row(
                    n,
                    &own,
                    pulls,
                    walk.removable_disk,
                    walk.holder,
                    origin,
                ));
            }
        }
        let holder = container_name(n);
        let next = Walk {
            unmounted: walk.unmounted,
            removable_disk: walk.removable_disk || unpluggable(n),
            holder: &holder,
            origin,
            display: walk.display,
        };
        collect_volumes(kids, &own, pulls, out, identities, &next);
    }
}

/// A leaf udisks hides is no row in any branch: no filesystem, a member, firmware, recovery or system-only.
pub fn hidden(n: &Json) -> bool {
    let fs = text(n, "fstype").to_lowercase();
    if mount_of(n).is_empty() && (fs.is_empty() || fs == "apfs") {
        return true;
    }
    if fs == "swap" || fs.ends_with("_member") || fs == "bcache" || fs == "ceph" || fs == "drbd" {
        return true;
    }
    if is_container(&fs) {
        return false;
    }
    (is_firmware_part(n) && !is_isohybrid_keep(n))
        || is_recovery_label(n)
        || is_system_mount_only(n)
        || is_snap_mount_only(n)
}

/// An installed snap is a package snapd mounts read-only from a loop device: no drive, and nothing to eject.
fn is_snap_mount_only(n: &Json) -> bool {
    let snap = |p: &String| p.starts_with("/snap/") || p.starts_with("/var/lib/snapd/snap/");
    let points: Vec<String> = mountpoints(n)
        .into_iter()
        .filter(|p| p.starts_with('/'))
        .collect();
    text(n, "fstype") == "squashfs" && !points.is_empty() && points.iter().all(snap)
}

fn is_firmware_part(n: &Json) -> bool {
    let lower = text(n, "parttype").to_lowercase();
    if lower.is_empty() {
        return false;
    }
    if lower.contains('-') {
        return GPT_HIDDEN.contains(&lower.as_str());
    }
    parse_hex(&lower).is_some_and(|num| MBR_HIDDEN.contains(&num))
}

fn is_isohybrid_keep(n: &Json) -> bool {
    if text(n, "pttype").to_lowercase() != "dos" {
        return false;
    }
    if !matches!(parse_hex(&text(n, "parttype")), Some(0x0 | 0x17)) {
        return false;
    }
    let partn = match n.get("partn") {
        Some(Json::Num(v)) | Some(Json::Str(v)) => v.clone(),
        Some(Json::Bool(b)) => b.to_string(),
        _ => String::new(),
    };
    let fs = text(n, "fstype").to_lowercase();
    (partn == "1" || partn == "2") && (fs == "iso9660" || fs == "udf")
}

fn is_recovery_label(n: &Json) -> bool {
    let fs = text(n, "fstype").to_lowercase();
    let label = text(n, "label").replace(' ', "_");
    (fs == "ntfs" || fs == "vfat") && RECOVERY_LABELS.contains(&label.as_str())
}

/// Every real mountpoint is a system path, and there is at least one.
pub fn is_system_mount_only(n: &Json) -> bool {
    let points: Vec<String> = mountpoints(n)
        .into_iter()
        .filter(|p| p.starts_with('/'))
        .collect();
    !points.is_empty() && points.iter().all(|p| is_system_path(p))
}

/// glib's system path list: exact names, a hidden segment, or anything under /dev, /proc and /sys.
pub fn is_system_path(p: &str) -> bool {
    if p == "/" || p.contains("/.") || p == "/dev" || p == "/proc" || p == "/sys" {
        return true;
    }
    p.starts_with("/dev/")
        || p.starts_with("/proc/")
        || p.starts_with("/sys/")
        || SYSTEM_EXACT.contains(&p)
}

/// One row per device path and per btrfs uuid; a mounted duplicate replaces an unmounted one in place.
pub fn dedupe(rows: Vec<RailEntry>) -> Vec<RailEntry> {
    let mut head: Vec<RailEntry> = Vec::new();
    let mut at: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let mut by_uuid: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for row in rows {
        let dkey = row.device.trim().to_owned();
        let ukey = if row.fstype.eq_ignore_ascii_case("btrfs") {
            super::hidden::norm_id(&row.uuid)
        } else {
            String::new()
        };
        let dup = if !dkey.is_empty() && at.contains_key(&dkey) {
            at.get(&dkey).copied()
        } else if !ukey.is_empty() {
            by_uuid.get(&ukey).copied()
        } else {
            None
        };
        match dup {
            None => {
                let index = head.len();
                if !dkey.is_empty() {
                    at.insert(dkey, index);
                }
                if !ukey.is_empty() {
                    by_uuid.insert(ukey, index);
                }
                head.push(row);
            }
            Some(index) if row.mounted && !head[index].mounted => {
                if !dkey.is_empty() {
                    at.insert(dkey, index);
                }
                if !ukey.is_empty() {
                    by_uuid.insert(ukey, index);
                }
                head[index] = row;
            }
            Some(_) => {}
        }
    }
    head
}

/// A crypto container leaf with nothing mounted on it, or a FileVault volume, which stays locked.
pub fn is_locked_node(n: &Json) -> bool {
    let fs = text(n, "fstype");
    children(n).is_empty() && mount_of(n).is_empty() && (is_container(&fs) || cannot_unlock(&fs))
}

fn browsable(n: &Json) -> bool {
    !is_container(&text(n, "fstype")) && !text(n, "parttypename").to_lowercase().contains("efi")
}

/// A drive somebody can pull out: removable media or a USB transport.
pub fn unpluggable(n: &Json) -> bool {
    is_true(n, "rm") || text(n, "tran").to_lowercase() == "usb"
}

/// The mount wait starts when gio exits 0, never at launch, so a slow polkit prompt is not a timeout.
pub fn mount_timer_start(exit_code: i32) -> bool {
    exit_code == 0
}

/// The name a crypto container's owner gave it, "" for any other node.
pub fn container_name(n: &Json) -> String {
    if is_container(&text(n, "fstype")) && has(n, "label") {
        return text(n, "label");
    }
    String::new()
}

fn volume_row(
    n: &Json,
    model: &str,
    unplugs: bool,
    removable_disk: bool,
    holder: &str,
    origin: DeviceOrigin,
) -> RailEntry {
    let path = mount_of(n);
    let crypt = text(n, "type") == "crypt";
    let label = if crypt && !holder.is_empty() {
        holder.to_string()
    } else if has(n, "label") {
        text(n, "label")
    } else if !model.is_empty() {
        model.to_string()
    } else {
        raw_name(n)
    };
    let fstype = text(n, "fstype");
    let uuid = text(n, "uuid");
    let partuuid = text(n, "partuuid");
    RailEntry {
        kind: Kind::Volume,
        group: Group::Device,
        label,
        device: device_path(n),
        mounted: !path.is_empty(),
        path,
        removable: unplugs || (crypt && removable_disk),
        media_removable: is_true(n, "rm"),
        read_only: is_true(n, "ro"),
        size: bytes(n),
        locked: is_locked_node(n),
        fsver: text(n, "fsver"),
        fstype,
        uuid,
        partuuid,
        origin,
        glyph: if is_locked_node(n) { "lock" } else { "drive" }.into(),
        ..RailEntry::default()
    }
}

/// The machine's row reads the hostname alone; the kernel name stays for a box with none.
pub fn host_label(fallback: &str, hostname_file: &str) -> String {
    let host = hostname_file.trim();
    if host.is_empty() {
        fallback.to_string()
    } else {
        host.to_string()
    }
}
