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
const FLAG_IS_AUTOFS: u8 = 1 << 4;

#[derive(Clone, Copy)]
struct Span {
    start: u32,
    end: u32,
}

impl Span {
    fn from_slice(base: &str, slice: &str) -> Option<Self> {
        let start = slice.as_ptr() as usize - base.as_ptr() as usize;
        let end = start + slice.len();
        Some(Self {
            start: u32::try_from(start).ok()?,
            end: u32::try_from(end).ok()?,
        })
    }

    fn get(self, base: &str) -> &str {
        &base[self.start as usize..self.end as usize]
    }
}

enum MountPath {
    Span(Span),
    Owned(PathBuf),
}

impl MountPath {
    fn as_path<'a>(&'a self, base: &'a str) -> &'a Path {
        match self {
            MountPath::Span(span) => Path::new(span.get(base)),
            MountPath::Owned(path) => path.as_path(),
        }
    }
}

struct ParsedMount {
    root: MountPath,
    mount: MountPath,
    fstype: Span,
    majmin: Span,
    source: Span,
    super_options: Span,
    raw_options: Span,
    dev: Option<u64>,
    depth: usize,
    flags: u8,
}

#[derive(Clone, Copy)]
pub(crate) struct MountRef<'a> {
    body: &'a str,
    entry: &'a ParsedMount,
}

impl<'a> MountRef<'a> {
    pub(crate) fn root(self) -> &'a Path {
        self.entry.root.as_path(self.body)
    }

    pub(crate) fn mount(self) -> &'a Path {
        self.entry.mount.as_path(self.body)
    }

    pub(crate) fn fstype(self) -> &'a str {
        self.entry.fstype.get(self.body)
    }

    pub(crate) fn majmin(self) -> &'a str {
        self.entry.majmin.get(self.body)
    }

    pub(crate) fn source(self) -> &'a str {
        self.entry.source.get(self.body)
    }

    pub(crate) fn super_options(self) -> &'a str {
        self.entry.super_options.get(self.body)
    }

    pub(crate) fn raw_options(self) -> &'a str {
        self.entry.raw_options.get(self.body)
    }

    pub(crate) fn can_wedge(self) -> bool {
        self.entry.flags & FLAG_CAN_WEDGE != 0
    }

    pub(crate) fn is_network(self) -> bool {
        self.entry.flags & FLAG_IS_NETWORK != 0
    }

    pub(crate) fn modes_real(self) -> bool { self.entry.flags & FLAG_MODES_REAL != 0 }
    pub(crate) fn is_autofs(self) -> bool { self.entry.flags & FLAG_IS_AUTOFS != 0 }

    pub(super) fn depth(self) -> usize {
        self.entry.depth
    }

    pub(crate) fn stops_link_walk(self) -> bool {
        self.can_wedge() || self.is_autofs()
    }

    pub(crate) fn to_entry(self) -> MountEntry {
        MountEntry {
            mount: self.mount().to_path_buf(),
            fstype: self.fstype().to_string(),
            majmin: self.majmin().to_string(),
            source: self.source().to_string(),
        }
    }
}

pub(crate) struct MountTable {
    // Shared with MountSnapshot so parsed fields slice directly into it with no extra string heap allocations.
    body: Arc<str>,
    entries: Box<[ParsedMount]>,
    // Indices into entries ordered by (depth DESC, file_index DESC) so the first match is the deepest/latest mount.
    by_depth: Box<[usize]>,
    has_autofs: bool,
}

impl Default for MountTable {
    fn default() -> Self {
        Self {
            body: Arc::from(""),
            entries: Box::default(),
            by_depth: Box::default(),
            has_autofs: false,
        }
    }
}

impl MountTable {
    pub(crate) fn empty() -> Arc<Self> {
        static EMPTY: LazyLock<Arc<MountTable>> = LazyLock::new(|| Arc::new(MountTable::default()));
        Arc::clone(&EMPTY)
    }

    #[cfg(test)]
    pub(crate) fn parse(body: &str) -> Self {
        Self::parse_shared(Arc::from(body))
    }

    pub(crate) fn parse_shared(body: Arc<str>) -> Self {
        #[cfg(test)]
        PARSES.with(|parses| parses.set(parses.get() + 1));
        if body.is_empty() {
            return Self::default();
        }
        let mut entries = Vec::new();
        let mut has_autofs = false;
        for line in body.lines() {
            let Some(raw) = parse_borrowed(line) else {
                continue;
            };
            let (Some(fstype), Some(majmin), Some(source), Some(super_options)) = (
                Span::from_slice(&body, raw.fstype),
                Span::from_slice(&body, raw.majmin),
                Span::from_slice(&body, raw.source),
                Span::from_slice(&body, raw.super_options),
            ) else {
                continue;
            };
            let raw_options = if raw.raw_options.is_empty() {
                Span { start: 0, end: 0 }
            } else {
                let Some(span) = Span::from_slice(&body, raw.raw_options) else {
                    continue;
                };
                span
            };
            let mount_cow = unescape_path(raw.mount_escaped);
            let depth = mount_cow.components().count();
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
            if is_system_mount(mount_cow.as_ref()) { flags |= FLAG_IS_SYSTEM; }
            if flea::mount_table::is_autofs(raw.fstype) {
                flags |= FLAG_IS_AUTOFS;
                has_autofs = true;
            }
            let root = match unescape_path(raw.root_escaped) {
                Cow::Borrowed(_) => {
                    let Some(span) = Span::from_slice(&body, raw.root_escaped) else {
                        continue;
                    };
                    MountPath::Span(span)
                }
                Cow::Owned(path) => MountPath::Owned(path),
            };
            let mount = match mount_cow {
                Cow::Borrowed(_) => {
                    let Some(span) = Span::from_slice(&body, raw.mount_escaped) else {
                        continue;
                    };
                    MountPath::Span(span)
                }
                Cow::Owned(path) => MountPath::Owned(path),
            };
            entries.push(ParsedMount {
                root,
                mount,
                fstype,
                majmin,
                source,
                super_options,
                raw_options,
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
            body,
            entries: entries.into_boxed_slice(),
            by_depth: by_depth.into_boxed_slice(),
            has_autofs,
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub(crate) fn has_mount_at(&self, path: &Path) -> bool {
        self.entries.iter().any(|e| e.mount.as_path(&self.body) == path)
    }

    pub(crate) fn enclosing_spelled(&self, path: &Path) -> Option<MountRef<'_>> {
        let resolved = self.resolve_path(path);
        self.enclosing_raw(&resolved)
    }

    pub(crate) fn enclosing_raw(&self, path: &Path) -> Option<MountRef<'_>> {
        let path_bytes = path.as_os_str().as_bytes();
        // When byte 1 is a normal segment start, any mount starting with a different first byte cannot enclose path.
        let fast_first = path_bytes
            .first()
            .filter(|&&b| b == b'/')
            .and_then(|_| path_bytes.get(1).copied())
            .filter(|&b| b != b'/' && b != b'.');
        for &idx in &self.by_depth {
            let entry = &self.entries[idx];
            let mount = entry.mount.as_path(&self.body);
            if let Some(first) = fast_first {
                let mount_bytes = mount.as_os_str().as_bytes();
                if mount_bytes.len() > 1
                    && mount_bytes[0] == b'/'
                    && mount_bytes[1] != b'/'
                    && mount_bytes[1] != b'.'
                    && mount_bytes[1] != first
                {
                    continue;
                }
            }
            if path.starts_with(mount) {
                return Some(MountRef {
                    body: &self.body,
                    entry,
                });
            }
        }
        None
    }

    // Matches the first entry with dev in file order, matching mountinfo::modes_are_real_for_dev and fstype_for_dev.
    pub(crate) fn by_dev(&self, dev: u64) -> Option<MountRef<'_>> {
        if dev == 0 {
            return None;
        }
        self.entries
            .iter()
            .find(|entry| entry.dev == Some(dev))
            .map(|entry| MountRef {
                body: &self.body,
                entry,
            })
    }

    pub(crate) fn has_btrfs_alias(&self, entry: MountRef<'_>) -> bool {
        if entry.fstype() != "btrfs" {
            return false;
        }
        let (root, mount, majmin, source) =
            (entry.root(), entry.mount(), entry.majmin(), entry.source());
        self.entries.iter().any(|other| {
            let omount = other.mount.as_path(&self.body);
            if omount == mount || other.fstype.get(&self.body) != "btrfs" {
                return false;
            }
            let same_fs = other.majmin.get(&self.body) == majmin
                || (!source.is_empty() && other.source.get(&self.body) == source);
            let oroot = other.root.as_path(&self.body);
            same_fs && (oroot.starts_with(root) || root.starts_with(oroot))
        })
    }

    pub(crate) fn on_system_volume(&self, majmin: &str) -> bool {
        self.entries
            .iter()
            .any(|entry| entry.flags & FLAG_IS_SYSTEM != 0 && entry.majmin.get(&self.body) == majmin)
    }

    pub(crate) fn enclosing_lexical(&self, path: &Path) -> Option<MountRef<'_>> {
        let spelled = crate::backend::opsreq::destdir::spelled(path);
        self.enclosing_raw(&spelled)
    }
    pub(crate) fn is_remote_raw(&self, path: &Path) -> bool {
        crate::backend::extclass::gvfs_class(path).is_some()
            || self.enclosing_lexical(path).is_some_and(MountRef::can_wedge)
    }
    pub(crate) fn mount_key_raw<'a>(&'a self, path: &Path) -> Cow<'a, Path> {
        if let Some(root) = crate::backend::extclass::gvfs_root(path) {
            return Cow::Owned(root);
        }
        self.enclosing_lexical(path)
            .map(|e| Cow::Borrowed(e.mount()))
            .unwrap_or_else(|| Cow::Borrowed(Path::new("/")))
    }
    pub(crate) fn is_autofs(&self, path: &Path) -> bool {
        self.has_autofs && self.enclosing_lexical(path).is_some_and(MountRef::is_autofs)
    }
    pub(crate) fn has_autofs_child(&self, dir: &Path) -> bool {
        self.has_autofs && self.entries.iter().any(|e| e.flags & FLAG_IS_AUTOFS != 0 && e.mount.as_path(&self.body).parent() == Some(dir))
    }
    pub(crate) fn mount_key_plain<'a>(&'a self, path: &'a Path) -> &'a Path {
        self.enclosing_spelled(path)
            .map(MountRef::mount)
            .unwrap_or(path)
    }
    pub(super) fn mounts(&self) -> impl Iterator<Item = MountRef<'_>> { self.entries.iter().map(|entry| MountRef { body: &self.body, entry }) }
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

#[cfg(test)] pub(super) fn count_parse() { PARSES.with(|parses| parses.set(parses.get() + 1)); }
#[cfg(test)]
pub(crate) fn test_parses() -> usize {
    PARSES.with(|parses| parses.get())
}

#[cfg(test)]
#[path = "table_tests.rs"]
mod tests;
