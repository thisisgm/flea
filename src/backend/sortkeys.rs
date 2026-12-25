//! Fixed-size sort keys for large listings, exact with the comparator the small ones use.
use std::cmp::Ordering;

// Below this the comparator alone finishes within a millisecond. At and above it the keys pass 128 KiB, so their memory returns to the OS.
pub(in crate::backend) const KEYED_ROWS: usize = 8_192;
const PARALLEL_ROWS: usize = 16_384;
const MAX_WORKERS: usize = 8;
const KEY_BYTES: usize = 16;
// A digit run longer than its count byte can say ends the key, and the comparator decides.
const COUNT_LIMIT: usize = 255;

#[derive(Clone, Copy)]
struct Keyed {
    high: u64,
    low: u64,
    row: u32,
}

// How many cores share one pass over `rows` rows; asking the system costs more than ordering a short list.
pub(in crate::backend) fn workers(rows: usize) -> usize {
    if rows < PARALLEL_ROWS {
        return 1;
    }
    std::thread::available_parallelism().map_or(1, |cores| cores.get().min(MAX_WORKERS))
}

// The stable order of `rows` rows by key, with `tie` deciding rows whose keys are equal.
pub(in crate::backend) fn order(
    rows: usize,
    key: impl Fn(usize) -> (u64, u64) + Sync,
    tie: impl Fn(usize, usize) -> Ordering + Sync,
) -> Vec<u32> {
    let compare = |a: &Keyed, b: &Keyed| {
        (a.high, a.low)
            .cmp(&(b.high, b.low))
            .then_with(|| tie(a.row as usize, b.row as usize))
    };
    let blank = Keyed {
        high: 0,
        low: 0,
        row: 0,
    };
    let mut keyed = vec![blank; rows];
    let fill = |first: usize, slots: &mut [Keyed]| {
        for (offset, slot) in slots.iter_mut().enumerate() {
            let row = first + offset;
            let (high, low) = key(row);
            *slot = Keyed {
                high,
                low,
                row: row as u32,
            };
        }
        slots.sort_by(compare);
    };
    let workers = workers(rows);
    if workers == 1 {
        fill(0, &mut keyed);
    } else {
        let share = rows.div_ceil(workers);
        let fill = &fill;
        std::thread::scope(|scope| {
            for (index, slots) in keyed.chunks_mut(share).enumerate() {
                scope.spawn(move || fill(index * share, slots));
            }
        });
        // The stable sort finds the sorted chunks and only merges them.
        keyed.sort_by(compare);
    }
    keyed.iter().map(|entry| entry.row).collect()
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
