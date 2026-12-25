//! Silence-paced and sshfs-refilled remote metadata passes shared by windows and sorts.
use super::{zeroes, NameBuffer, NAME_BUF_BYTES, STAT_THREADS};
use crate::backend::iomount::Pace;
use crate::backend::listing::Listing;
use crate::backend::metarow::Meta;
use std::path::Path;
use std::time::Instant;

// A cached stat answers in microseconds; any network round trip crosses a few milliseconds.
pub(super) const SLOW_ROW_MS: f64 = 3.0;
// Default sshfs runs sftp_readdir_async, pipelining up to 32 requests of 100 entries (3,200/RTT);
// 4,000 leaves headroom for larger replies or first_ms jitter while rejecting local sshfs replays.
const MAX_ENTRIES_PER_RTT: f64 = 4_000.0;

#[cfg(test)]
thread_local! {
    static REFILL_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(super) fn reset_refill_calls() {
    REFILL_CALLS.with(|calls| calls.set(0));
}

#[cfg(test)]
pub(super) fn refill_calls() -> usize {
    REFILL_CALLS.with(|calls| calls.get())
}

// One safe read_dir drain to refill sshfs READDIRPLUS caches without keeping any names.
pub(in crate::backend) fn drain_dir(path: &Path, pace: Option<&Pace>) -> bool {
    if pace.is_some_and(Pace::stopped) {
        return false;
    }
    #[cfg(test)]
    REFILL_CALLS.with(|calls| calls.set(calls.get() + 1));
    let Ok(entries) = std::fs::read_dir(path) else {
        return false;
    };
    if let Some(active) = pace {
        active.beat();
    }
    let mut seen = 0usize;
    for entry in entries {
        if pace.is_some_and(Pace::stopped) || entry.is_err() {
            return false;
        }
        seen += 1;
        if (seen & 63) == 0
            && let Some(active) = pace
        {
            active.beat();
        }
    }
    if let Some(active) = pace {
        active.beat();
    }
    true
}

// Refill only when the folder read time looks like a live server read (not a cached sshfs replay),
// is under half the silence limit (sshfs buffers the entire folder before answering the first
// getdents64), and remaining rows would cost more.
pub(super) fn should_refill(
    first_ms: f64,
    remaining: usize,
    folder_rows: usize,
    read_ms: Option<f64>,
    limit_ms: f64,
) -> bool {
    let Some(read_ms) = read_ms else {
        return false;
    };
    let rows = folder_rows.max(remaining.saturating_add(1));
    let min_read_ms = first_ms * (1.5 + (rows as f64) / MAX_ENTRIES_PER_RTT);
    remaining > 0
        && first_ms.is_finite()
        && read_ms.is_finite()
        && first_ms >= SLOW_ROW_MS
        && read_ms >= min_read_ms
        && read_ms < limit_ms / 2.0
        && first_ms * (remaining as f64) > read_ms
}

// Remote window pass: same serial-then-parallel rule as stat_pass, with a silence beat per row and early stop.
pub(super) fn stat_pass_paced(
    start: usize,
    end: usize,
    slow_ms: f64,
    threaded: bool,
    pace: Option<&Pace>,
    row: impl Fn(usize, &mut NameBuffer) -> Meta + Sync,
) -> (Vec<Meta>, f64) {
    let t = Instant::now();
    let mut out = Vec::with_capacity(end - start);
    let mut buf = [0; NAME_BUF_BYTES];
    for i in start..end {
        if pace.is_some_and(Pace::stopped) {
            out.resize_with(end - start, zeroes);
            break;
        }
        out.push(row(i, &mut buf));
        if let Some(active) = pace {
            active.beat();
        }
        if t.elapsed().as_secs_f64() * 1000.0 >= slow_ms
            && end - (i + 1) > 1
            && threaded
            && !pace.is_some_and(Pace::stopped)
        {
            out.extend(stat_parallel_paced(i + 1, end, pace, &row));
            break;
        }
    }
    (out, t.elapsed().as_secs_f64() * 1000.0)
}

fn stat_parallel_paced(
    start: usize,
    end: usize,
    pace: Option<&Pace>,
    row: &(impl Fn(usize, &mut NameBuffer) -> Meta + Sync),
) -> Vec<Meta> {
    let total = end - start;
    let threads = STAT_THREADS.min(total);
    let chunk = total.div_ceil(threads).max(1);
    let mut out = Vec::with_capacity(total);
    out.resize_with(total, zeroes);
    std::thread::scope(|s| {
        for (k, slots) in out.chunks_mut(chunk).enumerate() {
            let base_i = start + k * chunk;
            s.spawn(move || {
                let mut buf = [0; NAME_BUF_BYTES];
                for (j, slot) in slots.iter_mut().enumerate() {
                    if pace.is_some_and(Pace::stopped) {
                        break;
                    }
                    *slot = row(base_i + j, &mut buf);
                    if let Some(active) = pace {
                        active.beat();
                    }
                }
            });
        }
    });
    out
}

// Remote fuse.sshfs sorts try one folder refill before parallel stats; every other caller takes read_all unchanged.
pub(super) fn try_read_all<T: Clone + Send>(
    base: Option<&Path>,
    l: &Listing,
    empty: &T,
    pace: Option<&Pace>,
    read: &(impl Fn(usize, &str, &mut NameBuffer) -> T + Sync),
) -> Option<(Vec<T>, f64)> {
    let (base, active) = (base?, pace?);
    if !l.gio_meta.is_empty() || l.len() <= 1 || !active.is_sshfs() || l.refill_skipped() {
        return None;
    }
    let read_ms = l.read_ms?;
    Some(read_all_sshfs_with(
        base,
        l,
        empty.clone(),
        Some(read_ms),
        active.limit_ms(),
        Some(active),
        |i, name, buf| {
            let t = Instant::now();
            (read(i, name, buf), t.elapsed().as_secs_f64() * 1000.0)
        },
        |folder| drain_dir(folder, Some(active)),
    ))
}

// Probes row 0 on fuse.sshfs, refills the folder once when it pays, and marks cache=no if row 1 stays slow.
#[allow(clippy::too_many_arguments)]
pub(super) fn read_all_sshfs_with<T: Clone + Send>(
    base: &Path,
    l: &Listing,
    empty: T,
    read_ms: Option<f64>,
    limit_ms: f64,
    pace: Option<&Pace>,
    read: impl Fn(usize, &str, &mut NameBuffer) -> (T, f64) + Sync,
    mut refill: impl FnMut(&Path) -> bool,
) -> (Vec<T>, f64) {
    let t = Instant::now();
    let n = l.len();
    if n == 0 {
        return (Vec::new(), 0.0);
    }
    let stopped = || pace.is_some_and(Pace::stopped);
    let mut out = vec![empty; n];
    if stopped() {
        return (out, t.elapsed().as_secs_f64() * 1000.0);
    }
    let mut start = 0usize;
    if read_ms.is_some()
        && !l.refill_skipped()
        && n > 1
        && !l.names.as_bytes().contains(&b'/')
    {
        let mut buf = [0; NAME_BUF_BYTES];
        let (first, first_ms) = read(0, l.name(0), &mut buf);
        out[0] = first;
        start = 1;
        if let Some(active) = pace {
            active.beat();
        }
        if !stopped()
            && should_refill(first_ms, n - 1, l.read_rows.max(n), read_ms, limit_ms)
            && refill(base)
            && !stopped()
        {
            let (second, check_ms) = read(1, l.name(1), &mut buf);
            out[1] = second;
            start = 2;
            if let Some(active) = pace {
                active.beat();
            }
            if check_ms >= SLOW_ROW_MS {
                l.mark_refill_skip();
            }
        }
    }
    if start < n && !stopped() {
        super::read_chunks(
            l,
            &mut out[start..],
            start,
            &|i, name, buf| {
                let value = read(i, name, buf).0;
                if let Some(active) = pace {
                    active.beat();
                }
                value
            },
            &stopped,
        );
    }
    (out, t.elapsed().as_secs_f64() * 1000.0)
}
