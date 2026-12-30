// One buffer plus a span each, see AGENTS.md "Why the listing is an arena".
use foldhash::quality::RandomState;
use super::scan::{S_IFMT, S_IFREG};
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;

type HashMap<K, V> = std::collections::HashMap<K, V, RandomState>;

// One gio row's figures in 24 bytes, keyed by its span's name offset, which every sort carries along.
#[derive(Clone, Copy, Debug)]
pub struct GioMeta {
    pub name_off: u32,
    pub mode: u32,
    pub size: u64,
    pub mtime: i64,
}

// A symlink row's target keyed by the same offset; only symlink rows have one.
#[derive(Clone, Debug)]
pub struct GioTarget {
    pub name_off: u32,
    pub target: String,
}

// Below glibc's 128 KiB M_MMAP_THRESHOLD so normal folders avoid mmap/munmap pairs while large folders grow geometrically.
const NAME_RESERVE_BYTES: usize = 64 << 10;
const SPAN_RESERVE: usize = 4096;

// A u16 length holds paths as well as basenames, with room for both flags in an eight-byte span.
#[derive(Clone, Copy, Debug)]
pub struct Span {
    pub off: u32,
    pub len: u16,
    pub is_dir: bool,
    flags: u8,
}

impl Span {
    const SYMLINK: u8 = 1;
    const HIDDEN: u8 = 2;

    pub fn is_symlink(self) -> bool {
        self.flags & Self::SYMLINK != 0
    }

    pub fn rule_hidden(self) -> bool {
        self.flags & Self::HIDDEN != 0
    }

    pub fn mark_hidden(&mut self) {
        self.flags |= Self::HIDDEN;
    }
}

#[derive(Debug, Clone)]
pub struct Listing {
    // Each folder open in place by its row name, with what its own read answered.
    pub outline_open: std::collections::BTreeMap<String, super::outline::Opened>,
    pub outline_watches: Vec<i32>,
    pub(super) search_reset: Option<super::listwork::folder::Stamp>,
    pub(super) search_links: bool,
    // A history row can name a file on any mount, including a local FUSE drive.
    pub(super) named_paths: bool,
    // The figures the last size or date sort read, kept while the folder stays unchanged.
    pub(super) sort_stats: Option<std::sync::Arc<super::meta::SortStats>>,
    pub names: String,
    pub spans: Vec<Span>,
    // Empty for readdir listings; the gvfs path fills it, so local rows pay no store.
    pub gio_meta: Vec<GioMeta>,
    pub gio_targets: Vec<GioTarget>,
    // The directory's device and writability once per listing; cached rows and sorts reuse them.
    pub base_dev: u64,
    pub base_ino: Option<u64>,
    pub base_writable: Option<bool>,
    // The slow-pass answer, read from mountinfo once when a pass first crosses SLOW_PASS_MS.
    thread_hint: OnceLock<bool>,
    pub(super) row_recovery: OnceLock<std::sync::Arc<super::meta::reach::Recovery>>,
    // Folder read time (or full search walk upper bound) in ms, used to judge whether one sshfs refill pays safely.
    pub(crate) read_ms: Option<f64>,
    // Entry count paired with read_ms to reject cached sshfs replays: scan counts all entries
    // including hidden, while search counts post-hidden entries (and session search carries no read_ms).
    pub(crate) read_rows: usize,
    // Set once when an sshfs folder read did not warm stats (cache=no), so this listing never retries it.
    refill_skip: OnceLock<()>,
}

impl Listing {
    pub fn new() -> Listing {
        Listing::with_reserve(NAME_RESERVE_BYTES, SPAN_RESERVE)
    }

    // Zero-allocation empty listing for startup and cleared placeholders so idle windows reserve no 96 KiB arena.
    pub fn empty() -> Listing {
        Listing::with_reserve(0, 0)
    }

    // A result list sized to its rows: a short answer's arena stays under the mmap threshold, so it costs no mmap.
    pub fn with_reserve(names: usize, rows: usize) -> Listing {
        Listing {
            outline_open: Default::default(),
            outline_watches: Vec::new(),
            search_reset: None,
            search_links: false,
            named_paths: false,
            sort_stats: None,
            names: String::with_capacity(names),
            spans: Vec::with_capacity(rows),
            gio_meta: Vec::new(),
            gio_targets: Vec::new(),
            base_dev: 0,
            base_ino: None,
            base_writable: None,
            thread_hint: OnceLock::new(),
            row_recovery: OnceLock::new(),
            read_ms: None,
            read_rows: 0,
            refill_skip: OnceLock::new(),
        }
    }

    pub(crate) fn refill_skipped(&self) -> bool {
        self.refill_skip.get().is_some()
    }

    pub(crate) fn mark_refill_skip(&self) {
        let _ = self.refill_skip.set(());
    }

    // An outline rebuilds the rows; the folder they came from stays the same.
    pub fn keep_base(&mut self, from: &Listing) {
        (self.base_dev, self.base_ino, self.base_writable) = (from.base_dev, from.base_ino, from.base_writable);
        self.row_recovery = from.row_recovery.clone();
    }

    // Whether dropping this listing closes an inotify descriptor.
    pub(in crate::backend) fn guarded(&self) -> bool {
        self.search_reset.is_some() || self.sort_stats.as_ref().is_some_and(|held| held.watched())
    }

    // No watch vouches for a share's figures, so a change Flea knows of ends them; a watched folder's own watch does that.
    pub(in crate::backend) fn forget_unwatched_stats(&mut self) {
        self.sort_stats.take_if(|held| !held.watched());
    }

    // corner: u32 offsets cap the arena at 4 GiB of names, see AGENTS.md.
    #[cfg(test)]
    pub fn push(&mut self, name: &str, is_dir: bool) {
        self.push_entry(name, is_dir, false);
    }

    pub(crate) fn push_search_entry(
        &mut self,
        name: &str,
        is_dir: bool,
        rule_hidden: bool,
    ) -> Option<usize> {
        let row = self.push_entry(name, is_dir, false)?;
        if rule_hidden {
            self.spans[row].mark_hidden();
        }
        Some(row)
    }

    pub(crate) fn push_search_rows(
        &mut self,
        rows: &[super::searchreq::SearchRow],
        gio_rows: &[super::searchindex::GioRow],
    ) {
        let mut gio_iter = gio_rows.iter().peekable();
        for (idx, (name, is_dir, rule_hidden)) in rows.iter().enumerate() {
            let gio = gio_iter.next_if(|(at, _, _, _)| *at == idx);
            let is_symlink = gio.is_some_and(|(_, _, link, _)| *link);
            let Some(row) = self.push_entry(name, *is_dir, is_symlink) else {
                continue;
            };
            if *rule_hidden {
                self.spans[row].mark_hidden();
            }
            if let Some((_, stat, is_symlink, target)) = gio {
                let name_off = self.spans[row].off;
                self.gio_meta.push(GioMeta { name_off, mode: stat.mode, size: stat.size, mtime: stat.mtime });
                if *is_symlink && !target.is_empty() {
                    self.gio_targets.push(GioTarget { name_off, target: target.clone() });
                }
            }
        }
    }

    // Returns the new row index if its name fits in the span and arena.
    pub fn push_entry(&mut self, name: &str, is_dir: bool, is_symlink: bool) -> Option<usize> {
        let len = u16::try_from(name.len()).ok()?;
        if self.names.len() > u32::MAX as usize - usize::from(len) {
            return None;
        }
        let off = self.names.len() as u32;
        self.names.push_str(name);
        self.spans.push(Span {
            off,
            len,
            is_dir,
            flags: u8::from(is_symlink) * Span::SYMLINK,
        });
        Some(self.spans.len() - 1)
    }

    // Return unused arena and span capacity once a listing is built.
    pub fn trim(&mut self) {
        self.names.shrink_to_fit();
        self.spans.shrink_to_fit();
    }

    // The row's wire text: its name, or for a name that is not UTF-8 the exact spelling src/bytename.rs writes.
    pub fn name(&self, i: usize) -> &str {
        let s = &self.spans[i];
        &self.names[s.off as usize..s.off as usize + s.len as usize]
    }

    // The exact file a row names under base; every filesystem call on a row goes through here, never base.join(name).
    pub fn path(&self, base: &Path, i: usize) -> PathBuf {
        base.join(flea::bytename::text_path(self.name(i)))
    }

    // The seam: callers ask the listing; spans is public only because sort borrows it.
    pub fn is_dir(&self, i: usize) -> bool {
        self.spans[i].is_dir
    }

    // A cached gio row by its listing index: the span's offset binary searched in build order.
    pub fn gio_for(&self, i: usize) -> Option<&GioMeta> {
        let off = self.spans.get(i)?.off;
        self.gio_meta
            .binary_search_by_key(&off, |m| m.name_off)
            .ok()
            .map(|at| &self.gio_meta[at])
    }

    // A cached symlink's target by the same offset; empty for every other row.
    pub fn gio_target(&self, name_off: u32) -> &str {
        self.gio_targets
            .binary_search_by_key(&name_off, |t| t.name_off)
            .ok()
            .map(|at| self.gio_targets[at].target.as_str())
            .unwrap_or("")
    }

    // The first row that is a plain file, never a folder, symlink or special file a gvfs row names by its mode.
    pub fn first_plain_file(&self) -> Option<&str> {
        (0..self.len())
            .find(|&i| {
                !self.spans[i].is_dir
                    && !self.spans[i].is_symlink()
                    && self.gio_for(i).is_none_or(|m| m.mode & S_IFMT == S_IFREG)
            })
            .map(|i| self.name(i))
    }

    pub fn len(&self) -> usize {
        self.spans.len()
    }

    // Locate only names already in this listing; no filesystem access or symlink resolution.
    pub fn index_of(&self, base: &Path, path: &Path) -> Option<usize> {
        let name = relative_name(base, path)?;
        (0..self.len()).find(|&index| self.name(index) == name)
    }

    // Sample input: with 668 rows and a 330-row window, selecting row 667 starts at 338 to show it; selecting row 167 starts at 0.
    pub fn first_start(&self, base: &Path, select: Option<&str>, first: usize) -> usize {
        match select.and_then(|path| self.index_of(base, Path::new(path))) {
            Some(at) if first > 0 && at >= first => {
                at.saturating_sub(first / 2).min(self.len() - first)
            }
            _ => 0,
        }
    }

    pub fn indices_of<'a>(&self, base: &Path, paths: &'a [String]) -> Vec<(&'a str, usize)> {
        let mut wanted: HashMap<std::borrow::Cow<'a, str>, &str> = paths
            .iter()
            .filter_map(|path| {
                relative_name(base, Path::new(path)).map(|name| (name, path.as_str()))
            })
            .collect();
        let mut found = Vec::new();
        for index in 0..self.len() {
            if let Some(path) = wanted.remove(self.name(index)) {
                found.push((path, index));
            }
            if wanted.is_empty() {
                break;
            }
        }
        found
    }

    pub fn gio_for_paths(&self, base: &Path, paths: &[String]) -> Vec<Option<GioMeta>> {
        if self.gio_meta.is_empty() || paths.is_empty() {
            return Vec::new();
        }
        if paths.len() == 1 {
            let one = self
                .index_of(base, Path::new(&paths[0]))
                .and_then(|i| self.gio_for(i).copied());
            return vec![one];
        }
        let mut by_name: HashMap<std::borrow::Cow<'_, str>, Vec<usize>> =
            HashMap::with_capacity_and_hasher(paths.len(), RandomState::default());
        for (slot, path) in paths.iter().enumerate() {
            if let Some(name) = relative_name(base, Path::new(path)) {
                by_name.entry(name).or_default().push(slot);
            }
        }
        let mut out = vec![None; paths.len()];
        let mut left = by_name.len();
        for index in 0..self.len() {
            if left == 0 {
                break;
            }
            if let Some(slots) = by_name.remove(self.name(index)) {
                let meta = self.gio_for(index).copied();
                for slot in slots {
                    out[slot] = meta;
                }
                left -= 1;
            }
        }
        out
    }
}

// The row text a path names under base, whether the path is wire text or the exact bytes, so both meet as bytes.
fn relative_name<'a>(base: &Path, path: &'a Path) -> Option<std::borrow::Cow<'a, str>> {
    use std::borrow::Cow;
    if !base.is_absolute() || !path.is_absolute() {
        return None;
    }
    let normal = |relative: &Path| {
        relative
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
    };
    match path
        .to_str()
        .map(flea::bytename::text_path)
        .unwrap_or(Cow::Borrowed(path))
    {
        Cow::Borrowed(exact) => {
            let relative = exact.strip_prefix(base).ok()?;
            normal(relative).then(|| flea::bytename::path_text(relative))
        }
        Cow::Owned(exact) => {
            let relative = exact.strip_prefix(base).ok()?;
            normal(relative).then(|| Cow::Owned(flea::bytename::path_text(relative).into_owned()))
        }
    }
}

// Sample input: Some("vfat") answers false, Some("nfs") and None answer true.
pub fn threaded_for_fstype(fstype: Option<&str>) -> bool {
    !matches!(fstype, Some("vfat") | Some("exfat"))
}

impl Listing {
    // Cached per listing, and only a slow pass asks: one stat of the folder and one mountinfo read, never a statfs.
    pub fn threaded_cached(&self, base: &Path) -> bool {
        *self.thread_hint.get_or_init(|| {
            let dev = std::fs::metadata(base)
                .map(|m| std::os::unix::fs::MetadataExt::dev(&m))
                .unwrap_or(0);
            let body = flea::mount_table::read().unwrap_or_default();
            decide(dev, &body)
        })
    }

    // The gate the window worker carries beside its rows, read off the already-parsed mount table with no stat.
    pub fn threaded_cached_with(&self, body: &str) -> bool {
        *self.thread_hint.get_or_init(|| decide(self.base_dev, body))
    }
}

#[path = "listingdiff.rs"]
mod diff;
pub use diff::changed_count;

// vfat and exfat stay serial; a device mountinfo does not name threads as today.
fn decide(dev: u64, body: &str) -> bool {
    threaded_for_fstype(super::mountinfo::fstype_for_dev(dev, body).as_deref())
}

#[cfg(test)]
#[path = "listing_tests.rs"]
mod tests;
