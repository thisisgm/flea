use super::*;

use crate::backend::{iomount, listing::Listing, meta::Meta};
use std::{path::PathBuf, sync::Arc};

type Watches<'a> = (
    &'a mut crate::backend::watch::Watch,
    &'a crate::backend::watchpoll::Poller,
);

pub(super) fn ready(
    out: &mut impl Write,
    st: &mut State,
    tb: &Tables,
    pool: &Pool,
    tx: &Sender<Event>,
    watches: Watches<'_>,
    (mut snapshot, refresh): (contents::Snapshot, bool),
) {
    let ask = snapshot.ask.clone();
    let (mut listing, partial_reason) = away::filter_snapshot(&ask, &mut snapshot, &tb.mime);
    let base = flea::bytename::exact(&ask.path);
    let snap = iomount::mount_snapshot();
    let (start, count) = if refresh { st.contents.window } else { (0, ask.count) };
    let window = (start.min(listing.len()), count);
    let order = st.contents.order.clone().filter(|_| refresh);
    if let Ok(snap) = &snap
        && snap.table.is_remote(&base)
        && (!snapshot.matches.is_empty() && count > 0 || order.is_some())
    {
        let table = Arc::clone(&snap.table);
        let mime = Arc::clone(&tb.mime);
        st.contents.away.read(tx, move || {
            let done = away::DoneRemote {
                ask,
                snapshot,
                listing,
                partial_reason,
                window,
                read: Ok((Vec::new(), 0.0)),
                refresh,
            };
            read_remote(base, table, done, mime, order)
        });
        return;
    }
    if let Some(line) = order {
        order::restore(&mut listing, &mut snapshot.matches, &base, &tb.mime, &line);
    }
    let read = match snap {
        _ if snapshot.matches.is_empty() || count == 0 => Ok((Vec::new(), 0.0)),
        Err(err) => Err(away::mountinfo_failure("window", &base, err)),
        Ok(snap) => Ok(crate::backend::meta::reach::with_mounts(
            &snap.table,
            || away::stat_local_window(&base, &listing, &snapshot.matches, window.0, count),
        )),
    };
    publish_done(
        out,
        st,
        tb,
        pool,
        tx,
        watches,
        away::DoneRemote {
            ask,
            snapshot,
            listing,
            partial_reason,
            window,
            read,
            refresh,
        },
    );
}

fn read_remote(
    base: PathBuf,
    table: Arc<crate::backend::mountinfo::MountTable>,
    mut done: away::DoneRemote,
    mime: Arc<crate::backend::mime::Db>,
    order: Option<String>,
) -> away::Work {
    if let Some(order) = order {
        let path = base.clone();
        let sorted =
            iomount::call_paced_in(&base, &table, "sort", iomount::BULK_DEADLINE, move |pace| {
                crate::backend::meta::with_pace(pace, || {
                    order::restore(
                        &mut done.listing,
                        &mut done.snapshot.matches,
                        &path,
                        &mime,
                        &order,
                    );
                });
                done
            });
        let Ok(sorted) = sorted else {
            return away::Work::Discard;
        };
        done = sorted;
    }
    if let Some(stat) = away::prepare_remote_window(
        base,
        table,
        &done.listing,
        &done.snapshot.matches,
        done.window,
        #[cfg(test)]
        away::Stage::Done,
    ) {
        done.read = stat();
    }
    away::Work::Done(Box::new(done))
}

fn same_snapshot(st: &State, next: &contents::Snapshot, listing: &Listing, metas: &[Meta]) -> bool {
    st.contents.held.as_ref().is_some_and(|held| {
        held.matches == next.matches
            && held.partial == next.partial
            && held.dev == next.dev
            && held.writable == next.writable
            && st.contents.window_rows == metas
            && st
                .listing
                .spans
                .iter()
                .zip(&listing.spans)
                .all(|(a, b)| a.rule_hidden() == b.rule_hidden())
    })
}

pub(super) fn publish_done(
    out: &mut impl Write,
    st: &mut State,
    tb: &Tables,
    pool: &Pool,
    tx: &Sender<Event>,
    watches: Watches<'_>,
    away::DoneRemote {
        ask,
        snapshot,
        listing,
        partial_reason,
        window,
        read,
        refresh,
    }: away::DoneRemote,
) {
    if refresh
        && read.as_ref().map_or(true, |(metas, _)| {
            same_snapshot(st, &snapshot, &listing, metas)
        })
    {
        return;
    }
    crate::backend::run::close_search_session(st);
    let _ = crate::backend::searchreq::finish_search(out, st, true);
    let base = flea::bytename::exact(&ask.path);
    if !refresh {
        st.contents.order = None;
        watches.0.commit(Vec::new());
        watches.0.hidden = ask.hidden;
        watches.0.ancestry.follow(&base);
        watches.1.set(base.clone());
        watches.1.set_children(std::iter::empty());
    } else {
        watches.1.rebase(&base);
    }
    forget_rows(st, pool);
    st.base = base;
    st.held = Held::Walk;
    st.listing = listing;
    let (n, scanned) = (snapshot.matches.len(), snapshot.scanned);
    let listed = crate::backend::proto::listed_gen_line(
        n,
        snapshot.ms,
        0.,
        snapshot.dev,
        &ask.path,
        snapshot.writable,
        ask.r#gen,
    );
    st.contents.held = Some(snapshot);
    metadata(out, st, window.0, window.1);
    crate::backend::run::say(
        out,
        &crate::backend::rowguard::stamped(listed, st.generation),
    );
    emit_window_rows(out, st, tb, window, read);
    let ms = st.contents.held.as_ref().map_or(0., |held| held.ms);
    let unsafe_n = st.contents.held.as_ref().map_or(0, |held| {
        held.matches.iter().filter(|hit| !hit.operable).count()
    });
    let (partial, reason) = (partial_reason.is_some(), partial_reason.unwrap_or_default());
    crate::backend::run::say(
        out,
        &format!(
            r#"{{"t":"searched","n":{n},"scanned":{scanned},"ms":{ms:.3},"cancelled":false,"gen":{},"walking":false,"partial":{partial},"partial_reason":"{reason}","nonoperable":{unsafe_n}}}"#,
            ask.r#gen
        ),
    );
    if !refresh && let Err(reason) = st.contents.initial_landed(tx) {
        error(out, Some(&ask), &reason);
    }
}

pub(super) fn cancel_line(out: &mut impl Write, ask: &Ask, close: bool) {
    let line = if close {
        format!(
            r#"{{"t":"searchclosed","path":"{}","gen":{}}}"#,
            escape(&ask.path),
            ask.r#gen
        )
    } else {
        format!(
            r#"{{"t":"searched","n":0,"scanned":0,"ms":0.000,"cancelled":true,"gen":{},"walking":false}}"#,
            ask.r#gen
        )
    };
    crate::backend::run::say(out, &line);
}
