use crate::backend::listing::Listing;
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
const STAT_THREADS: usize = 8;
// Stack scratch for one basename plus NUL; longer names fall back to a heap CString.
const NAME_BUF_BYTES: usize = 512;
// Initial readlinkat buffer; doubles when a symlink target fills it.
const READLINK_INIT_BYTES: usize = 256;

type NameBuffer = [u8; NAME_BUF_BYTES];

struct StatDirectory<'a> {
    base: &'a Path,
    dir: OnceLock<Option<File>>,
    defer_links: bool,
}

impl<'a> StatDirectory<'a> {
    fn new(base: &'a Path) -> Self {
        Self {
            base,
            dir: OnceLock::new(),
            defer_links: false,
        }
    }

    fn with_entry<T>(
        &self,
        name: &str,
        buf: &mut NameBuffer,
        stat: impl FnOnce(RawFd, &CStr) -> Option<T>,
    ) -> Option<T> {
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
    let mut dir = StatDirectory::new(base);
    dir.defer_links = l.search_links;
    stat_range_with(base, l, start, count, slow_ms, |name, buf| {
        meta_one(&dir, name, buf)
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
    dir.with_entry(name, buf, |fd, name| {
        let m = statx::statx_at(fd, name, statx::STATX_ROW)?.facts();
        let is_link = m.is_symlink();
        // Search defers target stats to its bounded window probes.
        let target_is_dir = is_link && !dir.defer_links && statx::target_is_dir_at(fd, name);
        // Link text belongs to the row even when the target stat is deferred.
        let target = if is_link {
            link_text_at(fd, name)
        } else {
            String::new()
        };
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
    Meta {
        ino: None,
        birth: None,
        size: 0,
        mtime: 0,
        mode: 0,
        target_is_dir: false,
        target: String::new(),
        dev: 0,
    }
}
// The rows of a window whose stat failed: names stay with the zeroes, clamped to the listing like window_rows.
pub(crate) fn lost_window(l: &Listing, start: usize, count: usize) -> Vec<Meta> {
    let end = start.saturating_add(count).min(l.len());
    (start.min(end)..end).map(|_| zeroes()).collect()
}

#[path = "meta_window.rs"]
mod window;
pub use window::{stat_window_rows, window_rows, CachedRow};
#[cfg(test)]
use window::{stat_window_rows_with, WindowRow};

// What a sort by size or date reads for every row: the same lstat stat_range makes, without the
// symlink's second stat, because an order needs no icon.
#[derive(Clone, Copy)]
pub struct Stat {
    pub size: u64,
    pub mtime: i64,
}

// The metadata pass: every row once, in listing order, so the caller's index i is row i. Split
// across the cores because the pass is IO-bound cold, measured at 1005 ms serial against
// 282 ms on twelve threads at 100k rows; available_parallelism follows the affinity mask, so
// `taskset -c 0` is how the serial figure is taken from the same binary.
pub fn stat_all(base: &Path, l: &Listing) -> (Vec<Stat>, f64) {
    let dir = StatDirectory::new(base);
    stat_all_with(l, |name, buf| stat_one(&dir, name, buf))
}

// The test seam: a prefetched gio listing answers from its store with no stat at all.
fn stat_all_with(
    l: &Listing,
    stat: impl Fn(&str, &mut NameBuffer) -> Stat + Sync,
) -> (Vec<Stat>, f64) {
    let t = Instant::now();
    let n = l.len();
    if !l.gio_meta.is_empty() {
        let mut buf = [0; NAME_BUF_BYTES];
        let out: Vec<Stat> = (0..n)
            .map(|i| match l.gio_for(i) {
                Some(g) => Stat {
                    size: g.size,
                    mtime: g.mtime,
                },
                None => stat(l.name(i), &mut buf),
            })
            .collect();
        return (out, t.elapsed().as_secs_f64() * 1000.0);
    }
    let mut out = vec![Stat { size: 0, mtime: 0 }; n];
    let workers = std::thread::available_parallelism()
        .map(|w| w.get())
        .unwrap_or(1);
    // Ceiling division, so every row lands in exactly one chunk; max(1) keeps chunks_mut off zero.
    let per_worker = n.div_ceil(workers).max(1);
    let stat_ref = &stat;
    std::thread::scope(|s| {
        for (k, slots) in out.chunks_mut(per_worker).enumerate() {
            let first = k * per_worker;
            s.spawn(move || {
                let mut buf = [0; NAME_BUF_BYTES];
                for (j, slot) in slots.iter_mut().enumerate() {
                    *slot = stat_ref(l.name(first + j), &mut buf);
                }
            });
        }
    });
    (out, t.elapsed().as_secs_f64() * 1000.0)
}

// corner: a row that vanished between listing and stat reports zeroes, the same zeroes stat_range sends.
fn stat_one(dir: &StatDirectory<'_>, name: &str, buf: &mut NameBuffer) -> Stat {
    let (size, mtime) = dir
        .with_entry(name, buf, |fd, name| {
            statx::statx_at(fd, name, statx::STATX_SORT).map(|out| out.size_and_mtime())
        })
        .unwrap_or_default();
    Stat { size, mtime }
}

// Parallel birth-time pass for btime sorts: never follows links, automounts, or fakes from ctime/mtime.
pub fn stat_all_btime(base: &Path, l: &Listing) -> (Vec<Option<(i64, u32)>>, f64) {
    let t = Instant::now();
    let n = l.len();
    let dir = StatDirectory::new(base);
    let mut out = vec![None; n];
    if !l.gio_meta.is_empty() {
        let mut buf = [0; NAME_BUF_BYTES];
        for (i, slot) in out.iter_mut().enumerate() {
            if l.gio_for(i).is_none() {
                *slot = stat_btime_one(&dir, l.name(i), &mut buf);
            }
        }
        return (out, t.elapsed().as_secs_f64() * 1000.0);
    }
    let workers = std::thread::available_parallelism()
        .map(|w| w.get())
        .unwrap_or(1);
    let per_worker = n.div_ceil(workers).max(1);
    let dir_ref = &dir;
    std::thread::scope(|s| {
        for (k, slots) in out.chunks_mut(per_worker).enumerate() {
            let first = k * per_worker;
            s.spawn(move || {
                let mut buf = [0; NAME_BUF_BYTES];
                for (j, slot) in slots.iter_mut().enumerate() {
                    *slot = stat_btime_one(dir_ref, l.name(first + j), &mut buf);
                }
            });
        }
    });
    (out, t.elapsed().as_secs_f64() * 1000.0)
}

fn stat_btime_one(dir: &StatDirectory<'_>, name: &str, buf: &mut NameBuffer) -> Option<(i64, u32)> {
    dir.with_entry(name, buf, |fd, name| {
        statx::call(
            fd,
            name,
            statx::AT_SYMLINK_NOFOLLOW | statx::AT_STATX_DONT_SYNC,
            statx::STATX_BTIME,
        )
        .and_then(|out| super::birthtime::decode(&out.0))
    })
}

#[cfg(test)]
#[path = "meta_pass_tests.rs"]
mod pass_tests;
#[cfg(test)]
#[path = "meta_tests.rs"]
mod tests;
