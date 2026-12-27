use super::{is_canonical_u32_str, MountRef, MountTable};
use crate::mount_fields::RawMount;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

impl MountTable {
    pub(crate) fn scope_ready(&self) -> bool {
        self.complete && self.enclosing_raw(Path::new("/")).is_some()
    }
}

impl<'a> MountRef<'a> {
    pub(crate) fn scope_device(self) -> Option<u64> {
        self.entry.dev
    }

    pub(crate) fn scope_is_opaque(self) -> bool {
        self.stops_link_walk()
            || (self.fstype() == "overlay" && self.root() != Path::new("/"))
    }

    pub(crate) fn can_alias(self, other: Self) -> bool {
        if std::ptr::eq(self.entry, other.entry) || self.fstype() != other.fstype() {
            return false;
        }
        // Btrfs can give subvolumes different device numbers under the same mount source.
        self.entry.dev == other.entry.dev
            || (self.fstype() == "btrfs" && self.source() == other.source())
    }

    // None means disjoint or above base. Some holds the first component below base, if any.
    pub(crate) fn scope_suffix(
        self,
        path: &'a Path,
        base_mount: Self,
        base_path: &'a Path,
    ) -> Option<Option<&'a OsStr>> {
        let mut path = self.scope_components(path)?;
        for part in base_mount.scope_components(base_path)? {
            if path.next()? != part {
                return None;
            }
        }
        Some(path.next())
    }

    fn scope_components(self, path: &'a Path) -> Option<impl Iterator<Item = &'a OsStr>> {
        let suffix = path.strip_prefix(self.mount()).ok()?;
        Some(self.root().iter().skip(1).chain(suffix.iter()))
    }
}

pub(super) fn valid_line(line: &str, raw: &RawMount<'_>, root: &Path, mount: &Path) -> bool {
    line.split_ascii_whitespace()
        .take(2)
        .all(|field| is_canonical_u32_str(field) && field.parse::<u32>().is_ok())
        && valid_options(raw.raw_options)
        && valid_options(raw.super_options)
        && raw.super_options.split_ascii_whitespace().count() == 1
        && valid_path(raw.root_escaped, root)
        && valid_path(raw.mount_escaped, mount)
}

fn valid_options(options: &str) -> bool {
    matches!(options.split(',').next(), Some("rw" | "ro"))
}

fn valid_path(escaped: &str, path: &Path) -> bool {
    let bytes = path.as_os_str().as_bytes();
    path.is_absolute()
        && !bytes.contains(&0)
        && !bytes.split(|&b| b == b'/').any(|part| matches!(part, b"." | b".."))
        && escaped.split('\\').skip(1).all(|part| {
            part.as_bytes().get(..3).is_some_and(|octal| {
                (b'0'..=b'3').contains(&octal[0])
                    && octal[1..].iter().all(|b| (b'0'..=b'7').contains(b))
            })
        })
}
