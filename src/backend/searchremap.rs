//! One immutable source listing survives unsolicited answers until its client remaps it.
use super::{
    listing::Listing,
    searchreq::SearchRow,
    searchsession::{Rest, Session, FIRST_WINDOW_DEFAULT},
    state::{Held, State},
};
use flea::{bytename::ExactText as _, jsondoc::Json};
use std::{collections::HashMap, path::PathBuf};

// The rows past `listing` stay unranked in `rest` until a request names one.
struct Snapshot {
    stamp: u64,
    listing: Listing,
    rest: Option<Rest>,
}

impl Snapshot {
    // Ranks on through `end`, never renumbering a row already written out.
    fn extend(&mut self, session: &mut Session, end: usize) -> Option<Vec<SearchRow>> {
        let adopted = self.listing.len();
        if adopted >= end {
            return None;
        }
        let rows = session.take_frozen_chunk(&mut self.rest, end, adopted)?;
        for (path, is_dir, rule_hidden) in &rows {
            self.listing.push_search_entry(path, *is_dir, *rule_hidden);
        }
        Some(rows)
    }
}

#[derive(Default)]
pub(crate) struct Remap {
    r#gen: usize,
    scope: PathBuf,
    previous: Option<Snapshot>,
}

impl Remap {
    // How many rows of the listing numbered `generation` wait in the snapshot rather than in the session.
    pub(crate) fn unsent(&self, generation: u64) -> usize {
        self.previous
            .as_ref()
            .filter(|previous| previous.stamp == generation)
            .and_then(|previous| previous.rest.as_ref())
            .map_or(0, Rest::len)
    }

    pub(crate) fn extend(&mut self, session: &mut Session, end: usize) -> Option<Vec<SearchRow>> {
        self.previous.as_mut()?.extend(session, end)
    }
}

#[test]
fn proto_search_remap_preserves_source_stamp_and_off_window_rows() {
    match super::proto::parse_request(
        r#"{"c":"searchremap","gen":7,"from":12,"rows":[0,900],"cursor":900}"#,
    ) {
        super::proto::Request::SearchRemap {
            r#gen,
            from,
            rows,
            cursor,
        } => {
            assert_eq!((r#gen, from, cursor), (7, 12, 900));
            assert_eq!(rows, [0, 900]);
        }
        _ => panic!("searchremap must parse as its own request"),
    }
}

pub(crate) fn freeze(st: &mut State) {
    if st.held == Held::Walk && st.search_remap.r#gen > 0 && st.search_remap.previous.is_none() {
        let rest = st.search_session.as_mut().and_then(Session::freeze_rest);
        if rest.is_none() {
            super::run::extend_search_listing(st, usize::MAX);
        }
        st.search_remap.previous = Some(Snapshot {
            stamp: st.generation,
            listing: st.listing.clone(),
            rest,
        });
    }
}

fn release(st: &mut State) {
    if st.search_remap.previous.take().is_some()
        && let Some(session) = st.search_session.as_mut()
    {
        session.release_frozen();
    }
}

pub(crate) fn landing(st: &mut State, r#gen: usize, scope: &std::path::Path) {
    if st.search_remap.r#gen != r#gen || st.search_remap.scope != scope {
        release(st);
    }
    st.search_remap.r#gen = r#gen;
    st.search_remap.scope = scope.to_owned();
}

// Each lookup reads a whole folder, so past this many missing paths ranking the remainder costs less.
const LOOKUPS: usize = 8;

// Where each path stands in the current listing, ranking its unsent matches only while a path that still exists is missing.
fn locate<'a>(st: &mut State, paths: &'a [String], near: usize) -> HashMap<&'a str, usize> {
    let mut steps = [near, usize::MAX].into_iter();
    if paths.len() > LOOKUPS {
        steps.next();
        super::run::extend_search_listing(st, near);
    }
    loop {
        let found: HashMap<&str, usize> = st
            .listing
            .indices_of(&st.base, paths)
            .into_iter()
            .collect();
        let missing: Vec<&str> = paths
            .iter()
            .map(String::as_str)
            .filter(|path| !found.contains_key(path))
            .take(LOOKUPS + 1)
            .collect();
        let exists = missing.len() > LOOKUPS
            || st
                .search_session
                .as_ref()
                .is_some_and(|session| missing.iter().any(|path| session.may_hold(path)));
        if !exists || !steps.any(|end| super::run::extend_search_listing(st, end)) {
            return found;
        }
    }
}

pub(crate) fn answer(
    st: &mut State,
    r#gen: usize,
    from: usize,
    rows: &[usize],
    cursor: usize,
) -> String {
    let valid = r#gen > 0
        && r#gen == st.search_remap.r#gen
        && st.held == Held::Walk
        && st.base == st.search_remap.scope
        && st
            .search_remap
            .previous
            .as_ref()
            .is_some_and(|previous| previous.stamp == from as u64);
    let mut mapped: Vec<usize> = Vec::new();
    let mut pointer = Json::Null;
    if valid {
        // A snapshot of the listing still shown is about to be released, so its rows are written out first.
        if from as u64 == st.generation {
            super::run::extend_search_listing(st, usize::MAX);
        }
        let end = rows.iter().copied().chain(std::iter::once(cursor)).max();
        let end = end.map_or(0, |row| row.saturating_add(1));
        if let Some(session) = st.search_session.as_mut() {
            st.search_remap.extend(session, end);
        }
        let named = |row: usize| {
            let source = &st.search_remap.previous.as_ref()?.listing;
            (row < source.len()).then(|| source.path(&st.base, row).exact_text().into_owned())
        };
        // The cursor's path goes last, after every marked row's.
        let mut paths: Vec<String> = rows.iter().filter_map(|&row| named(row)).collect();
        let marked = paths.len();
        paths.extend(named(cursor));
        // The client now holds the current listing, and the next index change snapshots that before mutating.
        release(st);
        let found = locate(st, &paths, end.saturating_add(FIRST_WINDOW_DEFAULT));
        let at = |path: &String| found.get(path.as_str()).copied();
        mapped.extend(paths[..marked].iter().filter_map(at));
        if let Some(at) = paths.get(marked).and_then(at) {
            pointer = Json::Num(at.to_string());
        }
        mapped.sort_unstable();
        mapped.dedup();
    }
    flea::jsondoc::render(&Json::Obj(vec![
        ("t".into(), Json::Str("searchremap".into())),
        ("ok".into(), Json::Bool(valid)),
        ("gen".into(), Json::Num(r#gen.to_string())),
        ("from".into(), Json::Num(from.to_string())),
        ("listing".into(), Json::Num(st.generation.to_string())),
        (
            "rows".into(),
            Json::Arr(
                mapped
                    .into_iter()
                    .map(|at| Json::Num(at.to_string()))
                    .collect(),
            ),
        ),
        ("cursor".into(), pointer),
    ]))
    .replace('\n', "")
}
