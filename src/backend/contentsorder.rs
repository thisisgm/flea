use super::*;
use flea::bytename::ExactText as _;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

#[cfg(test)]
#[path = "contentsorder_tests.rs"]
mod tests;

// CHANGES.md search-ranked: nearest the searched folder first, then by the file's own name, then by its folders.
// Precomputes slash depth and basename offset once per hit so sorting avoids rescanning paths on every comparison.
pub(in crate::backend) fn sort_ranked<T>(items: &mut Vec<T>, path: impl Fn(&T) -> &[u8]) {
    use crate::backend::sort::name_order;
    if items.len() <= 1 {
        return;
    }
    let mut keys: Vec<(u32, u32, u32)> = items
        .iter()
        .enumerate()
        .map(|(idx, item)| {
            let bytes = path(item);
            let mut depth = 0u32;
            let mut base = 0u32;
            for at in memchr::memchr_iter(b'/', bytes) {
                depth += 1;
                base = (at + 1) as u32;
            }
            (depth, base, idx as u32)
        })
        .collect();
    keys.sort_by(|&(da, ba, ia), &(db, bb, ib)| {
        let (pa, pb) = (path(&items[ia as usize]), path(&items[ib as usize]));
        da.cmp(&db)
            .then_with(|| name_order(&pa[ba as usize..], &pb[bb as usize..]))
            .then_with(|| name_order(pa, pb))
    });
    let mut old: Vec<Option<T>> = items.drain(..).map(Some).collect();
    for (_, _, idx) in keys {
        if let Some(item) = old[idx as usize].take() {
            items.push(item);
        }
    }
}

type Sorted = (
    super::super::listing::Listing,
    f64,
    f64,
    Result<(Vec<super::super::meta::Meta>, f64), FleaError>,
);

pub(crate) struct Remote {
    by: String,
    order: String,
    anchor: Option<String>,
    outcome: Result<Result<Sorted, String>, FleaError>,
}

// Span offsets survive ordering, including two distinct names with the same lossy display.
pub fn sort(
    line: &str,
    anchor: Option<&str>,
    out: &mut impl Write,
    st: &mut State,
    tb: &Tables,
    pool: &Pool,
    tx: &Sender<Event>,
) {
    let Some(held) = st.contents.held.as_ref() else {
        return;
    };
    let by = field_str(line, "by").unwrap_or_default();
    if ["size", "mtime", "date", "btime", "created"].contains(&by.as_str())
        && held.matches.iter().any(|hit| !hit.operable)
    {
        super::super::run::say(out, &identity_error("sort"));
        return;
    }
    let snap = match super::super::iomount::mount_snapshot() {
        Ok(snap) => snap,
        Err(err) => {
            super::super::run::say(
                out,
                &super::super::proto::error_line(&away::mountinfo_failure("sort", &st.base, err)),
            );
            return;
        }
    };
    if !snap.table.is_remote(&st.base) {
        let old_offs: Vec<u32> = st.listing.spans.iter().map(|span| span.off).collect();
        let mut listing = std::mem::replace(
            &mut st.listing,
            super::super::listing::Listing::with_reserve(0, 0),
        );
        match super::super::ordering::request(&mut listing, &st.base, &tb.mime, line) {
            Ok((pass_ms, sort_ms, _)) => {
                st.contents.order = Some(line.to_owned());
                let count = apply_sorted(st, pool, &old_offs, listing);
                emit_sorted_head(out, st, anchor, pass_ms, sort_ms, count);
                let held = st.contents.held.as_ref().expect("contents sort snapshot");
                let read = away::stat_local_window(&st.base, &st.listing, &held.matches, 0, count);
                emit_window_rows(out, st, tb, (0, count), Ok(read));
            }
            Err(msg) => {
                st.listing = listing;
                refuse(out, by, msg);
            }
        }
        return;
    }
    let non_operable: HashSet<u32> = st
        .listing
        .spans
        .iter()
        .zip(&held.matches)
        .filter(|(_, hit)| !hit.operable)
        .map(|(span, _)| span.off)
        .collect();
    let count = held.ask.count;
    let base = st.base.clone();
    let mut listing = st.listing.clone();
    let mime = Arc::clone(&tb.mime);
    let request = line.to_owned();
    let table = Arc::clone(&snap.table);
    let anchor = anchor.map(str::to_owned);
    st.contents.away.read(tx, move || {
        let order = request.clone();
        let sort_base = base.clone();
        let sorted = super::super::iomount::call_paced_in(
            &sort_base,
            &table,
            "sort",
            super::super::iomount::BULK_DEADLINE,
            move |pace| {
                #[cfg(test)]
                away::held(&base.to_string_lossy(), away::Stage::Sort);
                super::super::meta::with_pace(pace, || {
                    super::super::ordering::request(&mut listing, &base, &mime, &request)
                })
                .map(|(pass_ms, sort_ms, _)| (listing, pass_ms, sort_ms))
                .map_err(str::to_owned)
            },
        );
        let outcome = sorted.map(|inner| {
            inner.map(|(listing, pass_ms, sort_ms)| {
                let first = away::stat_remote_sorted_first(
                    sort_base,
                    table,
                    &listing,
                    &non_operable,
                    count,
                );
                (listing, pass_ms, sort_ms, first)
            })
        });
        away::Work::Sort(Box::new(Remote {
            by,
            order,
            anchor,
            outcome,
        }))
    });
}

pub(super) fn land(
    out: &mut impl Write,
    st: &mut State,
    tb: &Tables,
    pool: &Pool,
    Remote {
        by,
        order,
        anchor,
        outcome,
    }: Remote,
) {
    let (listing, pass_ms, sort_ms, first) = match outcome {
        Ok(Ok(sorted)) => sorted,
        Ok(Err(msg)) => return refuse(out, by, &msg),
        Err(error) => return super::super::run::say(out, &super::super::proto::error_line(&error)),
    };
    if st.contents.held.is_none() {
        return;
    }
    let old_offs: Vec<u32> = st.listing.spans.iter().map(|span| span.off).collect();
    st.contents.order = Some(order);
    let count = apply_sorted(st, pool, &old_offs, listing);
    emit_sorted_head(out, st, anchor.as_deref(), pass_ms, sort_ms, count);
    emit_window_rows(out, st, tb, (0, count), first);
}

fn refuse(out: &mut impl Write, by: String, msg: &str) {
    let error = FleaError {
        where_: "sort".into(),
        path: by,
        msg: msg.into(),
    };
    super::super::run::say(out, &super::super::proto::error_line(&error));
}

fn apply_sorted(
    st: &mut State,
    pool: &Pool,
    old_offs: &[u32],
    listing: super::super::listing::Listing,
) -> usize {
    let held = st.contents.held.as_mut().expect("contents sort snapshot");
    reorder(&mut held.matches, old_offs, &listing);
    let count = held.ask.count;
    st.listing = listing;
    st.contents.remap_source = None;
    forget_rows(st, pool);
    count
}

pub(super) fn restore(
    listing: &mut crate::backend::listing::Listing,
    hits: &mut Vec<flea::ui_logic_file_search::ContentsMatch>,
    base: &std::path::Path,
    mime: &crate::backend::mime::Db,
    line: &str,
) {
    let by = field_str(line, "by").unwrap_or_default();
    if ["size", "mtime", "date", "btime", "created"].contains(&by.as_str())
        && hits.iter().any(|hit| !hit.operable)
    {
        return;
    }
    let offs: Vec<_> = listing.spans.iter().map(|span| span.off).collect();
    if crate::backend::ordering::request(listing, base, mime, line).is_ok() {
        reorder(hits, &offs, listing);
    }
}

fn reorder(
    hits: &mut Vec<flea::ui_logic_file_search::ContentsMatch>,
    old_offs: &[u32],
    listing: &crate::backend::listing::Listing,
) {
    let mut matches: HashMap<_, _> = old_offs.iter().copied().zip(hits.drain(..)).collect();
    *hits = listing
        .spans
        .iter()
        .enumerate()
        .map(|(row, span)| {
            let mut hit = matches.remove(&span.off).expect("sort preserves spans");
            hit.row = row;
            hit
        })
        .collect();
}

fn emit_sorted_head(
    out: &mut impl Write,
    st: &State,
    anchor: Option<&str>,
    pass_ms: f64,
    sort_ms: f64,
    count: usize,
) {
    let held = st.contents.held.as_ref().expect("contents sort snapshot");
    let (r#gen, dev, writable) = (held.ask.r#gen, held.dev, held.writable);
    let mut listed = super::super::proto::listed_gen_line(
        st.listing.len(),
        pass_ms,
        sort_ms,
        dev,
        &st.base.exact_text(),
        writable,
        r#gen,
    );
    if let Some(anchor) = anchor {
        listed = super::super::proto::with_anchor(
            &listed,
            anchor,
            st.listing
                .index_of(&st.base, &flea::bytename::view(anchor))
                .map_or(-1, |row| row as isize),
        );
    }
    metadata(out, st, 0, count);
    super::super::run::say(out, &super::super::rowguard::stamped(listed, st.generation));
}
