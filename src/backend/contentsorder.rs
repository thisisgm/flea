use super::*;
use flea::bytename::ExactText as _;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

type Sorted = (
    super::super::listing::Listing,
    f64,
    f64,
    Result<(Vec<super::super::meta::Meta>, f64), FleaError>,
);

pub(crate) struct Remote {
    by: String,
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
        let mut listing =
            std::mem::replace(&mut st.listing, super::super::listing::Listing::with_reserve(0, 0));
        match super::super::ordering::request(&mut listing, &st.base, &tb.mime, line) {
            Ok((pass_ms, sort_ms, _)) => {
                let count = apply_sorted(st, pool, &old_offs, listing);
                emit_sorted_head(out, st, anchor, pass_ms, sort_ms, count);
                rows_local(out, st, tb, 0, count);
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
                let first =
                    away::stat_remote_sorted_first(sort_base, table, &listing, &non_operable, count);
                (listing, pass_ms, sort_ms, first)
            })
        });
        away::Work::Sort(Box::new(Remote {
            by,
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
    let count = apply_sorted(st, pool, &old_offs, listing);
    emit_sorted_head(out, st, anchor.as_deref(), pass_ms, sort_ms, count);
    emit_first_rows(out, st, tb, count, first);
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
    let mut matches: HashMap<_, _> = old_offs
        .iter()
        .copied()
        .zip(held.matches.drain(..))
        .collect();
    held.matches = listing
        .spans
        .iter()
        .enumerate()
        .map(|(row, span)| {
            let mut hit = matches.remove(&span.off).expect("sort preserves spans");
            hit.row = row;
            hit
        })
        .collect();
    let count = held.ask.count;
    st.listing = listing;
    forget_rows(st, pool);
    count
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
