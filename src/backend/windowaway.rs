//! A window of a remote folder, statted on its mount's worker while the loop serves everything else.
use super::*;
use crate::backend::listing::Listing;
use crate::backend::meta::reach;
use crate::backend::listwork::{requestgen, Gate, Rows};
use crate::backend::run::sort_request::{self, Pending};
use crate::backend::thumbs::Pool;

// Who asked decides the answer: a window request answers a lost read with its error alone,
// while a sort's first rows hold the pending listing until they land so listed + rows stay paired.
enum Asked {
    Window { picker: Option<usize> },
    First(Box<Pending>),
}

pub(crate) struct Ask {
    start: usize,
    count: usize,
    asked: Asked,
}

impl Ask {
    fn window(start: usize, count: usize, picker: Option<usize>) -> Ask {
        Ask {
            start,
            count,
            asked: Asked::Window { picker },
        }
    }

    fn first(start: usize, count: usize, pending: Pending) -> Ask {
        Ask {
            start,
            count,
            asked: Asked::First(Box::new(pending)),
        }
    }
}

pub(crate) struct Remote {
    ask: Ask,
    read: Result<(Vec<Meta>, f64, bool), FleaError>,
}

// A local window answers here and now; a remote one goes out and holds the gate until it lands.
pub(crate) fn ask(
    out: &mut impl Write,
    st: &mut State,
    tb: &Tables,
    gate: &mut Gate,
    start: usize,
    count: usize,
    picker: Option<usize>,
) {
    // Recents has a local base even when a row needs a bounded reader. Only copy the requested slice.
    if st.listing.named_paths
        && let Ok(table) = crate::backend::iomount::mount_table()
        && reach::has_blocking_mount(&table)
    {
        let end = start.saturating_add(count).min(st.listing.len());
        let mut rows = Listing::empty();
        rows.named_paths = true;
        for i in start..end {
            let span = st.listing.spans[i];
            rows.push_entry(st.listing.name(i), span.is_dir, span.is_symlink());
        }
        let base = st.base.clone();
        gate.read("window", base.clone(), base.clone(), picker, move |_permit| {
            let (metas, ms) = reach::with_mounts(&table, || {
                crate::backend::meta::stat_range(&base, &rows, 0, rows.len())
            });
            Rows::Window(Remote {
                ask: Ask::window(start, count, picker),
                read: Ok((metas, ms, false)),
            })
        });
        gate.mark_paths_window();
        return;
    }
    match read(st, start, count) {
        Ok(Read::Away(stat)) => {
            let mount = stat.mount();
            let ask = Ask::window(start, count, picker);
            let cap = gate.read_cap();
            gate.read("window", st.base.clone(), mount, picker, move |permit| {
                Rows::Window(Remote {
                    ask,
                    read: stat.run(Some(permit), Some(cap)),
                })
            });
        }
        Ok(Read::Here(metas, ms)) => land_window(out, st, tb, start, picker, Ok((metas, ms, false))),
        Err(error) => land_window(out, st, tb, start, picker, Err(error)),
    }
}

// A remote sort's first window holds the sorted listing unpublished until its rows land,
// so letting it go for another folder never leaves an orphaned listed line on the wire.
#[allow(clippy::too_many_arguments)]
pub(crate) fn ask_first(
    out: &mut impl Write,
    st: &mut State,
    tb: &Tables,
    pool: &Pool,
    gate: &mut Gate,
    start: usize,
    count: usize,
    pending: Pending,
) {
    match read_listing(&st.base, pending.listing(), start, count) {
        Ok(Read::Away(stat)) => {
            let mount = stat.mount();
            let ask = Ask::first(start, count, pending);
            let cap = gate.read_cap();
            // If gate.read fails before stat.run (at cap, spawn error, or panic), pending is dropped
            // without a listed line; reporting "sort" lets the client clear its queued sort cleanly.
            gate.read("sort", st.base.clone(), mount, None, move |permit| {
                Rows::Window(Remote {
                    ask,
                    read: stat.run(Some(permit), Some(cap)),
                })
            });
        }
        Ok(Read::Here(metas, ms)) => {
            land_first(out, st, tb, pool, start, count, pending, Ok((metas, ms, false)));
        }
        Err(error) => {
            land_first(out, st, tb, pool, start, count, pending, Err(error));
        }
    }
}

pub(crate) fn land(
    out: &mut impl Write,
    st: &mut State,
    tb: &Tables,
    pool: &Pool,
    Remote { ask, read }: Remote,
) {
    match ask.asked {
        Asked::First(pending) => {
            land_first(out, st, tb, pool, ask.start, ask.count, *pending, read);
        }
        Asked::Window { picker } => land_window(out, st, tb, ask.start, picker, read),
    }
}

#[allow(clippy::too_many_arguments)]
fn land_first(
    out: &mut impl Write,
    st: &mut State,
    tb: &Tables,
    pool: &Pool,
    start: usize,
    count: usize,
    pending: Pending,
    read: Result<(Vec<Meta>, f64, bool), FleaError>,
) {
    sort_request::publish_pending(out, st, pool, pending);
    let read = read.map(|(metas, ms, failed)| {
        if failed {
            st.listing.mark_refill_skip();
        }
        with_links(st, start, (metas, ms))
    });
    put_window(out, st, start, count, tb, None, read);
    out.flush().ok();
    sort_request::trim_after(st.listing.len());
}

fn land_window(
    out: &mut impl Write,
    st: &mut State,
    tb: &Tables,
    start: usize,
    picker: Option<usize>,
    read: Result<(Vec<Meta>, f64, bool), FleaError>,
) {
    let read = read.map(|(metas, ms, failed)| {
        if failed {
            st.listing.mark_refill_skip();
        }
        with_links(st, start, (metas, ms))
    });
    let out = &mut requestgen::Writer::new(out, picker);
    let line = match read {
        Ok((metas, ms)) => {
            if st.held == Held::Walk && st.search_session.is_some() {
                remember_window(st, start, &metas);
            }
            let line = window_line(st, tb, &metas, start, ms);
            crate::backend::rowguard::stamped(line, st.generation)
        }
        Err(error) => error_line(&error),
    };
    writeln!(out, "{line}").ok();
    out.flush().ok();
}
