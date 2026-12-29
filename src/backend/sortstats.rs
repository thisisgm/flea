//! Sizes and dates kept with the listing they sorted, so a new direction or a return to that column reads no file again.
use super::{reach, stat_all, stat_all_at, stat_one, statx, NameBuffer, Stat, NAME_BUF_BYTES};
use crate::backend::listing::Listing;
use crate::backend::listwork::folder::FolderWatch;
use crate::backend::{extclass, iomount, mountinfo, netfs};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

// A write through a mapped page, or through a link made after the pass, raises no event here, so held figures also age out.
const HELD_FOR: Duration = Duration::from_secs(30);
// Mounts without inotify cannot notify on server-side edits, so held figures age out quickly while flips and column switches stay instant.
const UNWATCHED_HELD_FOR: Duration = Duration::from_secs(5);
// The folder's watch cannot vouch for a child folder's date or a hard-linked file, so those rows are read again. Past this many the parallel pass is quicker.
const REREAD_LIMIT: usize = 4096;

#[derive(Debug)]
enum Guard {
    Watched(FolderWatch),
    Unwatched(PathBuf),
}

#[derive(Debug)]
pub(in crate::backend) struct SortStats {
    // In arena order, which no sort changes.
    stats: Vec<Stat>,
    // Arena offsets, ascending, of the files another folder can write through a link.
    linked: Vec<u32>,
    arena: usize,
    guard: Guard,
    at: Instant,
}

// stat_all, answered from the listing's own figures while the folder is unchanged.
pub(in crate::backend) fn stats_for(base: &Path, l: &mut Listing) -> (Vec<Stat>, f64) {
    let start = Instant::now();
    if let Some(held) = l.sort_stats.take()
        && let Some(stats) = held.answer(base, l)
    {
        l.sort_stats = Some(held);
        return (stats, start.elapsed().as_secs_f64() * 1000.0);
    }
    // Armed before the pass it vouches for.
    let Some(watch) = watchable(base, l).then(|| FolderWatch::arm(base)).flatten() else {
        return if unwatched_share(base, l) {
            hold_unwatched(base, l)
        } else {
            stat_all(base, l)
        };
    };
    let (stats, ms, linked) = stat_linked(base, l);
    l.sort_stats = linked.map(|linked| {
        Arc::new(SortStats {
            stats: arena_order(l).map(|row| stats[row]).collect(),
            linked,
            arena: l.names.len(),
            guard: Guard::Watched(watch),
            at: start,
        })
    });
    (stats, ms)
}

fn folders(l: &Listing) -> usize {
    l.spans.iter().filter(|span| span.is_dir).count()
}

// A scanned folder on a share, where no watch reports what another computer writes.
fn unwatched_share(base: &Path, l: &Listing) -> bool {
    l.len() > 0
        && l.base_ino.is_some()
        && l.gio_meta.is_empty()
        && iomount::mountinfo().is_ok_and(|body| !sees_every_write(base, &body))
}

fn hold_unwatched(base: &Path, l: &mut Listing) -> (Vec<Stat>, f64) {
    let (stats, ms) = stat_all(base, l);
    // A pass that was stopped holds zeroes for the rows it never read.
    if !super::window::current_pace().is_some_and(|pace| pace.stopped()) {
        l.sort_stats = Some(Arc::new(SortStats {
            stats: arena_order(l).map(|row| stats[row]).collect(),
            linked: Vec::new(),
            arena: l.names.len(),
            guard: Guard::Unwatched(base.to_path_buf()),
            at: Instant::now(),
        }));
    }
    (stats, ms)
}

// Only a scanned local folder few of whose rows need reading again; a set of paths is no folder.
fn watchable(base: &Path, l: &Listing) -> bool {
    l.len() > 0
        && l.base_ino.is_some()
        && l.gio_meta.is_empty()
        && folders(l) <= REREAD_LIMIT
        && iomount::mountinfo().is_ok_and(|body| sees_every_write(base, &body))
}

// A share, a VM folder or a cluster disk changes without an event, also when a symlink leads there.
fn sees_every_write(base: &Path, body: &str) -> bool {
    let real = extclass::resolved_in(base, body);
    extclass::gvfs_class(&real).is_none()
        && mountinfo::mount_type_in(&real, body).is_some_and(|kind| !netfs::inotify_blind(&kind))
}

// The pass, and the hard-linked files it met; None when too many rows would need reading again.
fn stat_linked(base: &Path, l: &Listing) -> (Vec<Stat>, f64, Option<Vec<u32>>) {
    let room = REREAD_LIMIT.saturating_sub(folders(l));
    let met = AtomicUsize::new(0);
    let linked = Mutex::new(Vec::new());
    let (stats, ms) = reach::pass(base, l, 0..l.len(), stat_one, |dir| {
        stat_all_at(Some(base), l, true, |row, name, buf| {
            if l.is_dir(row) {
                return stat_one(&dir, name, buf);
            }
            let read = dir.with_entry(name, buf, |fd, name| {
                statx::statx_at(fd, name, statx::STATX_SORT_LINKS)
            });
            let Some(read) = read else {
                return Stat { size: 0, mtime: 0 };
            };
            if read.links() > 1 && met.fetch_add(1, Ordering::Relaxed) < room {
                let mut linked = linked.lock().unwrap_or_else(PoisonError::into_inner);
                linked.push(l.spans[row].off);
            }
            let (size, mtime) = read.size_and_mtime();
            Stat { size, mtime }
        })
    });
    if met.into_inner() > room {
        return (stats, ms, None);
    }
    let mut linked = linked.into_inner().unwrap_or_else(PoisonError::into_inner);
    linked.sort_unstable();
    (stats, ms, Some(linked))
}

enum ArenaOrder {
    Sequential(Range<usize>),
    Packed(std::vec::IntoIter<u64>),
    Pairs(std::vec::IntoIter<(u32, u32)>),
}

impl Iterator for ArenaOrder {
    type Item = usize;

    fn next(&mut self) -> Option<usize> {
        match self {
            Self::Sequential(rows) => rows.next(),
            Self::Packed(rows) => rows.next().map(|row| row as u32 as usize),
            Self::Pairs(rows) => rows.next().map(|(_, row)| row as usize),
        }
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        match self {
            Self::Sequential(rows) => rows.size_hint(),
            Self::Packed(rows) => rows.size_hint(),
            Self::Pairs(rows) => rows.size_hint(),
        }
    }
}

// O(N) LSD radix sort of row indices by arena byte offset, with no allocation when already ordered.
fn arena_order(l: &Listing) -> ArenaOrder {
    let n = l.spans.len();
    if n <= 1 {
        return ArenaOrder::Sequential(0..n);
    }
    let mut ordered = true;
    let mut max_off = l.spans[0].off;
    for pair in l.spans.windows(2) {
        if pair[0].off > pair[1].off {
            ordered = false;
        }
        if pair[1].off > max_off {
            max_off = pair[1].off;
        }
    }
    if ordered {
        return ArenaOrder::Sequential(0..n);
    }
    // Small listings don't benefit from the 2048-bucket radix scatter overhead.
    if n < 2048 {
        let mut rows: Vec<u64> = l
            .spans
            .iter()
            .enumerate()
            .map(|(row, span)| (u64::from(span.off) << 32) | row as u64)
            .collect();
        rows.sort_unstable();
        return ArenaOrder::Packed(rows.into_iter());
    }
    const BITS: u32 = 11;
    const BUCKETS: usize = 1 << BITS;
    const MASK: u32 = (BUCKETS - 1) as u32;
    let mut src: Vec<(u32, u32)> = l
        .spans
        .iter()
        .enumerate()
        .map(|(row, span)| (span.off, row as u32))
        .collect();
    let mut dst = vec![(0u32, 0u32); n];
    for shift in [0u32, BITS, BITS * 2] {
        if shift > 0 && (max_off >> shift) == 0 {
            break;
        }
        let mut counts = [0u32; BUCKETS];
        for &(off, _) in &src {
            counts[((off >> shift) & MASK) as usize] += 1;
        }
        let mut total = 0u32;
        for slot in &mut counts {
            let c = *slot;
            *slot = total;
            total += c;
        }
        for &(off, row) in &src {
            let bucket = ((off >> shift) & MASK) as usize;
            let at = counts[bucket] as usize;
            counts[bucket] += 1;
            dst[at] = (off, row);
        }
        std::mem::swap(&mut src, &mut dst);
    }
    drop(dst);
    ArenaOrder::Pairs(src.into_iter())
}

impl SortStats {
    // Whether these figures hold an inotify descriptor, which reports a change and is slow to close.
    pub(in crate::backend) fn watched(&self) -> bool {
        matches!(self.guard, Guard::Watched(_))
    }

    fn answer(&self, base: &Path, l: &Listing) -> Option<Vec<Stat>> {
        if self.stats.len() != l.len() || self.arena != l.names.len() {
            return None;
        }
        let reread = match &self.guard {
            Guard::Watched(watch) => {
                if self.at.elapsed() >= HELD_FOR || !watch.unchanged(base) {
                    return None;
                }
                true
            }
            Guard::Unwatched(held_base) => {
                if self.at.elapsed() >= UNWATCHED_HELD_FOR || held_base != base {
                    return None;
                }
                false
            }
        };
        let mut stats = vec![Stat { size: 0, mtime: 0 }; l.len()];
        for (row, stat) in arena_order(l).zip(&self.stats) {
            stats[row] = *stat;
        }
        if reread {
            stats = reach::pass(base, l, 0..l.len(), stat_one, |dir| {
                if self.linked.is_empty() && !l.spans.iter().any(|span| span.is_dir) {
                    // File mounts still need the server pass even when the watch covers all local rows.
                    return (stats, 0.0);
                }
                let mut buf: NameBuffer = [0; NAME_BUF_BYTES];
                for (row, span) in l.spans.iter().enumerate() {
                    if span.is_dir
                        || (!self.linked.is_empty() && self.linked.binary_search(&span.off).is_ok())
                    {
                        stats[row] = stat_one(&dir, l.name(row), &mut buf);
                    }
                }
                (stats, 0.0)
            })
            .0;
        }
        Some(stats)
    }
}

#[cfg(test)]
#[path = "sortstats_tests.rs"]
mod tests;
