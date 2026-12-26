// The type gio info gives a selected item, answered here only where gio itself would not open the file to decide.
use crate::backend::menu_actions::Selected;
use crate::backend::menu_registry::data_roots;
use crate::backend::{extclass, regfile};
use std::ffi::{CStr, CString};
use std::fs::Metadata;
use std::os::raw::{c_char, c_int};
use std::path::PathBuf;

unsafe extern "C" {
    fn fnmatch(pattern: *const c_char, name: *const c_char, flags: c_int) -> c_int;
}

// Real tables are about 160 KiB; one past the bound leaves every name to gio.
const MAX_CACHE_BYTES: u64 = 4 * 1024 * 1024;
const MAX_PATTERNS: usize = 512;
const MAX_NODE_TERMINALS: usize = 64;
const MAX_SUFFIX_SCANS: usize = 256;
const MAX_SUFFIX_DEPTH: usize = 256;
const MAX_LITERAL_DUPES: usize = 64;
const MAX_TEXT_BYTES: usize = 512;
const VERSION: [u8; 3] = [0, 1, 0];
const MINORS: std::ops::RangeInclusive<u8> = 1..=2;
const HEADER_BYTES: usize = 40;
const ENTRY_BYTES: usize = 12;
// Header offsets of the three glob lists: whole names, reversed suffixes, and patterns.
const LITERALS: usize = 12;
const SUFFIXES: usize = 16;
const PATTERNS: usize = 20;
const CASE_SENSITIVE: usize = 0x100;

// gio reads mime.cache rather than globs2, one table per data root: big-endian numbers, offsets from the file's start.
#[derive(Default)]
pub(super) struct NameTypes(Vec<Cache>);

struct Cache(Vec<u8>);

impl NameTypes {
    pub(super) fn load() -> Self {
        Self::from_roots(data_roots())
    }

    // A table that is there but cannot be read the way gio reads it drops them all, so gio answers every name.
    fn from_roots(roots: Vec<PathBuf>) -> Self {
        let mut caches = Vec::new();
        for root in roots {
            match regfile::read_bytes(&root.join("mime/mime.cache"), MAX_CACHE_BYTES, 0) {
                Ok(bytes) => match Cache::parse(bytes) {
                    Some(cache) => caches.push(cache),
                    None => return Self::default(),
                },
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
                _ => return Self::default(),
            }
        }
        Self(caches)
    }

    // None is a question for gio: a link, a special file, or a name that does not settle it.
    pub(super) fn certain(&self, item: &Selected, meta: &Metadata) -> Option<&str> {
        if extclass::gvfs_class(&item.path).is_some() {
            return self.certain_gvfs(&item.path, meta.is_dir(), meta.is_file());
        }
        if !(meta.is_dir() || meta.is_file()) {
            return None;
        }
        // gio's answer names the path too, and a path that is not text fails that answer.
        let name = item.path.to_str().and(item.path.file_name())?.to_str()?;
        if meta.is_dir() {
            return Some("inode/directory");
        }
        if meta.len() == 0 {
            return Some("application/x-zerosize");
        }
        self.by_name(name)
    }

    // On GVFS, folders are always inode/directory; regular files settle by name only on
    // backends that type by name (SMB, SFTP, FTP, NFS, MTP), leaving WebDAV, OneDrive,
    // gphoto2 and Google Drive (which supply provider getcontenttype) to gio.
    pub(super) fn certain_gvfs(
        &self,
        path: &std::path::Path,
        is_dir: bool,
        is_file: bool,
    ) -> Option<&str> {
        if !(is_dir || is_file) {
            return None;
        }
        let name = path.to_str().and(path.file_name())?.to_str()?;
        if is_dir {
            return Some("inode/directory");
        }
        if !crate::backend::gvfsroot::gvfs_types_by_name(path).unwrap_or(false) {
            return None;
        }
        self.by_name(name)
    }

    // GLib's xdgmime lookup: the lowercased name first, then the name as spelled, which case-sensitive globs need.
    // Two types for one name is None, because gio then reads the file to choose.
    fn by_name(&self, name: &str) -> Option<&str> {
        let lower = name.to_ascii_lowercase();
        let spellings = [(lower.as_str(), false), (name, true)];
        for (name, exact) in spellings {
            for cache in &self.0 {
                if let Some((mime, flags)) = cache.literal(name)? {
                    if exact || flags & CASE_SENSITIVE == 0 {
                        return Some(mime);
                    }
                    break;
                }
            }
        }
        let mut only = None;
        for (name, exact) in spellings {
            for cache in &self.0 {
                cache.suffix(name, exact, &mut only)?;
            }
        }
        for (name, exact) in spellings {
            if exact || only.is_none() {
                let name = CString::new(name.as_bytes()).ok()?;
                for cache in &self.0 {
                    cache.patterns(&name, exact, &mut only)?;
                }
            }
        }
        only
    }
}

fn agree<'a>(only: &mut Option<&'a str>, mime: &'a str) -> Option<()> {
    (*only.get_or_insert(mime) == mime).then_some(())
}

// Every reader answers None for a number, an offset or a text outside the table, which leaves the name to gio.
impl Cache {
    fn parse(bytes: Vec<u8>) -> Option<Self> {
        if bytes.len() < HEADER_BYTES || !bytes.starts_with(&VERSION) || !MINORS.contains(&bytes[3])
        {
            return None;
        }
        let cache = Self(bytes);
        let literals = cache.number(LITERALS)?;
        let literal_count = cache.number(literals)?;
        if !cache.table_fits(literals.checked_add(4)?, literal_count) {
            return None;
        }
        let suffixes = cache.number(SUFFIXES)?;
        let suffix_count = cache.number(suffixes)?;
        let suffix_nodes = cache.number(suffixes.checked_add(4)?)?;
        if !cache.table_fits(suffix_nodes, suffix_count) {
            return None;
        }
        let patterns = cache.number(PATTERNS)?;
        let pattern_count = cache.number(patterns)?;
        if pattern_count > MAX_PATTERNS
            || !cache.table_fits(patterns.checked_add(4)?, pattern_count)
        {
            return None;
        }
        Some(cache)
    }

    fn table_fits(&self, start: usize, count: usize) -> bool {
        count
            .checked_mul(ENTRY_BYTES)
            .and_then(|size| start.checked_add(size))
            .is_some_and(|end| end <= self.0.len())
    }

    fn number(&self, at: usize) -> Option<usize> {
        let bytes = self.0.get(at..at.checked_add(4)?)?;
        Some(u32::from_be_bytes(bytes.try_into().ok()?) as usize)
    }

    fn text(&self, at: usize) -> Option<&CStr> {
        let tail = self.0.get(at..)?;
        let window = &tail[..tail.len().min(MAX_TEXT_BYTES)];
        CStr::from_bytes_until_nul(window).ok()
    }

    fn mime(&self, at: usize) -> Option<&str> {
        self.text(at)?.to_str().ok()
    }

    fn entry(&self, list: usize, index: usize) -> Option<[usize; 3]> {
        let at = list.checked_add(index.checked_mul(ENTRY_BYTES)?)?;
        let slice = self.0.get(at..at.checked_add(ENTRY_BYTES)?)?;
        Some([
            u32::from_be_bytes(slice[0..4].try_into().ok()?) as usize,
            u32::from_be_bytes(slice[4..8].try_into().ok()?) as usize,
            u32::from_be_bytes(slice[8..12].try_into().ok()?) as usize,
        ])
    }

    // An entry is the name, its type and its flags, sorted by name.
    fn literal(&self, name: &str) -> Option<Option<(&str, usize)>> {
        let list = self.number(LITERALS)?;
        let count = self.number(list)?;
        let entries = list.checked_add(4)?;
        let target = name.as_bytes();
        let (mut low, mut high) = (0, count);
        while low < high {
            let middle = low + (high - low) / 2;
            let [glob, mime, flags] = self.entry(entries, middle)?;
            match self.text(glob)?.to_bytes().cmp(target) {
                std::cmp::Ordering::Less => low = middle.checked_add(1)?,
                std::cmp::Ordering::Greater => high = middle,
                std::cmp::Ordering::Equal => {
                    return self.literal_run(entries, count, middle, target, mime, flags);
                }
            }
        }
        Some(None)
    }

    // Scan every adjacent entry with the same literal; conflicting types or mixed case rules fall back to gio.
    fn literal_run(
        &self,
        entries: usize,
        count: usize,
        middle: usize,
        target: &[u8],
        mime: usize,
        flags: usize,
    ) -> Option<Option<(&str, usize)>> {
        let first_mime = self.mime(mime)?;
        let first_cs = flags & CASE_SENSITIVE != 0;
        let mut seen = 1usize;
        let mut left = middle;
        while left > 0 {
            left -= 1;
            let [glob, other_mime, other_flags] = self.entry(entries, left)?;
            if self.text(glob)?.to_bytes() != target {
                break;
            }
            seen = seen.checked_add(1)?;
            if seen > MAX_LITERAL_DUPES
                || self.mime(other_mime)? != first_mime
                || (other_flags & CASE_SENSITIVE != 0) != first_cs
            {
                return None;
            }
        }
        let mut right = middle.checked_add(1)?;
        while right < count {
            let [glob, other_mime, other_flags] = self.entry(entries, right)?;
            if self.text(glob)?.to_bytes() != target {
                break;
            }
            seen = seen.checked_add(1)?;
            if seen > MAX_LITERAL_DUPES
                || self.mime(other_mime)? != first_mime
                || (other_flags & CASE_SENSITIVE != 0) != first_cs
            {
                return None;
            }
            right = right.checked_add(1)?;
        }
        Some(Some((first_mime, flags)))
    }

    // A tree walked from the name's last character (UCS-4 code points); only the longest suffix that ends a glob counts.
    fn suffix<'a>(&'a self, name: &str, exact: bool, only: &mut Option<&'a str>) -> Option<()> {
        let list = self.number(SUFFIXES)?;
        let (mut count, mut nodes) = (self.number(list)?, self.number(list.checked_add(4)?)?);
        if !self.table_fits(nodes, count) {
            return None;
        }
        let mut longest = (0, 0);
        let mut scanned = 0usize;
        for (depth, ch) in name.chars().rev().enumerate() {
            if depth >= MAX_SUFFIX_DEPTH {
                return None;
            }
            if !ch.is_ascii() {
                // Non-ASCII suffix globs depend on GLib's own UTF-8/UCS-4 handling; leave them to gio.
                if count > 0 && self.entry(nodes, count - 1)?[0] >= 0x80 {
                    return None;
                }
                break;
            }
            let Some((children, first)) = self.child(count, nodes, u32::from(ch) as usize)? else {
                break;
            };
            if !self.table_fits(first, children) {
                return None;
            }
            (count, nodes) = (children, first);
            for index in 0..count {
                if index >= MAX_NODE_TERMINALS || scanned >= MAX_SUFFIX_SCANS {
                    return None;
                }
                scanned += 1;
                let [letter, _, flags] = self.entry(nodes, index)?;
                if letter != 0 {
                    break;
                }
                if exact || flags & CASE_SENSITIVE == 0 {
                    longest = (count, nodes);
                    break;
                }
            }
        }
        for index in 0..longest.0 {
            if index >= MAX_NODE_TERMINALS {
                return None;
            }
            let [letter, mime, flags] = self.entry(longest.1, index)?;
            if letter != 0 {
                break;
            }
            if exact || flags & CASE_SENSITIVE == 0 {
                agree(only, self.mime(mime)?)?;
            }
        }
        Some(())
    }

    // A node is its letter, its child count and its first child; a zero letter marks the end of a glob instead.
    fn child(&self, count: usize, nodes: usize, letter: usize) -> Option<Option<(usize, usize)>> {
        let (mut low, mut high) = (0, count);
        while low < high {
            let middle = low + (high - low) / 2;
            let [found, children, first] = self.entry(nodes, middle)?;
            match found.cmp(&letter) {
                std::cmp::Ordering::Less => low = middle.checked_add(1)?,
                std::cmp::Ordering::Greater => high = middle,
                std::cmp::Ordering::Equal => return Some(Some((children, first))),
            }
        }
        Some(None)
    }

    fn patterns<'a>(&'a self, name: &CStr, exact: bool, only: &mut Option<&'a str>) -> Option<()> {
        let list = self.number(PATTERNS)?;
        let count = self.number(list)?;
        let entries = list.checked_add(4)?;
        if count > MAX_PATTERNS || !self.table_fits(entries, count) {
            return None;
        }
        for index in 0..count {
            let [glob, mime, flags] = self.entry(entries, index)?;
            if !exact && flags & CASE_SENSITIVE != 0 {
                continue;
            }
            // SAFETY: text() returns a valid NUL-terminated CStr within MAX_TEXT_BYTES;
            // both CStr borrows stay valid for the call and fnmatch only reads them without retaining either pointer.
            if unsafe { fnmatch(self.text(glob)?.as_ptr(), name.as_ptr(), 0) } == 0 {
                agree(only, self.mime(mime)?)?;
            }
        }
        Some(())
    }
}

#[cfg(test)]
#[path = "menu_types_tests.rs"]
mod tests;
