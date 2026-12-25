//! Sizes and dates kept with the listing they sorted, so a new direction or a return to that column reads no file again.
use super::{
    stat_all, stat_all_at, stat_one, statx, NameBuffer, Stat, StatDirectory, NAME_BUF_BYTES,
};
use crate::backend::listing::Listing;
use crate::backend::listwork::folder::FolderWatch;
use crate::backend::{extclass, iomount, mountinfo, netfs};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

// A write through a mapped page, or through a link made after the pass, raises no event here, so held figures also age out.
const HELD_FOR: Duration = Duration::from_secs(30);
// The folder's watch cannot vouch for a child folder's date or a hard-linked file, so those rows are read again. Past this many the parallel pass is quicker.
const REREAD_LIMIT: usize = 4096;

#[derive(Debug)]
pub(in crate::backend) struct SortStats {
    // In arena order, which no sort changes.
    stats: Vec<Stat>,
    // Arena offsets, ascending, of the files another folder can write through a link.
    linked: Vec<u32>,
    arena: usize,
    watch: FolderWatch,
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
        return stat_all(base, l);
    };
    let (stats, ms, linked) = stat_linked(base, l);
    l.sort_stats = linked.map(|linked| {
        Arc::new(SortStats {
            stats: arena_order(l).map(|row| stats[row]).collect(),
            linked,
            arena: l.names.len(),
            watch,
            at: start,
        })
    });
    (stats, ms)
}

fn folders(l: &Listing) -> usize {
    l.spans.iter().filter(|span| span.is_dir).count()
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
    let dir = StatDirectory::new(base);
    let room = REREAD_LIMIT.saturating_sub(folders(l));
    let met = AtomicUsize::new(0);
    let linked = Mutex::new(Vec::new());
    let (stats, ms) = stat_all_at(Some(base), l, |row, name, buf| {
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
    });
    if met.into_inner() > room {
        return (stats, ms, None);
    }
    let mut linked = linked.into_inner().unwrap_or_else(PoisonError::into_inner);
    linked.sort_unstable();
    (stats, ms, Some(linked))
}

fn arena_order(l: &Listing) -> impl Iterator<Item = usize> {
    let mut rows: Vec<u64> = l
        .spans
        .iter()
        .enumerate()
        .map(|(row, span)| (u64::from(span.off) << 32) | row as u64)
        .collect();
    rows.sort_unstable();
    rows.into_iter().map(|row| row as u32 as usize)
}

impl SortStats {
    fn answer(&self, base: &Path, l: &Listing) -> Option<Vec<Stat>> {
        if self.stats.len() != l.len()
            || self.arena != l.names.len()
            || self.at.elapsed() >= HELD_FOR
            || !self.watch.unchanged(base)
        {
            return None;
        }
        let mut stats = vec![Stat { size: 0, mtime: 0 }; l.len()];
        for (row, stat) in arena_order(l).zip(&self.stats) {
            stats[row] = *stat;
        }
        let dir = StatDirectory::new(base);
        let mut buf: NameBuffer = [0; NAME_BUF_BYTES];
        for (row, span) in l.spans.iter().enumerate() {
            if span.is_dir || self.linked.binary_search(&span.off).is_ok() {
                stats[row] = stat_one(&dir, l.name(row), &mut buf);
            }
        }
        Some(stats)
    }
}

#[cfg(test)]
#[path = "sortstats_tests.rs"]
mod tests;
