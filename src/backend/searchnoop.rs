// Suppresses wire re-emission when a structural watch delta leaves the standing search answer unchanged.
use super::super::searchwatch::{LostTouch, RowTouch};
use super::WindowChange;
use crate::backend::answersizes;
use crate::backend::listing::Listing;
use crate::backend::searchindex::GioRow;
use crate::backend::searchmatch::{FullScratch, Matcher};
use crate::backend::searchremap;
use crate::backend::searchreq::{self, Answer, SearchRow};
use crate::backend::searchtags::Tags;
use crate::backend::state::{Held, State, Tables};
use crate::backend::thumbs::Pool;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

// Keep only whether a changed row can match. Scratch is reused for each path.
pub(crate) struct PatchImpact<'a> {
    matcher: Option<(Matcher, FullScratch)>,
    child: Vec<u8>,
    pub matched: bool,
    touched: Option<(&'a BTreeSet<PathBuf>, bool)>,
    pub recheck: Vec<Vec<u8>>,
}

impl<'a> PatchImpact<'a> {
    pub(crate) fn new(query: Option<&str>) -> Self {
        let matcher = query.filter(|query| !query.is_empty()).and_then(|query| {
            let terms = Tags::terms(query);
            (!terms.text.is_empty()).then(|| {
                let matcher = Matcher::new(&terms.text);
                let scratch = FullScratch::new(&matcher);
                (matcher, scratch)
            })
        });
        Self { matcher, child: Vec::new(), matched: false, touched: None, recheck: Vec::new() }
    }

    pub(super) fn track_tags(&mut self, touched: &'a BTreeSet<PathBuf>, all: bool) {
        self.touched = Some((touched, all));
    }

    pub(crate) fn recheck_child(&mut self, rel: &Path, name: &[u8]) {
        let Some((touched, all)) = self.touched else { return };
        self.child_path(rel, name);
        if all || touched.contains(Path::new(std::ffi::OsStr::from_bytes(&self.child))) {
            self.recheck.push(std::mem::take(&mut self.child));
        }
    }

    pub(crate) fn push_bytes(&mut self, bytes: &[u8]) {
        if !self.matched && !bytes.is_empty() {
            self.matched = Self::matches(self.matcher.as_mut(), bytes);
        }
    }

    pub(crate) fn push_child(&mut self, rel: &Path, name: &[u8]) {
        if self.matched {
            return;
        }
        self.child_path(rel, name);
        self.matched = Self::matches(self.matcher.as_mut(), &self.child);
    }

    fn child_path(&mut self, rel: &Path, name: &[u8]) {
        self.child.clear();
        let dir = rel.as_os_str().as_bytes();
        if !dir.is_empty() {
            self.child.extend_from_slice(dir);
            self.child.push(b'/');
        }
        self.child.extend_from_slice(name);
    }

    fn matches(matcher: Option<&mut (Matcher, FullScratch)>, path: &[u8]) -> bool {
        matcher.is_none_or(|(matcher, scratch)| {
            if matcher.tokens.active() {
                matcher.tokens.matches_path(path)
            } else {
                scratch.score(matcher, path).is_some()
            }
        })
    }
}

#[derive(Default)]
pub(crate) struct Shown {
    pub(crate) stamp: u64,
    pub(crate) total: usize,
    pub(crate) walking: bool,
    pub(crate) cancelled: bool,
    pub(crate) partial: Option<&'static str>,
}

#[derive(Default)]
pub(crate) struct StructuralDelta {
    pub touched: BTreeSet<PathBuf>,
    pub(in crate::backend) row_touches: BTreeMap<PathBuf, RowTouch>,
    pub touched_all: bool,
    pub(in crate::backend) lost_touch: Option<LostTouch>,
    pub hits_query: bool,
    pub force_emit: bool,
}

impl StructuralDelta {
    pub(crate) fn forced() -> Self {
        Self {
            hits_query: true,
            force_emit: true,
            ..Self::default()
        }
    }
}

pub(crate) fn publish_answer(
    out: &mut impl std::io::Write, st: &mut State, tb: &Tables, pool: &Pool, answer: &Answer,
) {
    if let Some(delta) = &answer.watch_delta {
        publish_delta_answer(out, st, tb, pool, answer, delta);
    } else {
        searchreq::emit_session_answer(out, st, tb, pool, answer);
    }
}

pub(super) fn publish_delta_answer(
    out: &mut impl Write,
    st: &mut State,
    tb: &Tables,
    pool: &Pool,
    answer: &Answer,
    delta: &StructuralDelta,
) {
    if try_suppress_delta(st, answer, delta) {
        searchremap::finish_suppressed(st);
        if std::mem::replace(&mut st.search_remap.shown.partial, answer.partial) != answer.partial {
            let reason = answer.partial.unwrap_or_default();
            let partial = !reason.is_empty();
            crate::backend::run::say(out, &format!(
                r#"{{"t":"searchcoverage","gen":{},"partial":{partial},"partial_reason":"{reason}"}}"#,
                answer.r#gen,
            ));
        }
        return;
    }
    searchreq::emit_session_answer(out, st, tb, pool, answer);
}

pub(super) fn try_suppress_delta(
    st: &mut State,
    answer: &Answer,
    delta: &StructuralDelta,
) -> bool {
    if delta.force_emit
        || delta.hits_query
        || st.held != Held::Walk
        || st.base != answer.scope
        || !st.search_remap.matches_shown(answer, st.generation)
    {
        return false;
    }
    if answersizes::affects_displayed(&st.listing, &st.dirsizes, &delta.touched, delta.touched_all)
        || (delta.touched_all || !delta.touched.is_empty())
            && st.search_remap.window.changed(
                st, answer.count, &delta.touched, &delta.row_touches, true, delta.lost_touch.as_ref(),
            ) != WindowChange::Unchanged
    {
        return false;
    }
    let Some(session) = st.search_session.as_mut() else {
        return false;
    };
    let Some((_, ref query, _)) = session.standing else {
        return false;
    };
    if query.is_empty() || session.tags.rewrite_pending(query) {
        return false;
    }
    let adopted = st.listing.len();
    let head = answer.rows.len();
    if adopted < head
        || adopted > answer.total
        || head + session.pending_rest_count() != answer.total
        || !listing_matches_slice(&st.listing, 0, &answer.rows, &answer.gio_rows)
    {
        return false;
    }
    // Impact proved the match set and order unchanged; defer skipping any adopted tail rows until scrolled past.
    session.skip_rest_prefix(adopted - head)
}

fn listing_matches_slice(
    listing: &Listing,
    offset: usize,
    rows: &[SearchRow],
    gio_rows: &[GioRow],
) -> bool {
    if offset + rows.len() > listing.len() {
        return false;
    }
    let mut gio_iter = gio_rows.iter().peekable();
    for (idx, (name, is_dir, rule_hidden)) in rows.iter().enumerate() {
        let row = offset + idx;
        let span = listing.spans[row];
        if listing.name(row) != name.as_str()
            || span.is_dir != *is_dir
            || span.rule_hidden() != *rule_hidden
        {
            return false;
        }
        let gio = gio_iter.next_if(|(at, _, _, _)| *at == idx);
        let expected_symlink = gio.is_some_and(|(_, _, link, _)| *link);
        if span.is_symlink() != expected_symlink {
            return false;
        }
        match (gio, listing.gio_for(row)) {
            (Some((_, stat, is_symlink, target)), Some(meta)) => {
                if meta.mode != stat.mode || meta.size != stat.size || meta.mtime != stat.mtime {
                    return false;
                }
                let expected_target = if *is_symlink { target.as_str() } else { "" };
                if listing.gio_target(meta.name_off) != expected_target {
                    return false;
                }
            }
            (None, None) => {}
            _ => return false,
        }
    }
    gio_iter.peek().is_none()
}
