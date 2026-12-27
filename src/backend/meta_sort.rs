use super::*;

// What a sort by size or date reads for every row: the same lstat stat_range makes, without the
// symlink's second stat, because an order needs no icon.
#[derive(Clone, Copy, Debug)]
pub struct Stat {
    pub size: u64,
    pub mtime: i64,
}

// A group sort's metadata pass already read by the caller, so each group sorts without a second pass.
#[derive(Clone, Copy)]
pub(crate) enum PreStat<'a> {
    None,
    Stats(&'a [Stat]),
    Born(&'a [Option<(i64, u32)>]),
}

pub(super) fn stat_workers() -> usize {
    static WORKERS: OnceLock<usize> = OnceLock::new();
    *WORKERS.get_or_init(|| {
        std::thread::available_parallelism()
            .map(|w| w.get())
            .unwrap_or(1)
    })
}

// The metadata pass: every row once, in listing order, so the caller's index i is row i. Split
// across the cores because the pass is IO-bound cold, measured at 1005 ms serial against
// 282 ms on twelve threads at 100k rows; available_parallelism follows the affinity mask, so
// `taskset -c 0` is how the serial figure is taken from the same binary.
pub fn stat_all(base: &Path, l: &Listing) -> (Vec<Stat>, f64) {
    let t = Instant::now();
    let flat = l.gio_meta.is_empty() && l.len() > 1 && !l.names.as_bytes().contains(&b'/');
    let open = (flat && netfs_pass::reads_plus(base))
        .then(|| netfs_pass::warm_readdirplus(base, window::current_pace().as_deref()))
        .flatten();
    let dont_sync = open.is_some();
    let dir = StatDirectory::with_open(base, open);
    let (stats, _) = stat_all_at(Some(base), l, !dont_sync, |_, name, buf| {
        stat_one_with(&dir, name, buf, dont_sync)
    });
    (stats, t.elapsed().as_secs_f64() * 1000.0)
}

// The seam the kept pass and the tests share: a prefetched gio listing answers from its store with no stat at all.
#[cfg(test)]
pub(super) fn stat_all_with(
    l: &Listing,
    stat: impl Fn(usize, &str, &mut NameBuffer) -> Stat + Sync,
) -> (Vec<Stat>, f64) {
    stat_all_at(None, l, true, stat)
}

pub(super) fn stat_all_at(
    base: Option<&Path>,
    l: &Listing,
    remote_early: bool,
    stat: impl Fn(usize, &str, &mut NameBuffer) -> Stat + Sync,
) -> (Vec<Stat>, f64) {
    let cached = |g: &GioMeta| Stat {
        size: g.size,
        mtime: g.mtime,
    };
    let early = remote_early
        && l.gio_meta.is_empty()
        && l.len() > 1
        && l.len() < READ_PARALLEL_ROWS
        && base.is_some_and(early_threads);
    read_all_at(base, l, Stat { size: 0, mtime: 0 }, cached, stat, early)
}

// A network or FUSE mount pays a round trip per stat, so one fast row proves nothing there.
// Uses the thread-local POLLPRI-cached mount table so sorting many small folders reads mountinfo at most once.
pub(super) fn early_threads(base: &Path) -> bool {
    crate::backend::iomount::mount_table().is_ok_and(|table| table.is_remote(base))
}

// One value per row in listing order: a gio row answers from `cached`, every other row from `read`.
#[cfg(test)]
pub(super) fn read_all<T: Clone + Send>(
    l: &Listing,
    empty: T,
    cached: impl Fn(&GioMeta) -> T,
    read: impl Fn(usize, &str, &mut NameBuffer) -> T + Sync,
    early: bool,
) -> (Vec<T>, f64) {
    read_all_at(None, l, empty, cached, read, early)
}

pub(super) fn read_all_at<T: Clone + Send>(
    base: Option<&Path>,
    l: &Listing,
    empty: T,
    cached: impl Fn(&GioMeta) -> T,
    read: impl Fn(usize, &str, &mut NameBuffer) -> T + Sync,
    early: bool,
) -> (Vec<T>, f64) {
    let t = Instant::now();
    let n = l.len();
    let pace = window::current_pace();
    if let Some(done) = remote::try_read_all(base, l, &empty, pace.as_deref(), &read) {
        return done;
    }
    let stopped = || pace.as_ref().is_some_and(|pace| pace.stopped());
    let read = |i: usize, name: &str, buf: &mut NameBuffer| {
        let value = read(i, name, buf);
        pace.iter().for_each(|pace| pace.beat());
        value
    };
    if !l.gio_meta.is_empty() {
        let mut buf = [0; NAME_BUF_BYTES];
        let out: Vec<T> = (0..n)
            .map(|i| match l.gio_for(i) {
                Some(g) => cached(g),
                None if stopped() => empty.clone(),
                None => read(i, l.name(i), &mut buf),
            })
            .collect();
        return (out, t.elapsed().as_secs_f64() * 1000.0);
    }
    if (early && n > 1) || n >= READ_PARALLEL_ROWS {
        read_parallel(l, empty, read, &stopped, t)
    } else {
        read_serial(l, empty, read, &stopped, t)
    }
}

fn read_parallel<T: Clone + Send>(
    l: &Listing,
    empty: T,
    read: impl Fn(usize, &str, &mut NameBuffer) -> T + Sync,
    stopped: &(impl Fn() -> bool + Sync),
    t: Instant,
) -> (Vec<T>, f64) {
    let mut out = vec![empty; l.len()];
    read_chunks(l, &mut out, 0, &read, stopped);
    (out, t.elapsed().as_secs_f64() * 1000.0)
}

#[inline(never)]
fn read_serial<T: Clone + Send>(
    l: &Listing,
    empty: T,
    read: impl Fn(usize, &str, &mut NameBuffer) -> T + Sync,
    stopped: &(impl Fn() -> bool + Sync),
    t: Instant,
) -> (Vec<T>, f64) {
    let n = l.len();
    let mut out = vec![empty; n];
    let mut parallel_from = n;
    let mut buf = [0; NAME_BUF_BYTES];
    for (i, slot) in out.iter_mut().enumerate() {
        if stopped() {
            break;
        }
        *slot = read(i, l.name(i), &mut buf);
        let check = i < 8 || (i & 63) == 0;
        if check && n - (i + 1) > 1 && t.elapsed().as_secs_f64() * 1000.0 >= SLOW_PASS_MS {
            parallel_from = i + 1;
            break;
        }
    }
    if parallel_from < n {
        read_chunks(l, &mut out[parallel_from..], parallel_from, &read, stopped);
    }
    (out, t.elapsed().as_secs_f64() * 1000.0)
}

pub(super) fn read_chunks<T: Send>(
    l: &Listing,
    out: &mut [T],
    start: usize,
    read: &(impl Fn(usize, &str, &mut NameBuffer) -> T + Sync),
    stopped: &(impl Fn() -> bool + Sync),
) {
    if out.is_empty() || stopped() {
        return;
    }
    let workers = stat_workers().min(out.len());
    // Ceiling division, so every row lands in exactly one chunk; max(1) keeps chunks_mut off zero.
    let per_worker = out.len().div_ceil(workers).max(1);
    std::thread::scope(|s| {
        for (k, slots) in out.chunks_mut(per_worker).enumerate() {
            let first = start + k * per_worker;
            s.spawn(move || {
                let mut buf = [0; NAME_BUF_BYTES];
                for (j, slot) in slots.iter_mut().enumerate() {
                    if stopped() {
                        break;
                    }
                    *slot = read(first + j, l.name(first + j), &mut buf);
                }
            });
        }
    });
}
