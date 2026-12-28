use super::{MountRef, MountTable};
use crate::mount_fields::RawMount;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

impl MountTable {
    pub(crate) fn scope_ready(&self) -> bool {
        self.visibility.is_some()
    }
}

impl<'a> MountRef<'a> {
    pub(crate) fn scope_device(self) -> Option<u64> {
        self.entry.dev
    }

    pub(crate) fn same_mount(self, other: Self) -> bool {
        std::ptr::eq(self.entry, other.entry)
    }

    // The same mount in two readings of the table. The kernel gives a freed number out again, so the row counts as well.
    pub(crate) fn is_still(self, now: MountRef<'_>) -> bool {
        let row = |mount: MountRef<'_>| (mount.scope_id(), mount.scope_device());
        row(self) == row(now)
            && (self.mount(), self.root()) == (now.mount(), now.root())
            && (self.fstype(), self.source()) == (now.fstype(), now.source())
    }

    pub(crate) fn scope_id(self) -> u32 {
        self.entry.id
    }

    pub(crate) fn scope_can_project(self) -> bool {
        self.fstype() == "overlay"
            || (self.can_wedge() && !self.is_network() && self.fstype() != "fuseblk")
    }

    pub(crate) fn scope_at_root(self, path: &Path) -> bool {
        self.depth() == path.components().count()
    }

    pub(crate) fn scope_has_coordinates(self) -> bool {
        self.root().is_absolute() && !has_dot_components(self.root())
    }

    pub(crate) fn can_alias(self, other: Self) -> bool {
        if self.same_mount(other) || !self.fstype().eq_ignore_ascii_case(other.fstype()) {
            return false;
        }
        // Btrfs can give subvolumes different device numbers under the same mount source.
        (self.entry.dev.is_some() && self.entry.dev == other.entry.dev)
            || (self.fstype() == "btrfs" && self.source() == other.source())
    }

    pub(crate) fn scope_folds_names(self) -> bool {
        matches!(
            self.fstype(),
            "vfat" | "msdos" | "exfat" | "ntfs" | "ntfs3" | "hfsplus" | "hfs"
                | "fuseblk" | "cifs" | "smb3" | "ext4" | "f2fs"
        )
    }

    // None means disjoint or above base. Some holds the first component below base, if any.
    pub(crate) fn scope_suffix(
        self,
        path: &'a Path,
        base_mount: MountRef<'_>,
        base_path: &Path,
    ) -> Option<Option<&'a OsStr>> {
        Some(self.scope_tail(path, base_mount, base_path)?.next())
    }

    pub(crate) fn scope_tail(
        self,
        path: &'a Path,
        base_mount: MountRef<'_>,
        base_path: &Path,
    ) -> Option<impl Iterator<Item = &'a OsStr> + use<'a>> {
        let mut path = self.scope_components(path)?;
        let folded = self.scope_folds_names();
        for part in base_mount.scope_components(base_path)? {
            let name = path.next()?;
            if name != part && !(folded && fold_name(name).is_some_and(|n| fold_name(part) == Some(n))) {
                return None;
            }
        }
        Some(path)
    }

    fn scope_components(self, path: &'a Path) -> Option<impl Iterator<Item = &'a OsStr>> {
        if !self.scope_has_coordinates()
            || (!path.starts_with(self.mount())
                && self.table.scope_enclosing(path).is_none_or(|m| !m.same_mount(self)))
        {
            return None;
        }
        Some(self.root().iter().skip(1).chain(path.iter().skip(self.depth())))
    }
}

pub(crate) fn fold_name(name: &OsStr) -> Option<String> {
    Some(name.to_str()?.trim_end_matches(['.', ' ']).to_lowercase())
}

pub(super) fn mount_id(field: &str) -> Option<u32> {
    is_canonical_u32_str(field).then(|| field.parse().ok()).flatten()
}

pub(super) fn valid_fields(raw: &RawMount<'_>, root: &Path, mount: &Path) -> bool {
    valid_options(raw.raw_options)
        && valid_options(raw.super_options)
        && raw.super_options.split_ascii_whitespace().count() == 1
        && valid_bytes(raw.root_escaped, root)
        && ((root.is_absolute() && (!has_dot_components(root) || raw.fstype == "cgroup2"))
            || (raw.fstype == "nsfs" && namespace_root(root)))
        && valid_bytes(raw.mount_escaped, mount)
        && mount.is_absolute()
        && !has_dot_components(mount)
}

fn namespace_root(path: &Path) -> bool {
    path.to_str().and_then(|s| s.split_once(":[")).is_some_and(|(kind, id)| {
        matches!(kind, "cgroup" | "ipc" | "mnt" | "net" | "pid" | "time" | "user" | "uts")
            && id.strip_suffix(']').is_some_and(is_canonical_u32_str)
    })
}

fn valid_options(options: &str) -> bool {
    matches!(options.split(',').next(), Some("rw" | "ro"))
}

fn has_dot_components(path: &Path) -> bool {
    path.as_os_str().as_bytes().split(|&b| b == b'/').any(|part| matches!(part, b"." | b".."))
}

fn valid_bytes(escaped: &str, path: &Path) -> bool {
    !path.as_os_str().as_bytes().contains(&0)
        && escaped.split('\\').skip(1).all(|part| {
            part.as_bytes().get(..3).is_some_and(|octal| {
                (b'0'..=b'3').contains(&octal[0])
                    && octal[1..].iter().all(|b| (b'0'..=b'7').contains(b))
            })
        })
}
// Canonical "major:minor" packed into glibc's dev_t layout, rejecting non-canonical spellings so it matches dev_majmin.
pub(in crate::backend::mountinfo) fn parse_majmin(majmin: &str) -> Option<u64> {
    let (major, minor) = majmin.split_once(':')?;
    if !is_canonical_u32_str(major) || !is_canonical_u32_str(minor) {
        return None;
    }
    let major: u64 = major.parse::<u32>().ok()?.into();
    let minor: u64 = minor.parse::<u32>().ok()?.into();
    Some(
        ((major & 0xfff) << 8)
            | ((major & !0xfff) << 32)
            | (minor & 0xff)
            | ((minor & !0xff) << 12),
    )
}

fn is_canonical_u32_str(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) && (s == "0" || !s.starts_with('0'))
}
