//! Parallel W-way merge for sorted `Keyed` chunks directly into row indices.
use super::{workers, Keyed, MAX_WORKERS, REKEY_RUN};
use std::cmp::Ordering;
use std::mem::MaybeUninit;

#[inline]
fn sort_tie_run(slice: &mut [u32], tie: &(impl Fn(usize, usize) -> Ordering + Sync)) {
    slice.sort_unstable_by(|&a, &b| compare_rows(a, b, tie));
}

#[inline]
fn compare_rows(a: u32, b: u32, tie: &impl Fn(usize, usize) -> Ordering) -> Ordering {
    tie(a as usize, b as usize).then_with(|| a.cmp(&b))
}

pub(super) fn sort_unrekeyable_run(
    slice: &mut [u32],
    tie: &(impl Fn(usize, usize) -> Ordering + Sync),
) {
    let workers = workers(slice.len());
    if workers == 1 {
        sort_tie_run(slice, tie);
        return;
    }
    let mut scratch = vec![0; slice.len()];
    sort_and_merge_ties(slice, &mut scratch, workers, tie);
}

fn sort_and_merge_ties(
    slice: &mut [u32],
    scratch: &mut [u32],
    workers: usize,
    tie: &(impl Fn(usize, usize) -> Ordering + Sync),
) {
    if workers == 1 {
        sort_tie_run(slice, tie);
        return;
    }
    let left_workers = workers / 2;
    let mid = slice.len() * left_workers / workers;
    let (left, right) = slice.split_at_mut(mid);
    let (low, high) = scratch.split_at_mut(mid);
    std::thread::scope(|scope| {
        scope.spawn(|| sort_and_merge_ties(left, low, left_workers, tie));
        sort_and_merge_ties(right, high, workers - left_workers, tie);
    });
    if !compare_rows(left[left.len() - 1], right[0], tie).is_gt() {
        return;
    }

    let (mut left, mut right) = (&*left, &*right);
    let mut written = 0;
    while let ([a, left_tail @ ..], [b, right_tail @ ..]) = (left, right) {
        if compare_rows(*a, *b, tie).is_gt() {
            scratch[written] = *b;
            right = right_tail;
        } else {
            scratch[written] = *a;
            left = left_tail;
        }
        written += 1;
    }
    scratch[written..written + left.len()].copy_from_slice(left);
    scratch[written + left.len()..].copy_from_slice(right);
    slice.copy_from_slice(scratch);
}

pub(super) fn runs_already_ordered(runs: &[&[Keyed]]) -> bool {
    runs.windows(2).all(|pair| {
        let (Some(last), Some(first)) = (pair[0].last(), pair[1].first()) else {
            return true;
        };
        last.key() <= first.key()
    })
}

pub(super) fn emit_single(
    slice: &[Keyed],
    base_offset: usize,
    out: &mut [MaybeUninit<u32>],
    tie: &(impl Fn(usize, usize) -> Ordering + Sync),
    large: &mut Vec<(usize, usize)>,
) {
    let mut i = 0;
    while i < slice.len() {
        let key = slice[i].key();
        let start = i;
        out[i].write(slice[i].row);
        i += 1;
        while i < slice.len() && slice[i].key() == key {
            out[i].write(slice[i].row);
            i += 1;
        }
        finish_tie(out, base_offset, start, i, tie, large);
    }
}

#[inline]
fn finish_tie(
    out: &mut [MaybeUninit<u32>],
    base_offset: usize,
    start: usize,
    end: usize,
    tie: &(impl Fn(usize, usize) -> Ordering + Sync),
    large: &mut Vec<(usize, usize)>,
) {
    if end - start <= 1 {
        return;
    }
    if end - start <= REKEY_RUN {
        // SAFETY: `out[start..end]` has been initialized by the caller.
        let slice = unsafe {
            std::slice::from_raw_parts_mut(out.as_mut_ptr().add(start).cast::<u32>(), end - start)
        };
        sort_tie_run(slice, tie);
    } else {
        large.push((base_offset + start, base_offset + end));
    }
}

// Exact global key at rank `target` across `runs` sorted slices.
fn kth_key(runs: &[&[Keyed]], mut target: usize) -> (u64, u64) {
    let mut lo = [0usize; MAX_WORKERS];
    let mut hi = [0usize; MAX_WORKERS];
    for (idx, run) in runs.iter().enumerate() {
        hi[idx] = run.len();
    }
    loop {
        let mut best = 0;
        let mut best_len = 0;
        for idx in 0..runs.len() {
            let len = hi[idx] - lo[idx];
            if len > best_len {
                best_len = len;
                best = idx;
            }
        }
        let pivot = runs[best][lo[best] + best_len / 2].key();
        let (mut less, mut le) = (0usize, 0usize);
        let (mut less_at, mut le_at) = ([0usize; MAX_WORKERS], [0usize; MAX_WORKERS]);
        for idx in 0..runs.len() {
            let slice = &runs[idx][lo[idx]..hi[idx]];
            let l = slice.partition_point(|entry| entry.key() < pivot);
            let e = l + slice[l..].partition_point(|entry| entry.key() == pivot);
            less_at[idx] = l;
            le_at[idx] = e;
            less += l;
            le += e;
        }
        if target < less {
            for idx in 0..runs.len() {
                hi[idx] = lo[idx] + less_at[idx];
            }
        } else if target >= le {
            target -= le;
            for idx in 0..runs.len() {
                lo[idx] += le_at[idx];
            }
        } else {
            return pivot;
        }
    }
}

// Parallel W-way merge directly into `out`; splitters use `< pivot` so equal-key runs never straddle two workers.
pub(super) fn parallel_merge(
    runs: &[&[Keyed]],
    rows: usize,
    tie: &(impl Fn(usize, usize) -> Ordering + Sync),
    out: &mut Vec<u32>,
) -> Vec<(usize, usize)> {
    let w = runs.len();
    let mut cuts = [[0usize; MAX_WORKERS]; MAX_WORKERS + 1];
    for idx in 0..w {
        cuts[w][idx] = runs[idx].len();
    }
    for (part, cut) in cuts.iter_mut().enumerate().take(w).skip(1) {
        let pivot = kth_key(runs, part * rows / w);
        for (slot, run) in cut.iter_mut().zip(runs) {
            *slot = run.partition_point(|entry| entry.key() < pivot);
        }
    }
    let mut starts = [0usize; MAX_WORKERS + 1];
    for part in 1..=w {
        starts[part] = cuts[part][..w].iter().sum();
    }

    out.clear();
    out.reserve(rows);
    let mut out_rest = &mut out.spare_capacity_mut()[..rows];
    let mut all_large: Vec<Vec<(usize, usize)>> = vec![Vec::new(); w];
    std::thread::scope(|scope| {
        for (part, large_slot) in all_large.iter_mut().enumerate() {
            let len = starts[part + 1] - starts[part];
            let (chunk, rest) = out_rest.split_at_mut(len);
            out_rest = rest;
            let (base_offset, lo, hi) = (starts[part], cuts[part], cuts[part + 1]);
            scope.spawn(move || {
                merge_partition(runs, &lo, &hi, base_offset, chunk, tie, large_slot);
            });
        }
    });
    // SAFETY: disjoint partitions cover `0..rows` and each wrote its entire slice.
    unsafe {
        out.set_len(rows);
    }
    all_large.into_iter().flatten().collect()
}

fn merge_partition(
    runs: &[&[Keyed]],
    lo: &[usize; MAX_WORKERS],
    hi: &[usize; MAX_WORKERS],
    base_offset: usize,
    out: &mut [MaybeUninit<u32>],
    tie: &(impl Fn(usize, usize) -> Ordering + Sync),
    large: &mut Vec<(usize, usize)>,
) {
    if out.is_empty() {
        return;
    }
    let mut subs: [&[Keyed]; MAX_WORKERS] = [&[]; MAX_WORKERS];
    let mut active = 0usize;
    for idx in 0..runs.len() {
        let s = &runs[idx][lo[idx]..hi[idx]];
        if !s.is_empty() {
            subs[active] = s;
            active += 1;
        }
    }
    if active == 1 {
        emit_single(subs[0], base_offset, out, tie, large);
        return;
    }
    let mut pos = [0usize; MAX_WORKERS];
    let blank = Keyed {
        high: 0,
        low: 0,
        row: 0,
    };
    let mut heads = [(blank, 0usize); MAX_WORKERS];
    for idx in 0..active {
        heads[idx] = (subs[idx][0], idx);
        pos[idx] = 1;
    }
    heads[..active].sort_unstable_by_key(|entry| entry.0.key());

    let mut written = 0usize;
    let mut run_key = heads[0].0.key();
    let mut run_start = 0usize;

    while active > 1 {
        let (entry, run_idx) = heads[0];
        let k = entry.key();
        if k != run_key {
            finish_tie(out, base_offset, run_start, written, tie, large);
            run_key = k;
            run_start = written;
        }
        out[written].write(entry.row);
        written += 1;

        let p = pos[run_idx];
        if p < subs[run_idx].len() {
            let next = (subs[run_idx][p], run_idx);
            pos[run_idx] = p + 1;
            let nk = next.0.key();
            let mut slot = 0;
            while slot + 1 < active && heads[slot + 1].0.key() < nk {
                heads[slot] = heads[slot + 1];
                slot += 1;
            }
            heads[slot] = next;
        } else {
            for slot in 0..active - 1 {
                heads[slot] = heads[slot + 1];
            }
            active -= 1;
        }
    }

    let (_, run_idx) = heads[0];
    let tail_first = pos[run_idx] - 1;
    for &item in &subs[run_idx][tail_first..] {
        let k = item.key();
        if k != run_key {
            finish_tie(out, base_offset, run_start, written, tie, large);
            run_key = k;
            run_start = written;
        }
        out[written].write(item.row);
        written += 1;
    }
    finish_tie(out, base_offset, run_start, written, tie, large);
}
