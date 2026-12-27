//! Viewport metadata and its adaptive parallel pass.
use super::{
    reach, statx, Listing, Meta, NameBuffer, StatDirectory, NAME_BUF_BYTES, SLOW_PASS_MS,
    STAT_THREADS,
};
use std::ffi::{c_char, CStr};
use std::os::fd::RawFd;
use std::path::Path;
use std::time::Instant;

// Phase 2 stats only what a window asked for, see AGENTS.md "Two-phase listing".
pub fn stat_range(base: &Path, l: &Listing, start: usize, count: usize) -> (Vec<Meta>, f64) {
    stat_range_at(base, l, start, count, SLOW_PASS_MS)
}

// slow_ms is the pass cost above which the remainder goes to threads; tests pass 0 or infinity.
pub(super) fn stat_range_at(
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
pub(super) fn stat_range_with(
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
pub(super) fn stat_pass(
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
            watch: None,
        };
    }
    stat(name, buf)
}

// corner: a cached symlink pays meta_one's one follow-stat so a linked folder draws as one; no other kind stats.
pub(super) fn linked_dir(base: &Path, name: &str, is_symlink: bool) -> bool {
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

// Initial readlinkat buffer; doubles when a symlink target fills it.
const READLINK_INIT_BYTES: usize = 256;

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

#[cfg(test)]
thread_local! { pub(crate) static SEARCH_STAT_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

pub(super) fn meta_one(dir: &StatDirectory<'_>, name: &str, buf: &mut NameBuffer) -> Meta {
    #[cfg(test)]
    SEARCH_STAT_CALLS.with(|calls| calls.set(calls.get() + 1));
    // corner: a row that vanished between listing and stat reports zeroes, see AGENTS.md. No row stat mounts an automount point (#486).
    let row = name;
    dir.with_entry(name, buf, |fd, name| {
        let stat = statx::statx_at(fd, name, statx::STATX_ROW)?;
        let m = stat.facts();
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
            && !dir
                .reach
                .is_some_and(|reach| reach.leads_away(row, &target))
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
            watch: Some(super::super::metarow::WatchFacts {
                links: stat.links(),
                ctime: m.ctime,
                target: None,
            }),
        })
    })
    .unwrap_or_else(zeroes)
}

// mode 0 needs no flag beside it: a real st_mode always carries its file-type bits, so
// 0 is outside the domain and is itself the "I could not look" marker for the whole row.
pub(super) fn zeroes() -> Meta {
    Meta::default()
}
