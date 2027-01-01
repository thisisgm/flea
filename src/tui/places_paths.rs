//! Pure path, URI, GVFS, and mount filtering helpers for the TUI Places overlay.
use super::{
    sources::{path_entry, Snapshot},
    Entry, Glyph, Section,
};
use flea::bytename::{self, ExactText as _};
use flea::ui_logic_device_rail::{
    devices,
    hidden::{matches_hidden, HiddenDevice},
    mounts as dev_mounts,
};
use flea::ui_logic_network_shares::{self as net_shares, smb};
use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};

pub fn is_browsable_device_mount(mount: &flea::mount_table::Mount<'_>) -> bool {
    let point = mount.point.exact_text();
    if point.is_empty() || !point.starts_with('/') {
        return false;
    }
    if matches!(
        mount.kind,
        "proc"
            | "sysfs"
            | "devtmpfs"
            | "devpts"
            | "tmpfs"
            | "cgroup"
            | "cgroup2"
            | "autofs"
            | "mqueue"
            | "hugetlbfs"
            | "debugfs"
            | "tracefs"
            | "securityfs"
            | "pstore"
            | "efivarfs"
            | "bpf"
            | "configfs"
            | "fusectl"
            | "ramfs"
            | "overlay"
            | "squashfs"
            | "cifs"
            | "smb3"
            | "smbfs"
            | "nfs"
            | "nfs4"
            | "fuse.sshfs"
            | "davfs"
            | "fuse.davfs2"
            | "fuse.gvfsd-fuse"
            | "fuse.portal"
            | "rpc_pipefs"
            | "nsfs"
            | "binfmt_misc"
            | "selinuxfs"
    ) {
        return false;
    }
    if point == "/" {
        return true;
    }
    let blocked = [
        "/proc",
        "/sys",
        "/dev",
        "/boot",
        "/efi",
        "/snap",
        "/var/lib/snapd",
        "/tmp",
    ];
    if blocked
        .iter()
        .any(|prefix| point == *prefix || point.starts_with(&format!("{prefix}/")))
    {
        return false;
    }
    if (point == "/run" || point.starts_with("/run/")) && !point.starts_with("/run/media/") {
        return false;
    }
    mount.source.starts_with("/dev/")
        || point.starts_with("/run/media/")
        || point.starts_with("/media/")
        || point.starts_with("/mnt/")
}

// A lossy lsblk spelling can recover a mount point only when that spelling is unique.
pub fn mount_exact_map(mountinfo: &str) -> HashMap<String, Option<PathBuf>> {
    let mut points = HashMap::new();
    for mount in flea::mount_table::entries(mountinfo) {
        points
            .entry(mount.point.to_string_lossy().into_owned())
            .and_modify(|point: &mut Option<PathBuf>| {
                if point.as_ref() != Some(&mount.point) {
                    *point = None;
                }
            })
            .or_insert(Some(mount.point));
    }
    points
}

pub fn parse_local_bookmarks(body: &str) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    for line in body.lines().map(str::trim) {
        let Some(rest) = line.strip_prefix("file://") else {
            continue;
        };
        let (uri_rest, raw_label) = rest
            .split_once(char::is_whitespace)
            .map_or((rest, ""), |(u, l)| (u, l.trim()));
        let Some(path) = decode_file_uri(uri_rest) else {
            continue;
        };
        let label = if raw_label.is_empty() {
            path.file_name()
                .map(|n| bytename::display(&bytename::name_text(n.as_encoded_bytes())).into_owned())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "/".into())
        } else {
            bytename::display(raw_label).into_owned()
        };
        out.push((label, path));
    }
    out
}

pub fn parse_network_bookmarks(body: &str) -> Vec<dev_mounts::Place> {
    body.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("file://") && line.contains("://"))
        .map(|line| {
            let (uri, label) = line
                .split_once(char::is_whitespace)
                .map_or((line, ""), |(u, l)| (u, l.trim()));
            let label = if label.is_empty() {
                dev_mounts::leaf(uri).to_owned()
            } else {
                label.to_owned()
            };
            dev_mounts::Place {
                label,
                uri: uri.to_owned(),
            }
        })
        .collect()
}

pub fn parse_gio_local_path(uri: &str, info_output: &str) -> Option<PathBuf> {
    let raw = net_shares::local_path(info_output);
    if raw.is_empty() || !raw.starts_with('/') || !smb::matches(uri, raw) {
        return None;
    }
    Some(bytename::exact(raw))
}

pub fn resolve_gio_local(uri: &str, gio_paths: &HashMap<String, PathBuf>) -> Option<PathBuf> {
    let norm = dev_mounts::normalize(uri);
    if let Some(path) = gio_paths.get(&norm) {
        return Some(path.clone());
    }
    let mut best: Option<(&str, &PathBuf)> = None;
    for (mount_norm, mount_path) in gio_paths {
        let tail = if mount_norm.ends_with('/') {
            norm.strip_prefix(mount_norm.as_str())
        } else {
            norm.strip_prefix(mount_norm.as_str())
                .and_then(|rest| rest.strip_prefix('/'))
        };
        if let Some(rel) = tail
            && !rel.is_empty()
            && best.is_none_or(|(prev, _)| mount_norm.len() > prev.len())
        {
            best = Some((mount_norm.as_str(), mount_path));
        }
    }
    let (mount_norm, mount_path) = best?;
    let rel = if mount_norm.ends_with('/') {
        norm.strip_prefix(mount_norm)?
    } else {
        norm.strip_prefix(mount_norm)?.strip_prefix('/')?
    };
    let mut path = mount_path.clone();
    for segment in rel.split('/') {
        if segment.is_empty() {
            continue;
        }
        let decoded = decode_uri_bytes(segment.as_bytes())?;
        if decoded.is_empty() || decoded == b"." || decoded == b".." || decoded.contains(&b'/') {
            return None;
        }
        path.push(OsString::from_vec(decoded));
    }
    Some(path)
}

pub fn expand_local(raw: &str, home: Option<&Path>) -> Option<PathBuf> {
    if raw == "~" {
        return home.map(Path::to_path_buf);
    }
    if let Some(rest) = raw.strip_prefix("~/") {
        return Some(home?.join(bytename::text_path(rest)));
    }
    raw.starts_with('/').then(|| bytename::exact(raw))
}

pub fn decode_file_uri(rest: &str) -> Option<PathBuf> {
    let cut = rest.find('/')?;
    let authority = &rest[..cut];
    if !authority.is_empty() && !authority.eq_ignore_ascii_case("localhost") {
        return None;
    }
    let out = decode_uri_bytes(&rest.as_bytes()[cut..])?;
    Some(PathBuf::from(OsString::from_vec(out)))
}

fn decode_uri_bytes(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let byte = if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex(bytes[i + 1]), hex(bytes[i + 2]))
        {
            i += 3;
            hi * 16 + lo
        } else {
            let b = bytes[i];
            i += 1;
            b
        };
        if byte < 0x20 || byte == 0x7f {
            return None;
        }
        out.push(byte);
    }
    Some(out)
}

fn hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

pub fn userdir_glyph(label_key: &str) -> Glyph {
    match label_key {
        "places.row.downloads" => Glyph::Download,
        "places.row.documents" => Glyph::Documents,
        "places.row.pictures" => Glyph::Pictures,
        "places.row.videos" => Glyph::Videos,
        "places.row.music" => Glyph::Music,
        "places.row.projects" => Glyph::Projects,
        _ => Glyph::Folder,
    }
}

pub fn shorten(path: &Path, home: Option<&Path>) -> String {
    if let Some(home) = home
        && let Ok(rel) = path.strip_prefix(home)
    {
        if rel.as_os_str().is_empty() {
            return "~".into();
        }
        let text = bytename::display(&rel.exact_text()).into_owned();
        return format!("~/{}", text.trim_end_matches('/'));
    }
    let text = bytename::display(&path.exact_text()).into_owned();
    if text == "/" {
        text
    } else {
        text.trim_end_matches('/').to_owned()
    }
}

pub fn collect_devices(
    snap: &Snapshot,
    home: Option<&Path>,
    mount_map: &HashMap<String, Option<PathBuf>>,
    hidden: &[HiddenDevice],
    entries: &mut Vec<Entry>,
) {
    let mut seen = HashSet::new();
    if !snap.lsblk.is_empty() {
        let parsed = devices::parse_devices(&snap.lsblk, false);
        for row in parsed {
            if !row.mounted || row.path.is_empty() || matches_hidden(&row, hidden) {
                continue;
            }
            let path = match mount_map.get(&row.path) {
                Some(Some(point)) => point.clone(),
                Some(None) => continue,
                None => bytename::exact(&row.path),
            };
            if !seen.insert(path.clone()) {
                continue;
            }
            let detail = shorten(&path, home);
            let label = bytename::display(&row.label).into_owned();
            let title = if label.is_empty() {
                detail.clone()
            } else {
                label
            };
            entries.push(path_entry(
                Section::Devices,
                "",
                title,
                detail,
                Glyph::Drive,
                path,
            ));
        }
        return;
    }
    // Defer unresolved /dev/ mounts whenever any hidden drive is saved (including device: aliases such as /dev/dm-*).
    let defer_dev_mounts = !hidden.is_empty();
    for mount in flea::mount_table::entries(&snap.mountinfo) {
        if defer_dev_mounts && mount.point != Path::new("/") && mount.source.starts_with("/dev/") {
            continue;
        }
        if !is_browsable_device_mount(&mount) || !seen.insert(mount.point.clone()) {
            continue;
        }
        let detail = shorten(&mount.point, home);
        let label = mount
            .point
            .file_name()
            .map(|n| bytename::display(&bytename::name_text(n.as_encoded_bytes())).into_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "/".into());
        entries.push(path_entry(
            Section::Devices,
            "",
            label,
            detail,
            Glyph::Drive,
            mount.point,
        ));
    }
}
