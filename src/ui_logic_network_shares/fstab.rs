//! The network entries of /etc/fstab text: which idle mounts keep a row, and the name x-gvfs-name gives them.
use super::{kernel_mounts, mounts, rail::unescape};
use crate::backend::netfs;

/// When an entry's row shows; a mounted share shows unless its entry hides it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Listing {
    /// Mounted, or idle behind a live autofs trigger.
    Triggered,
    /// Also while nothing at all is mounted there: x-systemd.automount or x-gvfs-show.
    Always,
    /// x-gvfs-hide, which outranks every other option here.
    Never,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Entry {
    pub source: String,
    pub path: String,
    /// The name mountinfo gives this filesystem, so fstab's sshfs is fuse.sshfs here.
    pub fstype: String,
    pub label: Option<String>,
    pub listing: Listing,
}

/// The first entry for a path wins, as it does for systemd's generator.
pub(super) fn entries(body: &str) -> Vec<Entry> {
    let mut out: Vec<Entry> = Vec::new();
    for entry in body.lines().filter_map(parse) {
        if !out.iter().any(|old| old.path == entry.path) {
            out.push(entry);
        }
    }
    out
}

// Sample: "//nas/media /mnt/My\040NAS cifs noauto,x-systemd.automount,x-gvfs-name=My%20NAS 0 0".
fn parse(line: &str) -> Option<Entry> {
    let line = line.trim_start();
    if line.starts_with('#') {
        return None;
    }
    let mut fields = line.split_ascii_whitespace();
    let source = unescape(fields.next()?);
    let path = clean(&unescape(fields.next()?))?;
    let fstype = kernel_type(fields.next()?)?;
    if crate::gvfs_paths::is_bridge_type(&fstype) || !kernel_mounts::shown_path(&path) {
        return None;
    }
    let (mut label, mut listing) = (None, Listing::Triggered);
    for option in fields.next().unwrap_or_default().split(',') {
        // Tools that refuse x- options carry them as comment=x-gvfs-name=NAS, which GVFS reads too.
        let option = option.strip_prefix("comment=").unwrap_or(option);
        let (key, value) = option.split_once('=').unwrap_or((option, ""));
        match key {
            "x-gvfs-hide" => listing = Listing::Never,
            "x-gvfs-show" | "x-systemd.automount" if listing != Listing::Never => {
                listing = Listing::Always;
            }
            "x-gvfs-name" => label = name(value),
            _ => {}
        }
    }
    Some(Entry {
        source,
        path,
        fstype,
        label,
        listing,
    })
}

// fstab may name the mount.<type> helper alone, which mountinfo reports as fuse.<type>.
// Sample: "cifs" is itself, "sshfs" is "fuse.sshfs", and "ext4" is no network type.
fn kernel_type(named: &str) -> Option<String> {
    [named.to_owned(), "fuse.".to_owned() + named]
        .into_iter()
        .find(|fstype| netfs::is_network_fstype(fstype))
}

// Sample: "/mnt//nas/" is "/mnt/nas" in mountinfo; "none", "swap" and a path with ".." name no mountpoint.
fn clean(path: &str) -> Option<String> {
    let parts: Vec<_> = path
        .strip_prefix('/')?
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    (!parts.contains(&"..")).then(|| format!("/{}", parts.join("/")))
}

// Sample: "My%20NAS" is "My NAS"; a blank name leaves the row its folder's.
fn name(value: &str) -> Option<String> {
    let name = mounts::decode_path(&crate::bytename::display(&unescape(value)));
    let name = name.trim();
    (!name.is_empty() && !name.chars().any(char::is_control)).then(|| name.into())
}
