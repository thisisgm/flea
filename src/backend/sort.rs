use crate::backend::dirsize::{Known, SortSizes};
use crate::backend::listing::{Listing, Span};
use std::cmp::Ordering;
use std::path::Path;
use std::time::Instant;

#[path = "sortkeys.rs"]
pub(in crate::backend) mod sortkeys;

#[path = "roworder.rs"]
pub(in crate::backend) mod roworder;

#[derive(Clone, Copy, Debug)]
pub enum SortBy {
    Name,
    Size,
    Mtime,
    Btime,
}

// The key is the wire's own spelling. A key this wire never defined is refused with the one sentence
// on the right, never answered as name order: a mark reading Kind over a name-ordered listing would
// be a lie, see docs/protocol.md "sort".
pub fn parse_sort_by(s: &str) -> Result<SortBy, &'static str> {
    match s {
        "name" => Ok(SortBy::Name),
        "size" => Ok(SortBy::Size),
        "mtime" => Ok(SortBy::Mtime),
        "btime" => Ok(SortBy::Btime),
        _ => Err("no such sort key; send name, size, mtime or btime"),
    }
}

// The wire spelling parse_sort_by reads, so a reply can echo the key its request carried.
pub fn sort_by_key(by: SortBy) -> &'static str {
    match by {
        SortBy::Name => "name",
        SortBy::Size => "size",
        SortBy::Mtime => "mtime",
        SortBy::Btime => "btime",
    }
}

// The loop's one entry: name reads phase 1 alone, size and date pay the metadata pass, and hidden_last keeps dotfiles out of the way without a second pass.
#[cfg(test)]
pub fn sort_listing(
    l: &mut Listing,
    base: &Path,
    by: SortBy,
    desc: bool,
    hidden_last: bool,
    known: &Known,
) -> (f64, f64, SortSizes) {
    sort_listing_mode(
        l,
        base,
        by,
        desc,
        hidden_last,
        known,
        super::proto::dircount::DirSizeMode::Size,
    )
}

pub fn sort_listing_mode(
    l: &mut Listing,
    base: &Path,
    by: SortBy,
    desc: bool,
    hidden_last: bool,
    known: &Known,
    dir_mode: super::proto::dircount::DirSizeMode,
) -> (f64, f64, SortSizes) {
    match by {
        SortBy::Name => (0.0, sort_by_name(l, desc, hidden_last), Vec::new()),
        SortBy::Size | SortBy::Mtime | SortBy::Btime => {
            super::metasort::sort_by_stat_mode(l, base, by, desc, hidden_last, known, dir_mode)
        }
    }
}

#[cfg(test)]
thread_local! {
    // How many Finder comparisons this thread has made.
    pub(in crate::backend) static COMPARED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

// The order the operator sees, and it is macOS Finder's rather than the byte order a raw cmp gives.
// Three properties, applied per segment as the two names are walked together:
//   1. a run of digits compares by value, so file_2 comes before file_10
//   2. letters compare case-insensitively, so Apple sits beside apple instead of in a block above it
//   3. leading zeros do not change a value, so file_01 and file_1 are equal here
// corner: ASCII only. Finder also collates a diacritic next to its base letter, and that needs a
// collation table; this tree ships zero dependencies with Cargo.lock byte-identical as a gate, so a
// byte above 0x7f falls back to byte order, which for UTF-8 is code point order.
// SWAR check: true if any of the 8 bytes is an ASCII digit ('0'..='9'). Zero inter-byte carry.
#[inline]
fn has_ascii_digit(word: u64) -> bool {
    let x = word ^ 0x3030_3030_3030_3030;
    let low = x & 0x7f7f_7f7f_7f7f_7f7f;
    let ge10 = low.wrapping_add(0x7676_7676_7676_7676);
    ((x | ge10) & 0x8080_8080_8080_8080) != 0x8080_8080_8080_8080
}

fn finder_cmp(a: &[u8], b: &[u8]) -> Ordering {
    #[cfg(test)]
    COMPARED.set(COMPARED.get() + 1);
    let mut i = 0;
    let mut j = 0;
    let min_len = a.len().min(b.len());
    while i + 8 <= min_len {
        let wa = u64::from_ne_bytes([
            a[i],
            a[i + 1],
            a[i + 2],
            a[i + 3],
            a[i + 4],
            a[i + 5],
            a[i + 6],
            a[i + 7],
        ]);
        let wb = u64::from_ne_bytes([
            b[i],
            b[i + 1],
            b[i + 2],
            b[i + 3],
            b[i + 4],
            b[i + 5],
            b[i + 6],
            b[i + 7],
        ]);
        if wa != wb || has_ascii_digit(wa) {
            break;
        }
        i += 8;
        j += 8;
    }
    while i < a.len() && j < b.len() {
        if a[i].is_ascii_digit() && b[j].is_ascii_digit() {
            let (a_end, a_sig) = digit_run(a, i);
            let (b_end, b_sig) = digit_run(b, j);
            match cmp_digit_runs(&a[a_sig..a_end], &b[b_sig..b_end]) {
                Ordering::Equal => {}
                other => return other,
            }
            i = a_end;
            j = b_end;
            continue;
        }
        let ca = a[i].to_ascii_lowercase();
        let cb = b[j].to_ascii_lowercase();
        if ca != cb {
            return ca.cmp(&cb);
        }
        i += 1;
        j += 1;
    }
    // Whichever ran out first is the shorter name; both running out is a match so far.
    (a.len() - i).cmp(&(b.len() - j))
}

// The run of digits starting at `at`, as (one past its last digit, its first significant digit).
fn digit_run(s: &[u8], at: usize) -> (usize, usize) {
    let mut end = at;
    while end < s.len() && s[end].is_ascii_digit() {
        end += 1;
    }
    // At least one digit always survives, so a run of nothing but zeros compares as a single zero.
    let mut sig = at;
    while sig + 1 < end && s[sig] == b'0' {
        sig += 1;
    }
    (end, sig)
}

// Two runs with their leading zeros already skipped. A 40 digit run overflows every integer type,
// so parsing into u64 is the obvious implementation and it is wrong: more digits is a larger number,
// and the same count of digits is settled by comparing them as bytes.
fn cmp_digit_runs(a: &[u8], b: &[u8]) -> Ordering {
    match a.len().cmp(&b.len()) {
        Ordering::Equal => a.cmp(b),
        other => other,
    }
}

// Case-insensitivity makes README and readme equal, and a stable sort would then keep readdir order,
// which is not reproducible across runs. The raw bytes break the tie, so a listing of one directory
// is the same listing every time.
pub fn name_order(a: &[u8], b: &[u8]) -> Ordering {
    match finder_cmp(a, b) {
        Ordering::Equal => a.cmp(b),
        other => other,
    }
}

// Hidden is a leading dot, the same rule scan.rs filters on.
pub fn is_hidden(name: &str) -> bool {
    name.as_bytes().first() == Some(&b'.')
}

// Kind tie-break from name bytes alone: text after the last dot, None for no dot, a lone leading dot or a trailing dot.
pub fn extension(name: &str) -> Option<&str> {
    let base = name.rsplit('/').next().unwrap_or(name);
    let dot = base.rfind('.')?;
    if dot == 0 {
        return None;
    }
    let ext = &base[dot + 1..];
    if ext.is_empty() {
        None
    } else {
        Some(ext)
    }
}

// None sorts before any extension; two extensions use the Finder comparison without the byte tie-break.
#[cfg(test)]
pub fn cmp_extension(a: &str, b: &str) -> Ordering {
    match (extension(a), extension(b)) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Less,
        (Some(_), None) => Ordering::Greater,
        (Some(ea), Some(eb)) => finder_cmp(ea.as_bytes(), eb.as_bytes()),
    }
}

pub fn sort_by_name(l: &mut Listing, desc: bool, hidden_last: bool) -> f64 {
    let t = Instant::now();
    if l.len() < sortkeys::KEYED_ROWS {
        sort_compared(l, desc, hidden_last);
    } else {
        let bytes = |row: usize| l.name(row).as_bytes();
        let shared = sortkeys::shared_prefix((0..l.len()).map(bytes));
        let order = sortkeys::order_named(
            l.len(),
            desc,
            Some(shared),
            bytes,
            |row| {
                let rank = sortkeys::rank(l.name(row), l.is_dir(row), hidden_last);
                sortkeys::name_key(&bytes(row)[shared..], rank, desc)
            },
        );
        l.spans = order.iter().map(|&row| l.spans[row as usize]).collect();
    }
    t.elapsed().as_secs_f64() * 1000.0
}

pub(in crate::backend) fn directed(order: Ordering, desc: bool) -> Ordering {
    if desc {
        order.reverse()
    } else {
        order
    }
}

fn sort_compared(l: &mut Listing, desc: bool, hidden_last: bool) {
    // Take the buffer out so the comparator can borrow it while spans are moved.
    let names = std::mem::take(&mut l.names);
    let compare = |a: &Span, b: &Span| {
        let an = &names[a.off as usize..a.off as usize + a.len as usize];
        let bn = &names[b.off as usize..b.off as usize + b.len as usize];
        // Hidden entries follow every visible one in both directions; only names inside each block reverse.
        if hidden_last {
            match (is_hidden(an), is_hidden(bn)) {
                (true, false) => return Ordering::Greater,
                (false, true) => return Ordering::Less,
                _ => {}
            }
        }
        match (a.is_dir, b.is_dir) {
            (true, false) => Ordering::Less,
            (false, true) => Ordering::Greater,
            _ => {
                // desc is the exact reverse of asc, tie-break included. as_bytes is a cast, not a
                // conversion: the arena is a String, so the spans slice to &str and the comparator
                // wants bytes.
                if desc {
                    name_order(bn.as_bytes(), an.as_bytes())
                } else {
                    name_order(an.as_bytes(), bn.as_bytes())
                }
            }
        }
    };
    // Stable: GIO lossy names can tie, and btrfs's few ascending runs make sort_by faster (2.09 vs 14.50 ms at 100k).
    l.spans.sort_by(compare);
    l.names = names;
}

#[cfg(test)]
#[path = "sort_tests.rs"]
mod tests;
