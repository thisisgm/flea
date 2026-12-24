use super::{is_system_mount, modes_for_mount, MountEntry};
use crate::mount_fields::{parse_borrowed, unescape_path};
use std::borrow::Cow;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};

const FLAG_CAN_WEDGE: u8 = 1 << 0;
const FLAG_IS_NETWORK: u8 = 1 << 1;
const FLAG_MODES_REAL: u8 = 1 << 2;
const FLAG_IS_SYSTEM: u8 = 1 << 3;

pub(crate) struct ParsedMount {
    pub(crate) mount: PathBuf,
    pub(crate) fstype: Box<str>,
    pub(crate) majmin: Box<str>,
    pub(crate) source: Box<str>,
    pub(crate) super_options: Box<str>,
    pub(crate) raw_options: Box<str>,
    dev: Option<u64>,
    depth: usize,
    flags: u8,
}

impl ParsedMount {
    pub(crate) fn can_wedge(&self) -> bool {
        self.flags & FLAG_CAN_WEDGE != 0
    }

    pub(crate) fn is_network(&self) -> bool {
        self.flags & FLAG_IS_NETWORK != 0
    }

    pub(crate) fn modes_real(&self) -> bool {
        self.flags & FLAG_MODES_REAL != 0
    }

    pub(crate) fn is_system(&self) -> bool {
        self.flags & FLAG_IS_SYSTEM != 0
    }

    pub(crate) fn to_entry(&self) -> MountEntry {
        MountEntry {
            mount: self.mount.clone(),
            fstype: self.fstype.to_string(),
            majmin: self.majmin.to_string(),
            source: self.source.to_string(),
        }
    }
}

#[derive(Default)]
pub(crate) struct MountTable {
    entries: Box<[ParsedMount]>,
    // Indices into entries ordered by (depth DESC, file_index DESC) so the first match is the deepest/latest mount.
    by_depth: Box<[usize]>,
}

impl MountTable {
    pub(crate) fn empty() -> Arc<Self> {
        static EMPTY: LazyLock<Arc<MountTable>> = LazyLock::new(|| Arc::new(MountTable::default()));
        Arc::clone(&EMPTY)
    }

    pub(crate) fn parse(body: &str) -> Self {
        #[cfg(test)]
        PARSES.with(|parses| parses.set(parses.get() + 1));
        if body.is_empty() {
            return Self::default();
        }
        let mut entries = Vec::new();
        for line in body.lines() {
            let Some(raw) = parse_borrowed(line) else {
                continue;
            };
            let mount = unescape_path(raw.mount_escaped).into_owned();
            let depth = mount.components().count();
            let mut flags = 0u8;
            if crate::backend::netfs::can_wedge(raw.fstype) {
                flags |= FLAG_CAN_WEDGE;
            }
            if crate::backend::netfs::is_network_fstype(raw.fstype) {
                flags |= FLAG_IS_NETWORK;
            }
            if modes_for_mount(raw.fstype, raw.super_options) {
                flags |= FLAG_MODES_REAL;
            }
            if is_system_mount(&mount) {
                flags |= FLAG_IS_SYSTEM;
            }
            entries.push(ParsedMount {
                mount,
                fstype: raw.fstype.into(),
                majmin: raw.majmin.into(),
                source: raw.source.into(),
                super_options: raw.super_options.into(),
                raw_options: raw.raw_options.into(),
                dev: parse_majmin(raw.majmin),
                depth,
                flags,
            });
        }
        let mut by_depth: Vec<usize> = (0..entries.len()).collect();
        by_depth.sort_unstable_by(|&a, &b| {
            entries[b]
                .depth
                .cmp(&entries[a].depth)
                .then_with(|| b.cmp(&a))
        });
        Self {
            entries: entries.into_boxed_slice(),
            by_depth: by_depth.into_boxed_slice(),
        }
    }

    pub(crate) fn enclosing_spelled(&self, path: &Path) -> Option<&ParsedMount> {
        let path = &*crate::backend::opsreq::destdir::spelled(path);
        self.enclosing_raw(path)
    }

    pub(crate) fn enclosing_raw(&self, path: &Path) -> Option<&ParsedMount> {
        let path_bytes = path.as_os_str().as_bytes();
        // When byte 1 is a normal segment start, any mount starting with a different first byte cannot enclose path.
        let fast_first = path_bytes
            .first()
            .filter(|&&b| b == b'/')
            .and_then(|_| path_bytes.get(1).copied())
            .filter(|&b| b != b'/' && b != b'.');
        for &idx in &self.by_depth {
            let entry = &self.entries[idx];
            if let Some(first) = fast_first {
                let mount_bytes = entry.mount.as_os_str().as_bytes();
                if mount_bytes.len() > 1
                    && mount_bytes[0] == b'/'
                    && mount_bytes[1] != b'/'
                    && mount_bytes[1] != b'.'
                    && mount_bytes[1] != first
                {
                    continue;
                }
            }
            if path.starts_with(&entry.mount) {
                return Some(entry);
            }
        }
        None
    }

    // Matches the first entry with dev in file order, matching mountinfo::modes_are_real_for_dev and fstype_for_dev.
    pub(crate) fn by_dev(&self, dev: u64) -> Option<&ParsedMount> {
        if dev == 0 {
            return None;
        }
        self.entries.iter().find(|entry| entry.dev == Some(dev))
    }

    pub(crate) fn on_system_volume(&self, majmin: &str) -> bool {
        self.entries
            .iter()
            .any(|entry| entry.is_system() && &*entry.majmin == majmin)
    }

    pub(crate) fn is_remote(&self, path: &Path) -> bool {
        if crate::backend::extclass::gvfs_class(path).is_some() {
            return true;
        }
        self.enclosing_spelled(path)
            .is_some_and(ParsedMount::can_wedge)
    }

    pub(crate) fn mount_key<'a>(&'a self, path: &Path) -> Cow<'a, Path> {
        if let Some(root) = crate::backend::extclass::gvfs_root(path) {
            return Cow::Owned(root);
        }
        self.enclosing_spelled(path)
            .map(|entry| Cow::Borrowed(entry.mount.as_path()))
            .unwrap_or_else(|| Cow::Borrowed(Path::new("/")))
    }

    pub(crate) fn mount_key_plain<'a>(&'a self, path: &'a Path) -> &'a Path {
        self.enclosing_spelled(path)
            .map(|entry| entry.mount.as_path())
            .unwrap_or(path)
    }

    // One lookup answering both mount key and remoteness without allocating a PathBuf on local mounts.
    pub(crate) fn classify_io<'a>(&'a self, path: &Path) -> (Cow<'a, Path>, bool) {
        if let Some(root) = crate::backend::extclass::gvfs_root(path) {
            return (Cow::Owned(root), true);
        }
        let gvfs = crate::backend::extclass::gvfs_class(path).is_some();
        match self.enclosing_spelled(path) {
            Some(entry) => (
                Cow::Borrowed(entry.mount.as_path()),
                gvfs || entry.can_wedge(),
            ),
            None => (Cow::Borrowed(Path::new("/")), gvfs),
        }
    }
}

// Canonical "major:minor" packed into glibc's dev_t layout, rejecting non-canonical spellings so it matches dev_majmin.
pub(super) fn parse_majmin(majmin: &str) -> Option<u64> {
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

#[cfg(test)]
thread_local! {
    static PARSES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn reset_parses() {
    PARSES.with(|parses| parses.set(0));
}

#[cfg(test)]
pub(crate) fn test_parses() -> usize {
    PARSES.with(|parses| parses.get())
}

#[cfg(test)]
#[path = "table_tests.rs"]
mod tests;
