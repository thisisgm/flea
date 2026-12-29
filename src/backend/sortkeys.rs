//! Fixed-size sort keys for large listings, exact with the comparator the small ones use.
use std::cmp::Ordering;
use std::mem::MaybeUninit;

#[path = "sortmerge.rs"]
mod merge;

// Below this the comparator alone finishes within a millisecond. At and above it the keys pass 128 KiB, so their memory returns to the OS.
pub(in crate::backend) const KEYED_ROWS: usize = 8_192;
const PARALLEL_ROWS: usize = 16_384;
const MAX_WORKERS: usize = 8;
const KEY_BYTES: usize = 16;
// A digit run longer than its count byte can say ends the key, and the comparator decides.
const COUNT_LIMIT: usize = 255;
// Equal-key runs above this size re-key on their own shared prefix before falling back to the comparator.
const REKEY_RUN: usize = 64;
const MAX_REKEY_DEPTH: u8 = 4;

#[derive(Clone, Copy)]
struct Keyed {
    high: u64,
    low: u64,
    row: u32,
}

impl Keyed {
    #[inline]
    fn key(self) -> (u64, u64) {
        (self.high, self.low)
    }
}

// How many cores share one pass over `rows` rows; asking the system costs more than ordering a short list.
pub(in crate::backend) fn workers(rows: usize) -> usize {
    if rows < PARALLEL_ROWS {
        return 1;
    }
    std::thread::available_parallelism().map_or(1, |cores| cores.get().min(MAX_WORKERS))
}

// Stable order by key, refining large equal-key runs on their own case-blind shared prefix before calling `name_order`.
pub(in crate::backend) fn order_named<'a>(
    rows: usize,
    desc: bool,
    initial_shared: Option<usize>,
    name: impl Fn(usize) -> &'a [u8] + Sync,
    key: impl Fn(usize) -> (u64, u64) + Sync,
) -> Vec<u32> {
    order_directed(rows, |_| desc, initial_shared, name, key)
}

// Like `order_named`, when each key partition chooses its own tie direction (such as ascending folders before descending files).
pub(in crate::backend) fn order_directed<'a>(
    rows: usize,
    desc: impl Fn(usize) -> bool + Sync,
    initial_shared: Option<usize>,
    name: impl Fn(usize) -> &'a [u8] + Sync,
    key: impl Fn(usize) -> (u64, u64) + Sync,
) -> Vec<u32> {
    let tie = |a: usize, b: usize| {
        debug_assert_eq!(desc(a), desc(b));
        super::directed(super::name_order(name(a), name(b)), desc(a))
    };
    let mut out = Vec::with_capacity(rows);
    let large = sort_into(rows, |i| i as u32, key, &tie, &mut out);
    refine_runs(&mut out, large, |run| {
        let run_desc = desc(run[0] as usize);
        refine_run(run, run_desc, initial_shared, 0, &name, &tie);
    });
    out
}

fn refine_runs(slice: &mut [u32], runs: Vec<(usize, usize)>, refine: impl Fn(&mut [u32]) + Sync) {
    let tied = runs
        .iter()
        .map(|&(start, end)| end - start)
        .filter(|&len| len < PARALLEL_ROWS)
        .sum();
    let workers = workers(tied);
    if workers == 1 {
        for (start, end) in runs {
            refine(&mut slice[start..end]);
        }
        return;
    }

    // Large runs use their own workers before the batches start, so the two never overlap.
    let mut batches = [(); MAX_WORKERS].map(|()| (0, Vec::new()));
    let (mut rest, mut at) = (slice, 0);
    for (start, end) in runs {
        let (_, tail) = rest.split_at_mut(start - at);
        let (run, tail) = tail.split_at_mut(end - start);
        (rest, at) = (tail, end);
        if run.len() >= PARALLEL_ROWS {
            refine(run);
        } else {
            let worker = (1..workers).fold(0, |least, next| {
                if batches[next].0 < batches[least].0 {
                    next
                } else {
                    least
                }
            });
            let (rows, batch) = &mut batches[worker];
            *rows += run.len();
            batch.push(run);
        }
    }
    let refine_batch = |batch: Vec<&mut [u32]>| {
        for run in batch {
            refine(run);
        }
    };
    let [(_, first), rest @ ..] = batches;
    std::thread::scope(|scope| {
        for (_, batch) in rest {
            if !batch.is_empty() {
                scope.spawn(|| refine_batch(batch));
            }
        }
        refine_batch(first);
    });
}

fn refine_run<'a>(
    slice: &mut [u32],
    desc: bool,
    prev_shared: Option<usize>,
    depth: u8,
    name: &(impl Fn(usize) -> &'a [u8] + Sync),
    tie: &(impl Fn(usize, usize) -> Ordering + Sync),
) {
    if slice.len() <= REKEY_RUN || depth >= MAX_REKEY_DEPTH {
        merge::sort_unrekeyable_run(slice, tie);
        return;
    }
    let shared = shared_prefix_ci(slice.iter().map(|&row| name(row as usize)));
    if prev_shared.is_some_and(|prev| shared <= prev) {
        merge::sort_unrekeyable_run(slice, tie);
        return;
    }
    let mut reordered = Vec::with_capacity(slice.len());
    let large = sort_into(
        slice.len(),
        |idx| slice[idx],
        |idx| {
            let row = slice[idx] as usize;
            name_key(&name(row)[shared..], 0, desc)
        },
        tie,
        &mut reordered,
    );
    slice.copy_from_slice(&reordered);
    drop(reordered);
    refine_runs(slice, large, |run| {
        refine_run(run, desc, Some(shared), depth + 1, name, tie);
    });
}

// Fill keys in parallel without zero-init, sort chunks by key alone, and merge directly into `out`.
fn sort_into(
    rows: usize,
    row_id: impl Fn(usize) -> u32 + Sync,
    key: impl Fn(usize) -> (u64, u64) + Sync,
    tie: &(impl Fn(usize, usize) -> Ordering + Sync),
    out: &mut Vec<u32>,
) -> Vec<(usize, usize)> {
    out.clear();
    if rows == 0 {
        return Vec::new();
    }
    let mut keyed: Vec<Keyed> = Vec::with_capacity(rows);
    let workers = workers(rows);
    let fill = |first: usize, slots: &mut [MaybeUninit<Keyed>]| {
        for (offset, slot) in slots.iter_mut().enumerate() {
            let idx = first + offset;
            let (high, low) = key(idx);
            slot.write(Keyed {
                high,
                low,
                row: row_id(idx),
            });
        }
        // SAFETY: every element in `slots` was just initialized above.
        let init = unsafe {
            std::slice::from_raw_parts_mut(slots.as_mut_ptr().cast::<Keyed>(), slots.len())
        };
        init.sort_unstable_by_key(|entry| entry.key());
    };
    let share = rows.div_ceil(workers);
    let slots = &mut keyed.spare_capacity_mut()[..rows];
    if workers == 1 {
        fill(0, slots);
    } else {
        let fill = &fill;
        std::thread::scope(|scope| {
            for (index, slots) in slots.chunks_mut(share).enumerate() {
                scope.spawn(move || fill(index * share, slots));
            }
        });
    }
    // SAFETY: every slot in `0..rows` was initialized by `fill`.
    unsafe {
        keyed.set_len(rows);
    }

    let runs: Vec<&[Keyed]> = if workers == 1 {
        vec![keyed.as_slice()]
    } else {
        keyed.chunks(share).collect()
    };
    if runs.len() == 1 || merge::runs_already_ordered(&runs) {
        out.reserve(rows);
        let mut large = Vec::new();
        merge::emit_single(
            &keyed,
            0,
            &mut out.spare_capacity_mut()[..rows],
            tie,
            &mut large,
        );
        // SAFETY: `emit_single` writes all `keyed.len()` slots.
        unsafe {
            out.set_len(rows);
        }
        return large;
    }

    merge::parallel_merge(&runs, rows, tie, out)
}

// The bytes every name starts with, cut back to before a digit run so no number is split.
pub(in crate::backend) fn shared_prefix<'a>(mut names: impl Iterator<Item = &'a [u8]>) -> usize {
    let Some(first) = names.next() else { return 0 };
    let mut shared = first.len();
    for name in names {
        shared = first[..shared]
            .iter()
            .zip(name)
            .take_while(|(a, b)| a == b)
            .count();
        if shared == 0 {
            return 0;
        }
    }
    while shared > 0 && first[shared - 1].is_ascii_digit() {
        shared -= 1;
    }
    shared
}

// Case-blind shared prefix for tie-run re-keying; preserves `finder_cmp` order whenever keys differ.
fn shared_prefix_ci<'a>(mut names: impl Iterator<Item = &'a [u8]>) -> usize {
    let Some(first) = names.next() else { return 0 };
    let mut shared = first.len();
    for name in names {
        shared = first[..shared]
            .iter()
            .zip(name)
            .take_while(|(a, b)| a.eq_ignore_ascii_case(b))
            .count();
        if shared == 0 {
            return 0;
        }
    }
    while shared > 0 && first[shared - 1].is_ascii_digit() {
        shared -= 1;
    }
    shared
}

// Sample input: "IMG_0042.jpg" keys as i m g _ 0 2 4 2 . j p g, where "0" marks a digit run and 2 counts its significant digits.
pub(in crate::backend) fn name_key(name: &[u8], rank: u8, desc: bool) -> (u64, u64) {
    let mut key = [0u8; KEY_BYTES];
    key[0] = rank;
    let mut at = 1;
    let mut read = 0;
    while at < KEY_BYTES && read < name.len() {
        if !name[read].is_ascii_digit() {
            key[at] = name[read].to_ascii_lowercase();
            at += 1;
            read += 1;
            continue;
        }
        let (end, significant) = super::digit_run(name, read);
        let digits = &name[significant..end];
        key[at] = b'0';
        if let Some(count) = key.get_mut(at + 1) {
            *count = digits.len().min(COUNT_LIMIT) as u8;
        }
        if digits.len() >= COUNT_LIMIT {
            break;
        }
        at += 2;
        for (slot, digit) in key.iter_mut().skip(at).zip(digits) {
            *slot = *digit;
        }
        at += digits.len();
        read = end;
    }
    if desc {
        for byte in &mut key[1..] {
            *byte = !*byte;
        }
    }
    let key = u128::from_be_bytes(key);
    ((key >> 64) as u64, key as u64)
}

// Hidden rows after visible ones when asked, then folders before files; neither partition reverses.
pub(in crate::backend) fn rank(name: &str, is_dir: bool, hidden_last: bool) -> u8 {
    (u8::from(hidden_last && super::is_hidden(name)) << 1) | u8::from(!is_dir)
}

#[cfg(test)]
#[path = "sortkeys_tests.rs"]
mod tests;
