use crate::backend::listing::{GioMeta, Listing};
use crate::backend::statx;
use crate::oflags::O_DIRECTORY;
use std::ffi::{c_char, CStr, CString};
use std::fs::File;
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::{ffi::OsStrExt, fs::OpenOptionsExt};
use std::path::Path;
use std::sync::OnceLock;
use std::time::Instant;

pub use super::metarow::Meta;

// The st_mode file-type bits, plus the two types a thumbnail request can reach: a regular file, or a symlink whose target is stat'd when the row is asked for.
pub(crate) const S_IFMT: u32 = 0o170000;
const S_IFREG: u32 = 0o100000;
pub(crate) const S_IFLNK: u32 = 0o120000;

// A fifo, socket or device node named like a video would block a decoder for its whole timeout, so no such row is offered; see AGENTS.md "Thumbnail requests".
pub fn thumbnailable(mode: u32) -> bool {
    mode & S_IFMT == S_IFREG || mode & S_IFMT == S_IFLNK
}

// The pass runs serially until it has spent SLOW_PASS_MS; see AGENTS.md "Two-phase listing".
pub const SLOW_PASS_MS: f64 = 10.0;
// Warm local stat crosses over around 800 rows; a wedging mount threads even for a few rows.
const READ_PARALLEL_ROWS: usize = 768;
const STAT_THREADS: usize = 8;
// Stack scratch for one basename plus NUL; longer names fall back to a heap CString.
const NAME_BUF_BYTES: usize = 512;
// Initial readlinkat buffer; doubles when a symlink target fills it.
const READLINK_INIT_BYTES: usize = 256;

type NameBuffer = [u8; NAME_BUF_BYTES];

pub(in crate::backend) struct StatDirectory<'a> {
    base: &'a Path,
    dir: OnceLock<Option<File>>,
    defer_links: bool,
    // The rows a server answers for, which this pass leaves to the reader.
    reach: Option<&'a Reach<'a>>,
}

impl<'a> StatDirectory<'a> {
    fn new(base: &'a Path) -> Self {
        Self::reaching(base, None)
    }

    fn reaching(base: &'a Path, reach: Option<&'a Reach<'a>>) -> Self {
        Self {
            base,
            dir: OnceLock::new(),
            defer_links: false,
            reach,
        }
    }

    fn with_entry<T>(
        &self,
        name: &str,
        buf: &mut NameBuffer,
        stat: impl FnOnce(RawFd, &CStr) -> Option<T>,
    ) -> Option<T> {
        if self.reach.is_some_and(|reach| reach.holds(name)) {
            return None;
        }
        let path = flea::bytename::text_path(name);
        let bytes = path.as_os_str().as_bytes();
        if !bytes.is_empty() && bytes.len() < buf.len() && !bytes.contains(&b'/') {
            buf[..bytes.len()].copy_from_slice(bytes);
            buf[bytes.len()] = 0;
            let name = CStr::from_bytes_with_nul(&buf[..=bytes.len()]).ok()?;
            // std adds O_CLOEXEC. Leave cached rows and nested paths free of the directory open.
            let dir = self.dir.get_or_init(|| {
                File::options()
                    .read(true)
                    .custom_flags(O_DIRECTORY)
                    .open(self.base)
                    .ok()
            });
            if let Some(dir) = dir {
                return stat(dir.as_raw_fd(), name);
            }
        }
        let path = self.base.join(path);
        let path = CString::new(path.as_os_str().as_bytes()).ok()?;
        stat(statx::AT_FDCWD, &path)
    }
}

unsafe extern "C" {
    fn readlinkat(fd: RawFd, path: *const c_char, buf: *mut u8, size: usize) -> isize;
}

fn link_text_at(fd: RawFd, name: &CStr) -> String {
    let mut target = vec![0; READLINK_INIT_BYTES];
    loop {
        let len = unsafe { readlinkat(fd, name.as_ptr(), target.as_mut_ptr(), target.len()) };
        if len < 0 {
            return String::new();
        }
        if (len as usize) < target.len() {
            target.truncate(len as usize);
            return String::from_utf8_lossy(&target).into_owned();
        }
        target.resize(target.len() * 2, 0);
    }
}

// Phase 2 stats only what a window asked for, see AGENTS.md "Two-phase listing".
pub fn stat_range(base: &Path, l: &Listing, start: usize, count: usize) -> (Vec<Meta>, f64) {
    stat_range_at(base, l, start, count, SLOW_PASS_MS)
}

// slow_ms is the pass cost above which the remainder goes to threads; tests pass 0 or infinity.
fn stat_range_at(
    base: &Path,
    l: &Listing,
    start: usize,
    count: usize,
    slow_ms: f64,
) -> (Vec<Meta>, f64) {
    let end = start.saturating_add(count).min(l.len());
    reach::pass(base, l, start.min(end)..end, meta_one, |mut dir| {
        dir.defer_links = l.search_links;
        stat_range_with(base, l, start, count, slow_ms, |name, buf| {
            meta_one(&dir, name, buf)
        })
    })
}

// The test seam: stat names the per-row function, so a counting or slow stub observes the trigger.
fn stat_range_with(
    base: &Path,
    l: &Listing,
    start: usize,
    count: usize,
    slow_ms: f64,
    stat: impl Fn(&str, &mut NameBuffer) -> Meta + Sync,
) -> (Vec<Meta>, f64) {
    let end = start.saturating_add(count).min(l.len());
    let start = start.min(end);
    stat_pass(
        start,
        end,
        slow_ms,
        || l.threaded_cached(base),
        |i, buf| cached_or(base, l, i, buf, &stat),
    )
}

// Rows run serially until the pass spends slow_ms, then the rest go to threads if the gate allows; the gate is asked only past the threshold.
fn stat_pass(
    start: usize,
    end: usize,
    slow_ms: f64,
    threaded: impl Fn() -> bool,
    row: impl Fn(usize, &mut NameBuffer) -> Meta + Sync,
) -> (Vec<Meta>, f64) {
    let t = Instant::now();
    let mut out = Vec::with_capacity(end - start);
    let mut buf = [0; NAME_BUF_BYTES];
    for i in start..end {
        out.push(row(i, &mut buf));
        let elapsed_ms = t.elapsed().as_secs_f64() * 1000.0;
        if elapsed_ms >= slow_ms && end - (i + 1) > 1 && threaded() {
            out.extend(stat_parallel(i + 1, end, &row));
            break;
        }
    }
    (out, t.elapsed().as_secs_f64() * 1000.0)
}

// A prefetched gio row answers from its store, a symlink paying one follow-stat; anything else runs the injected stat.
fn cached_or(
    base: &Path,
    l: &Listing,
    i: usize,
    buf: &mut NameBuffer,
    stat: &(impl Fn(&str, &mut NameBuffer) -> Meta + Sync),
) -> Meta {
    let name = l.name(i);
    if let Some(g) = l.gio_for(i) {
        let target_is_dir = !l.search_links
            && linked_dir(base, name, l.spans.get(i).is_some_and(|s| s.is_symlink()));
        return Meta {
            ino: None,
            birth: None,
            size: g.size,
            mtime: g.mtime,
            mode: g.mode,
            target_is_dir,
            target: l.gio_target(g.name_off).to_string(),
            dev: l.base_dev,
        };
    }
    stat(name, buf)
}

// corner: a cached symlink pays meta_one's one follow-stat so a linked folder draws as one; no other kind stats.
fn linked_dir(base: &Path, name: &str, is_symlink: bool) -> bool {
    is_symlink
        && statx::target(&base.join(flea::bytename::text_path(name))).is_some_and(|t| t.is_dir())
}

// Contiguous chunks, joined in order, so the rows come back exactly as the serial walk returns them.
fn stat_parallel(
    start: usize,
    end: usize,
    row: &(impl Fn(usize, &mut NameBuffer) -> Meta + Sync),
) -> Vec<Meta> {
    let threads = STAT_THREADS.min(end - start);
    let chunk = (end - start).div_ceil(threads);
    std::thread::scope(|s| {
        let handles: Vec<_> = (0..threads)
            .map(|k| {
                let from = (start + k * chunk).min(end);
                let to = (from + chunk).min(end);
                (
                    from,
                    to,
                    s.spawn(move || {
                        let mut buf = [0; NAME_BUF_BYTES];
                        (from..to).map(|i| row(i, &mut buf)).collect::<Vec<Meta>>()
                    }),
                )
            })
            .collect();
        let mut out = Vec::with_capacity(end - start);
        for (from, to, h) in handles {
            // corner: a thread that panicked still owes its rows, so they report zeroes like a vanished row.
            out.extend(
                h.join()
                    .unwrap_or_else(|_| (from..to).map(|_| zeroes()).collect()),
            );
        }
        out
    })
}

#[cfg(test)]
thread_local! { pub(crate) static SEARCH_STAT_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

fn meta_one(dir: &StatDirectory<'_>, name: &str, buf: &mut NameBuffer) -> Meta {
    #[cfg(test)]
    SEARCH_STAT_CALLS.with(|calls| calls.set(calls.get() + 1));
    // corner: a row that vanished between listing and stat reports zeroes, see AGENTS.md. No row stat mounts an automount point (#486).
    let row = name;
    dir.with_entry(name, buf, |fd, name| {
        let m = statx::statx_at(fd, name, statx::STATX_ROW)?.facts();
        let is_link = m.is_symlink();
        // Link text belongs to the row even when the target stat is deferred.
        let target = if is_link {
            link_text_at(fd, name)
        } else {
            String::new()
        };
        // Search defers target stats to its bounded window probes.
        let target_is_dir = is_link
            && !dir.defer_links
            && !dir.reach.is_some_and(|reach| reach.leads_away(row, &target))
            && statx::target_is_dir_at(fd, name);
        Some(Meta {
            ino: Some(m.ino),
            birth: m.birth,
            size: m.size,
            mtime: m.mtime.0,
            mode: m.mode,
            target_is_dir,
            target,
            dev: m.dev,
        })
    })
    .unwrap_or_else(zeroes)
}

// mode 0 needs no flag beside it: a real st_mode always carries its file-type bits, so
// 0 is outside the domain and is itself the "I could not look" marker for the whole row.
fn zeroes() -> Meta {
    Meta::default()
}

#[path = "rowreach.rs"]
pub(in crate::backend) mod reach;
use reach::Reach;

#[path = "meta_netfs.rs"]
mod netfs_pass;
#[path = "meta_remote.rs"]
mod remote;
pub(super) use remote::drain_dir;
#[path = "meta_window.rs"]
mod window;
#[cfg(test)]
pub(super) use window::{stat_window_rows, stat_window_rows_with};
pub(crate) use window::{
    lost_window, stat_window_rows_paced, stat_window_rows_remote, with_pace,
};
pub use window::{window_rows, CachedRow, WindowRow};

// What a sort by size or date reads for every row: the same lstat stat_range makes, without the
// symlink's second stat, because an order needs no icon.
#[derive(Clone, Copy, Debug, Default)]
pub struct Stat {
    pub size: u64,
    pub mtime: i64,
}

// A group sort's metadata pass already read by the caller, so each group sorts without a second pass.
#[derive(Clone, Copy)]
pub(crate) enum PreStat<'a> {
    None,
    Stats(&'a [Stat]),
    Born(&'a [Option<(i64, u32)>]),
}

fn stat_workers() -> usize {
    static WORKERS: OnceLock<usize> = OnceLock::new();
    *WORKERS.get_or_init(|| {
        std::thread::available_parallelism()
            .map(|w| w.get())
            .unwrap_or(1)
    })
}

// The metadata pass: every row once, in listing order, so the caller's index i is row i. Split
// across the cores because the pass is IO-bound cold, measured at 1005 ms serial against
// 282 ms on twelve threads at 100k rows; available_parallelism follows the affinity mask, so
// `taskset -c 0` is how the serial figure is taken from the same binary.
pub fn stat_all(base: &Path, l: &Listing) -> (Vec<Stat>, f64) {
    let t = Instant::now();
    let flat = l.gio_meta.is_empty() && l.len() > 1 && !l.names.as_bytes().contains(&b'/');
    let open = (flat && netfs_pass::reads_plus(base))
        .then(|| netfs_pass::warm_readdirplus(base, window::current_pace().as_deref()))
        .flatten();
    let dont_sync = open.is_some();
    let (stats, _) = reach::pass(base, l, 0..l.len(), stat_one, |dir| {
        if let Some(open) = open {
            let _ = dir.dir.set(Some(open));
        }
        stat_all_at(Some(base), l, !dont_sync, |_, name, buf| {
            stat_one_with(&dir, name, buf, dont_sync)
        })
    });
    (stats, t.elapsed().as_secs_f64() * 1000.0)
}

// The seam the kept pass and the tests share: a prefetched gio listing answers from its store with no stat at all.
#[cfg(test)]
fn stat_all_with(
    l: &Listing,
    stat: impl Fn(usize, &str, &mut NameBuffer) -> Stat + Sync,
) -> (Vec<Stat>, f64) {
    stat_all_at(None, l, true, stat)
}

fn stat_all_at(
    base: Option<&Path>,
    l: &Listing,
    remote_early: bool,
    stat: impl Fn(usize, &str, &mut NameBuffer) -> Stat + Sync,
) -> (Vec<Stat>, f64) {
    let cached = |g: &GioMeta| Stat {
        size: g.size,
        mtime: g.mtime,
    };
    let early = remote_early
        && l.gio_meta.is_empty()
        && l.len() > 1
        && l.len() < READ_PARALLEL_ROWS
        && base.is_some_and(early_threads);
    read_all_at(base, l, Stat { size: 0, mtime: 0 }, cached, stat, early)
}

// A network or FUSE mount pays a round trip per stat, so one fast row proves nothing there.
// Uses the thread-local POLLPRI-cached mount table so sorting many small folders reads mountinfo at most once.
fn early_threads(base: &Path) -> bool {
    crate::backend::iomount::mount_table().is_ok_and(|table| table.is_remote(base))
}

// One value per row in listing order: a gio row answers from `cached`, every other row from `read`.
#[cfg(test)]
fn read_all<T: Clone + Send>(
    l: &Listing,
    empty: T,
    cached: impl Fn(&GioMeta) -> T,
    read: impl Fn(usize, &str, &mut NameBuffer) -> T + Sync,
    early: bool,
) -> (Vec<T>, f64) {
    read_all_at(None, l, empty, cached, read, early)
}

fn read_all_at<T: Clone + Send>(
    base: Option<&Path>,
    l: &Listing,
    empty: T,
    cached: impl Fn(&GioMeta) -> T,
    read: impl Fn(usize, &str, &mut NameBuffer) -> T + Sync,
    early: bool,
) -> (Vec<T>, f64) {
    let t = Instant::now();
    let n = l.len();
    let pace = window::current_pace();
    if let Some(done) = remote::try_read_all(base, l, &empty, pace.as_deref(), &read) {
        return done;
    }
    let stopped = || pace.as_ref().is_some_and(|pace| pace.stopped());
    let read = |i: usize, name: &str, buf: &mut NameBuffer| {
        let value = read(i, name, buf);
        pace.iter().for_each(|pace| pace.beat());
        value
    };
    if !l.gio_meta.is_empty() {
        let mut buf = [0; NAME_BUF_BYTES];
        let out: Vec<T> = (0..n)
            .map(|i| match l.gio_for(i) {
                Some(g) => cached(g),
                None if stopped() => empty.clone(),
                None => read(i, l.name(i), &mut buf),
            })
            .collect();
        return (out, t.elapsed().as_secs_f64() * 1000.0);
    }
    if (early && n > 1) || n >= READ_PARALLEL_ROWS {
        read_parallel(l, empty, read, &stopped, t)
    } else {
        read_serial(l, empty, read, &stopped, t)
    }
}

fn read_parallel<T: Clone + Send>(
    l: &Listing,
    empty: T,
    read: impl Fn(usize, &str, &mut NameBuffer) -> T + Sync,
    stopped: &(impl Fn() -> bool + Sync),
    t: Instant,
) -> (Vec<T>, f64) {
    let mut out = vec![empty; l.len()];
    read_chunks(l, &mut out, 0, &read, stopped);
    (out, t.elapsed().as_secs_f64() * 1000.0)
}

#[inline(never)]
fn read_serial<T: Clone + Send>(
    l: &Listing,
    empty: T,
    read: impl Fn(usize, &str, &mut NameBuffer) -> T + Sync,
    stopped: &(impl Fn() -> bool + Sync),
    t: Instant,
) -> (Vec<T>, f64) {
    let n = l.len();
    let mut out = vec![empty; n];
    let mut parallel_from = n;
    let mut buf = [0; NAME_BUF_BYTES];
    for (i, slot) in out.iter_mut().enumerate() {
        if stopped() {
            break;
        }
        *slot = read(i, l.name(i), &mut buf);
        let check = i < 8 || (i & 63) == 0;
        if check && n - (i + 1) > 1 && t.elapsed().as_secs_f64() * 1000.0 >= SLOW_PASS_MS {
            parallel_from = i + 1;
            break;
        }
    }
    if parallel_from < n {
        read_chunks(l, &mut out[parallel_from..], parallel_from, &read, stopped);
    }
    (out, t.elapsed().as_secs_f64() * 1000.0)
}

pub(super) fn read_chunks<T: Send>(
    l: &Listing,
    out: &mut [T],
    start: usize,
    read: &(impl Fn(usize, &str, &mut NameBuffer) -> T + Sync),
    stopped: &(impl Fn() -> bool + Sync),
) {
    if out.is_empty() || stopped() {
        return;
    }
    let workers = stat_workers().min(out.len());
    // Ceiling division, so every row lands in exactly one chunk; max(1) keeps chunks_mut off zero.
    let per_worker = out.len().div_ceil(workers).max(1);
    std::thread::scope(|s| {
        for (k, slots) in out.chunks_mut(per_worker).enumerate() {
            let first = start + k * per_worker;
            s.spawn(move || {
                let mut buf = [0; NAME_BUF_BYTES];
                for (j, slot) in slots.iter_mut().enumerate() {
                    if stopped() {
                        break;
                    }
                    *slot = read(first + j, l.name(first + j), &mut buf);
                }
            });
        }
    });
}

#[path = "meta_groups.rs"]
mod groups;
pub(crate) use groups::{stat_btime_groups, stat_groups};

// corner: a row that vanished between listing and stat reports zeroes, the same zeroes stat_range sends.
fn stat_one(dir: &StatDirectory<'_>, name: &str, buf: &mut NameBuffer) -> Stat {
    stat_one_with(dir, name, buf, false)
}

fn stat_one_with(dir: &StatDirectory<'_>, name: &str, buf: &mut NameBuffer, dont_sync: bool) -> Stat {
    let call = if dont_sync { statx::statx_at_dont_sync } else { statx::statx_at };
    let (size, mtime) = dir
        .with_entry(name, buf, |fd, name| call(fd, name, statx::STATX_SORT).map(|out| out.size_and_mtime()))
        .unwrap_or_default();
    Stat { size, mtime }
}

// The birth-time pass for btime sorts: never follows links, automounts, or fakes from ctime/mtime.
pub fn stat_all_btime(base: &Path, l: &Listing) -> (Vec<Option<(i64, u32)>>, f64) {
    let early =
        l.gio_meta.is_empty() && l.len() > 1 && l.len() < READ_PARALLEL_ROWS && early_threads(base);
    // The gio store carries no creation time, so a cached row stays unavailable without a stat.
    reach::pass(base, l, 0..l.len(), stat_btime_one, |dir| {
        let read = |_, name: &str, buf: &mut NameBuffer| stat_btime_one(&dir, name, buf);
        read_all_at(Some(base), l, None, |_| None, read, early)
    })
}

// The same sync mode as stat_one and the row's own `b`, so a network listing orders by the times it shows.
fn stat_btime_one(dir: &StatDirectory<'_>, name: &str, buf: &mut NameBuffer) -> Option<(i64, u32)> {
    dir.with_entry(name, buf, |fd, name| {
        statx::statx_at(fd, name, statx::STATX_BTIME)
            .and_then(|out| super::birthtime::decode(&out.0))
    })
}

#[path = "sortstats.rs"]
mod sortstats;
pub(in crate::backend) use sortstats::{stats_for, SortStats};

#[cfg(test)]
#[path = "meta_pass_tests.rs"]
mod pass_tests;
#[cfg(test)]
#[path = "meta_tests.rs"]
mod tests;
