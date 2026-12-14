//! Merge sorted selections with locate replies, including replies delivered out of row order.

const RADIX_BITS: u32 = 8;
const RADIX_BUCKETS: usize = 1 << RADIX_BITS;
const RADIX_MASK: usize = RADIX_BUCKETS - 1;

// Radix ordering keeps shuffled sparse remaps linear in the marks, even in 100k-row listings.
fn order(rows: &mut Vec<usize>) -> usize {
    if rows.is_sorted() {
        return rows.len();
    }
    let max = rows.iter().copied().max().unwrap_or(0);
    let mut scratch = vec![0; rows.len()];
    let mut work = rows.len() * 2;
    for shift in (0..(usize::BITS - max.leading_zeros())).step_by(RADIX_BITS as usize) {
        let byte = |row: usize| (row >> shift) & RADIX_MASK;
        let mut offsets = [0; RADIX_BUCKETS];
        for &row in rows.iter() {
            offsets[byte(row)] += 1;
        }
        let mut start = 0;
        for count in &mut offsets {
            start += std::mem::replace(count, start);
        }
        for &row in rows.iter() {
            let at = &mut offsets[byte(row)];
            scratch[*at] = row;
            *at += 1;
        }
        work += rows.len() * 2 + offsets.len();
        std::mem::swap(rows, &mut scratch);
    }
    work
}

pub(super) fn merge(selected: &mut Vec<usize>, incoming: impl Iterator<Item = usize>) {
    let mut added: Vec<_> = incoming.collect();
    if added.is_empty() {
        return;
    }
    let mut work = order(&mut added);
    let mut existing = std::mem::take(selected).into_iter().peekable();
    selected.reserve(existing.len() + added.len());
    for row in added {
        while existing.peek().is_some_and(|&next| next < row) {
            selected.extend(existing.next());
            work += 1;
        }
        if selected.last() != Some(&row) {
            selected.push(row);
        }
        if existing.peek() == Some(&row) {
            existing.next();
            work += 1;
        }
        work += 1;
    }
    work += existing.len();
    selected.extend(existing);
    #[cfg(test)]
    MERGE_WORK.set(work);
    #[cfg(not(test))]
    let _ = work;
}

#[cfg(test)]
thread_local! {
    static MERGE_WORK: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn merge_work() -> usize {
    MERGE_WORK.replace(0)
}
