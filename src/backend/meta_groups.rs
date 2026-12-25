//! The metadata pass over every open outline group in one batch, sharing the adaptive threading rule.
use super::{
    stat_btime_one, stat_one, stat_workers, GioMeta, Listing, NameBuffer, Stat, StatDirectory,
    NAME_BUF_BYTES, READ_PARALLEL_ROWS, SLOW_PASS_MS,
};
use std::path::Path;
use std::time::Instant;

type BornTime = Option<(i64, u32)>;

// One pass over every open outline group's rows, on the caller while it looks cheap.
pub(crate) fn stat_groups(groups: &[(&Path, &Listing)]) -> (Vec<Vec<Stat>>, f64) {
    read_groups(
        groups,
        Stat { size: 0, mtime: 0 },
        |g| Stat {
            size: g.size,
            mtime: g.mtime,
        },
        stat_one,
    )
}

// The birth-time pass over every open outline group's rows; gio rows carry no creation time.
pub(crate) fn stat_btime_groups(groups: &[(&Path, &Listing)]) -> (Vec<Vec<BornTime>>, f64) {
    read_groups(groups, None, |_| None, stat_btime_one)
}

fn read_groups<'a, T: Clone + Send + Sync>(
    groups: &[(&'a Path, &'a Listing)],
    empty: T,
    cached: impl Fn(&GioMeta) -> T + Sync,
    read: impl Fn(&StatDirectory<'_>, &str, &mut NameBuffer) -> T + Sync,
) -> (Vec<Vec<T>>, f64) {
    let t = Instant::now();
    let pace = super::window::current_pace();
    let stopped = || pace.as_ref().is_some_and(|pace| pace.stopped());
    let mut offsets = Vec::with_capacity(groups.len() + 1);
    offsets.push(0);
    for (_, l) in groups {
        offsets.push(offsets.last().copied().unwrap_or(0) + l.len());
    }
    let total = *offsets.last().unwrap_or(&0);
    if total == 0 {
        return (groups.iter().map(|_| Vec::new()).collect(), 0.0);
    }
    let mut out: Vec<Vec<T>> = groups
        .iter()
        .map(|(_, l)| Vec::with_capacity(l.len()))
        .collect();
    let mut parallel_from = total;
    if total >= READ_PARALLEL_ROWS || (total > 1 && early_threads_groups(groups)) {
        parallel_from = 0;
    } else {
        let mut buf = [0; NAME_BUF_BYTES];
        let mut g = 0usize;
        let mut dir_g = usize::MAX;
        let mut dir: Option<StatDirectory<'a>> = None;
        for f in 0..total {
            while f >= offsets[g + 1] {
                g += 1;
            }
            let (base, l) = groups[g];
            let row = f - offsets[g];
            let value = if !l.gio_meta.is_empty()
                && let Some(meta) = l.gio_for(row)
            {
                cached(meta)
            } else if stopped() {
                empty.clone()
            } else {
                if dir_g != g {
                    dir_g = g;
                    dir = Some(StatDirectory::new(base));
                }
                let Some(dir) = dir.as_ref() else {
                    unreachable!();
                };
                let value = read(dir, l.name(row), &mut buf);
                if let Some(active) = pace.as_deref() {
                    active.beat();
                }
                value
            };
            out[g].push(value);
            let check = f < 8 || (f & 63) == 0;
            if check
                && total - (f + 1) > 1
                && t.elapsed().as_secs_f64() * 1000.0 >= SLOW_PASS_MS
                && !stopped()
            {
                parallel_from = f + 1;
                break;
            }
        }
    }
    if parallel_from < total {
        if stopped() {
            for (slot, (_, l)) in out.iter_mut().zip(groups) {
                slot.resize(l.len(), empty.clone());
            }
            return (out, t.elapsed().as_secs_f64() * 1000.0);
        }
        let rest = total - parallel_from;
        let workers = stat_workers().min(rest);
        let per_worker = rest.div_ceil(workers).max(1);
        let cached_ref = &cached;
        let read_ref = &read;
        let offsets_ref = &offsets;
        let empty_ref = &empty;
        let pace_ref = pace.as_deref();
        std::thread::scope(|s| {
            let handles: Vec<_> = (parallel_from..total)
                .step_by(per_worker)
                .map(|start| {
                    let end = (start + per_worker).min(total);
                    s.spawn(move || {
                        read_group_range(
                            start,
                            end,
                            offsets_ref,
                            groups,
                            empty_ref,
                            pace_ref,
                            cached_ref,
                            read_ref,
                        )
                    })
                })
                .collect();
            let mut f = parallel_from;
            let mut g = offsets.partition_point(|&o| o <= f).saturating_sub(1);
            for handle in handles {
                let values = match handle.join() {
                    Ok(values) => values,
                    Err(panic) => std::panic::resume_unwind(panic),
                };
                for value in values {
                    while f >= offsets[g + 1] {
                        g += 1;
                    }
                    out[g].push(value);
                    f += 1;
                }
            }
        });
    }
    (out, t.elapsed().as_secs_f64() * 1000.0)
}

fn early_threads_groups(groups: &[(&Path, &Listing)]) -> bool {
    let mut uncached = groups
        .iter()
        .filter(|(_, l)| l.gio_meta.len() < l.len())
        .map(|(base, _)| *base)
        .peekable();
    if uncached.peek().is_none() {
        return false;
    }
    let Ok(table) = crate::backend::iomount::mount_table() else {
        return false;
    };
    uncached.any(|base| table.is_remote(base))
}

#[allow(clippy::too_many_arguments)]
fn read_group_range<'a, T: Clone + Send>(
    start: usize,
    end: usize,
    offsets: &[usize],
    groups: &[(&'a Path, &'a Listing)],
    empty: &T,
    pace: Option<&crate::backend::iomount::Pace>,
    cached: &(impl Fn(&GioMeta) -> T + Sync),
    read: &(impl Fn(&StatDirectory<'_>, &str, &mut NameBuffer) -> T + Sync),
) -> Vec<T> {
    let mut out = Vec::with_capacity(end - start);
    let mut buf = [0; NAME_BUF_BYTES];
    let mut g = offsets.partition_point(|&o| o <= start).saturating_sub(1);
    let mut dir_g = usize::MAX;
    let mut dir: Option<StatDirectory<'a>> = None;
    for f in start..end {
        while f >= offsets[g + 1] {
            g += 1;
        }
        let (base, l) = groups[g];
        let row = f - offsets[g];
        if !l.gio_meta.is_empty()
            && let Some(meta) = l.gio_for(row)
        {
            out.push(cached(meta));
            continue;
        }
        if pace.is_some_and(crate::backend::iomount::Pace::stopped) {
            out.push(empty.clone());
            continue;
        }
        if dir_g != g {
            dir_g = g;
            dir = Some(StatDirectory::new(base));
        }
        let Some(dir) = dir.as_ref() else {
            unreachable!();
        };
        let value = read(dir, l.name(row), &mut buf);
        if let Some(active) = pace {
            active.beat();
        }
        out.push(value);
    }
    out
}
