//! One immutable source listing survives unsolicited answers until its client remaps it.
use super::{
    listing::Listing,
    searchdelta::Shown,
    searchreq::SearchRow,
    searchsession::{Rest, Session, FIRST_WINDOW_DEFAULT},
    state::{Held, State},
};
use flea::{bytename::ExactText as _, jsondoc::Json};
use std::{collections::HashMap, path::PathBuf};

enum RestSource {
    Owned {
        rest: Option<Rest>,
        epoch: Option<u64>,
    },
    Live,
    // Speculatively promoted from Live by freeze(); demotes back to Live only if both generation and epoch still match.
    Promoted {
        rest: Option<Rest>,
        stamp: u64,
        epoch: Option<u64>,
    },
}

// The rows past `listing` stay unranked in `rest` until a request names one.
struct Snapshot {
    stamp: u64,
    listing: Listing,
    rest: RestSource,
}

impl Snapshot {
    // Ranks on through `end`, never renumbering a row already written out.
    fn extend(&mut self, session: &mut Session, end: usize) -> Option<Vec<SearchRow>> {
        let adopted = self.listing.len();
        if adopted >= end {
            return None;
        }
        let (RestSource::Owned { rest, .. } | RestSource::Promoted { rest, .. }) = &mut self.rest else {
            return None;
        };
        let rows = session.take_frozen_chunk(rest, end, adopted)?;
        for (path, is_dir, rule_hidden) in &rows {
            self.listing.push_search_entry(path, *is_dir, *rule_hidden);
        }
        Some(rows)
    }
}

struct Current {
    stamp: u64,
    epoch: u64,
    rest: Option<Rest>,
}

#[derive(Default)]
pub(crate) struct Remap {
    r#gen: usize,
    scope: PathBuf,
    shown: Shown,
    previous: Option<Snapshot>,
    current: Option<Current>,
    pub(super) window: super::searchdelta::ShownWindow,
}

impl Remap {
    // How many rows of the listing numbered `generation` wait in the snapshot rather than in the session.
    pub(crate) fn unsent(&self, generation: u64) -> usize {
        if let Some(current) = self.current.as_ref().filter(|current| current.stamp == generation) {
            return current.rest.as_ref().map_or(0, Rest::len);
        }
        self.previous.as_ref().and_then(|previous| match &previous.rest {
            RestSource::Owned { rest, .. } if previous.stamp == generation => rest.as_ref(),
            RestSource::Promoted { rest, stamp, .. } if *stamp == generation => rest.as_ref(),
            _ => None,
        }).map_or(0, Rest::len)
    }

    pub(crate) fn extend(&mut self, session: &mut Session, end: usize, adopted: usize) -> Option<Vec<SearchRow>> {
        if let Some(current) = &mut self.current {
            return session.take_frozen_chunk(&mut current.rest, end, adopted);
        }
        self.previous.as_mut()?.extend(session, end)
    }

    pub(crate) fn matches_shown(&self, answer: &super::searchreq::Answer, generation: u64) -> bool {
        self.r#gen > 0
            && self.r#gen == answer.r#gen
            && self.scope == answer.scope
            && self.shown.stamp == generation
            && !self.shown.walking
            && !self.shown.cancelled
            && !answer.walking
            && self.shown.partial == answer.partial
            && self.shown.total == answer.total
    }
}

pub(crate) fn session_epoch(st: &State) -> Option<u64> {
    st.search_session
        .as_ref()
        .and_then(|session| session.index.lock().ok().map(|index| index.epoch))
}

pub(crate) fn freeze(st: &mut State) {
    if st.held != Held::Walk || st.search_remap.r#gen == 0 {
        return;
    }
    if matches!(
        st.search_remap.previous.as_ref().map(|prev| &prev.rest),
        Some(RestSource::Live)
    ) {
        let epoch = session_epoch(st);
        let rest = st.search_session.as_mut().and_then(Session::freeze_rest);
        if rest.is_none() {
            super::run::extend_search_listing(st, usize::MAX);
        }
        if let Some(prev) = st.search_remap.previous.as_mut() {
            prev.listing = st.listing.clone();
            prev.rest = RestSource::Promoted {
                rest,
                stamp: st.generation,
                epoch,
            };
        }
        return;
    }
    // A tag read can leave the current listing on screen after the patch invalidates live row ids.
    let keep_current = st.search_remap.previous.is_some()
        && st.search_remap.current.is_none()
        && st.search_session.as_ref().is_some_and(|session| {
            session.pending_rest_count() > 0 && session.standing.as_ref().is_some_and(|(_, query, _)| {
                !super::searchtags::Tags::terms(query).tags.is_empty()
            })
        });
    if keep_current && let (Some(epoch), Some(previous), Some(session)) =
        (session_epoch(st), &mut st.search_remap.previous, &mut st.search_session)
    {
        // Write out the older remap source before reusing its frozen row table.
        previous.extend(session, usize::MAX);
        if let Some(rest) = session.freeze_rest() {
            st.search_remap.current = Some(Current { stamp: st.generation, epoch, rest: Some(rest) });
        } else {
            super::run::extend_search_listing(st, usize::MAX);
        }
    } else if st.search_remap.previous.is_none() {
        let epoch = session_epoch(st);
        let rest = st.search_session.as_mut().and_then(Session::freeze_rest);
        if rest.is_none() {
            super::run::extend_search_listing(st, usize::MAX);
        }
        st.search_remap.previous = Some(Snapshot {
            stamp: st.generation,
            listing: st.listing.clone(),
            rest: RestSource::Owned { rest, epoch },
        });
    }
}

// A metadata refresh bumps the stamp without changing row order or taking pending_rest from the live session.
pub(crate) fn freeze_refresh(st: &mut State) {
    if st.held == Held::Walk && st.search_remap.r#gen > 0 && st.search_remap.previous.is_none() {
        st.search_remap.previous = Some(Snapshot {
            stamp: st.generation,
            listing: st.listing.clone(),
            rest: RestSource::Live,
        });
    }
}

// Restores a speculative snapshot only when both the shown generation and index epoch still match the freeze.
pub(crate) fn unfreeze_if_current(st: &mut State) {
    let current_epoch = session_epoch(st);
    if let Some(current) = &mut st.search_remap.current {
        if current.stamp == st.generation && Some(current.epoch) == current_epoch
            && let Some(session) = st.search_session.as_mut()
        {
            if session.pending_rest.is_none() {
                session.pending_rest = current.rest.take();
            }
            release_current(st);
        }
        return;
    }
    let restore = st.search_remap.previous.as_ref().and_then(|prev| match &prev.rest {
        RestSource::Owned { epoch, .. }
            if prev.stamp == st.generation && epoch.is_some() && *epoch == current_epoch =>
        {
            Some(true)
        }
        RestSource::Promoted { stamp, epoch, .. }
            if *stamp == st.generation && epoch.is_some() && *epoch == current_epoch =>
        {
            Some(false)
        }
        _ => None,
    });
    match restore {
        Some(true) => {
            if let Some(Snapshot {
                rest: RestSource::Owned { rest, .. },
                ..
            }) = st.search_remap.previous.take()
                && let Some(session) = st.search_session.as_mut()
            {
                if session.pending_rest.is_none() {
                    session.pending_rest = rest;
                }
                session.release_frozen();
            }
        }
        Some(false) => {
            if let Some(prev) = st.search_remap.previous.as_mut()
                && let RestSource::Promoted { rest, .. } =
                    std::mem::replace(&mut prev.rest, RestSource::Live)
                && let Some(session) = st.search_session.as_mut()
            {
                if session.pending_rest.is_none() {
                    session.pending_rest = rest;
                }
                session.release_frozen();
            }
        }
        None => {}
    }
}

fn release_current(st: &mut State) {
    if st.search_remap.current.take().is_some()
        && let Some(session) = st.search_session.as_mut()
    {
        session.release_frozen();
    }
}

fn release(st: &mut State) {
    if st.search_remap.previous.take().is_some() && st.search_remap.current.is_none()
        && let Some(session) = st.search_session.as_mut()
    {
        session.release_frozen();
    }
}

pub(crate) fn landing(st: &mut State, r#gen: usize, scope: &std::path::Path) {
    if st.search_remap.r#gen != r#gen || st.search_remap.scope != scope {
        release_current(st);
        release(st);
    }
    st.search_remap.r#gen = r#gen;
    st.search_remap.scope = scope.to_owned();
}

pub(crate) fn record_shown(
    st: &mut State,
    stamp: u64,
    total: usize,
    walking: bool,
    cancelled: bool,
    partial: Option<&'static str>,
) {
    release_current(st);
    st.search_remap.shown = Shown { stamp, total, walking, cancelled, partial };
}

// Releases a speculative freeze when a watch delta is suppressed, keeping any older pending remap intact.
pub(crate) fn finish_suppressed(st: &mut State) {
    release_current(st);
    if st
        .search_remap
        .previous
        .as_ref()
        .is_some_and(|prev| prev.stamp == st.generation)
    {
        release(st);
        return;
    }
    if let Some(prev) = st.search_remap.previous.as_mut()
        && let RestSource::Promoted { rest, epoch, .. } = &mut prev.rest
    {
        prev.rest = RestSource::Owned {
            rest: rest.take(),
            epoch: *epoch,
        };
    }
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
        let live_source = matches!(
            st.search_remap.previous.as_ref().map(|prev| &prev.rest),
            Some(RestSource::Live)
        );
        // A snapshot of the listing still shown is about to be released, so its rows are written out first.
        if !live_source && st.search_remap.unsent(st.generation) > 0 {
            super::run::extend_search_listing(st, usize::MAX);
        }
        let end = rows.iter().copied().chain(std::iter::once(cursor)).max();
        let end = end.map_or(0, |row| row.saturating_add(1));
        if live_source {
            super::run::extend_search_listing(st, end);
        } else if let (Some(session), Some(previous)) = (&mut st.search_session, &mut st.search_remap.previous) {
            previous.extend(session, end);
        }
        let named = |row: usize| {
            let source = if live_source {
                &st.listing
            } else {
                &st.search_remap.previous.as_ref()?.listing
            };
            (row < source.len()).then(|| source.path(&st.base, row).exact_text().into_owned())
        };
        // The cursor's path goes last, after every marked row's.
        let mut paths: Vec<String> = rows.iter().filter_map(|&row| named(row)).collect();
        let marked = paths.len();
        paths.extend(named(cursor));
        // The client now holds the current listing, and the next index change snapshots that before mutating.
        if live_source {
            st.search_remap.previous = None;
        } else {
            release(st);
        }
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
