// Suppresses wire re-emission when a structural watch delta leaves the standing search answer unchanged.
use crate::backend::answersizes;
use crate::backend::listing::Listing;
use crate::backend::searchindex::GioRow;
use crate::backend::searchmatch::Matcher;
use crate::backend::searchremap;
use crate::backend::searchreq::{self, Answer, SearchRow};
use crate::backend::searchtags::Tags;
use crate::backend::state::{Held, State, Tables};
use crate::backend::thumbs::Pool;
use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

const MAX_TRACKED_PATHS: usize = 64;
// Maximum adopted tail rows past the first window to verify and skip in pending_rest on a no-op delta.
const MAX_ALIGN_REST: usize = 4096;

#[derive(Default)]
pub(crate) struct PatchImpact {
    pub broad: bool,
    pub paths: Vec<Vec<u8>>,
}

impl PatchImpact {
    pub(crate) fn mark_broad(&mut self) {
        self.broad = true;
        self.paths.clear();
    }

    pub(crate) fn push(&mut self, path: Vec<u8>) {
        if self.broad {
            return;
        }
        if self.paths.len() >= MAX_TRACKED_PATHS || self.paths.try_reserve(1).is_err() {
            self.mark_broad();
        } else {
            self.paths.push(path);
        }
    }

    pub(crate) fn push_child(&mut self, rel: &Path, name: &[u8]) {
        if self.broad {
            return;
        }
        if self.paths.len() >= MAX_TRACKED_PATHS {
            self.mark_broad();
            return;
        }
        let dir = rel.as_os_str().as_bytes();
        let len = dir.len() + usize::from(!dir.is_empty()) + name.len();
        let mut path = Vec::new();
        if path.try_reserve_exact(len).is_err() {
            self.mark_broad();
            return;
        }
        if !dir.is_empty() {
            path.extend_from_slice(dir);
            path.push(b'/');
        }
        path.extend_from_slice(name);
        self.push(path);
    }

    pub(crate) fn merge(&mut self, other: PatchImpact) {
        if self.broad || other.broad {
            self.mark_broad();
            return;
        }
        for path in other.paths {
            self.push(path);
            if self.broad {
                break;
            }
        }
    }

    pub(crate) fn clear(&mut self) {
        self.broad = false;
        self.paths.clear();
    }

    pub(crate) fn hits_query(&self, query: &str) -> bool {
        if self.broad {
            return true;
        }
        if self.paths.is_empty() {
            return false;
        }
        let terms = Tags::terms(query);
        if terms.text.is_empty() {
            return true;
        }
        let matcher = Matcher::new(&terms.text);
        if matcher.tokens.active() {
            return self
                .paths
                .iter()
                .any(|path| matcher.tokens.matches_path(path));
        }
        self.paths.iter().any(|path| matcher.full(path).is_some())
    }

    fn touches_displayed(&self, st: &State, count: usize) -> bool {
        if self.paths.is_empty() {
            return false;
        }
        let mut touched = BTreeSet::new();
        for raw in &self.paths {
            let rel = Path::new(OsStr::from_bytes(raw));
            touched.insert(rel.to_path_buf());
            if let Some(parent) = rel.parent().filter(|p| !p.as_os_str().is_empty()) {
                touched.insert(parent.to_path_buf());
            }
        }
        super::displayed_row_touched(st, count, &touched, false)
            || answersizes::affects_displayed(&st.listing, &st.dirsizes, &touched, false)
    }
}

pub(crate) struct StructuralDelta {
    pub touched: BTreeSet<PathBuf>,
    pub touched_all: bool,
    pub impact: PatchImpact,
    pub force_emit: bool,
}

impl StructuralDelta {
    pub(crate) fn forced() -> Self {
        let mut impact = PatchImpact::default();
        impact.mark_broad();
        Self {
            touched: BTreeSet::new(),
            touched_all: false,
            impact,
            force_emit: true,
        }
    }
}

pub(crate) fn publish_delta_answer(
    out: &mut impl Write,
    st: &mut State,
    tb: &Tables,
    pool: &Pool,
    answer: &Answer,
    delta: &StructuralDelta,
) {
    let mut extra_adopted = None;
    if try_suppress_delta(st, answer, delta, &mut extra_adopted) {
        searchremap::finish_suppressed(st);
        return;
    }
    searchreq::emit_session_answer(out, st, tb, pool, answer);
    if let Some((rows, gio_rows)) = extra_adopted {
        st.listing.push_search_rows(&rows, &gio_rows);
    }
}

fn try_suppress_delta(
    st: &mut State,
    answer: &Answer,
    delta: &StructuralDelta,
    extra_adopted: &mut Option<(Vec<SearchRow>, Vec<GioRow>)>,
) -> bool {
    if delta.force_emit
        || st.held != Held::Walk
        || st.base != answer.scope
        || !st.search_remap.matches_shown(answer, st.generation)
    {
        return false;
    }
    if super::displayed_row_touched(st, answer.count, &delta.touched, delta.touched_all)
        || answersizes::affects_displayed(
            &st.listing,
            &st.dirsizes,
            &delta.touched,
            delta.touched_all,
        )
        || delta.impact.touches_displayed(st, answer.count)
    {
        return false;
    }
    let Some(session) = st.search_session.as_mut() else {
        return false;
    };
    let Some((_, ref query, _)) = session.standing else {
        return false;
    };
    if query.is_empty()
        || session.tags.rewrite_due(query)
        || delta.impact.hits_query(query)
    {
        return false;
    }
    let adopted = st.listing.len();
    let head = answer.rows.len();
    if adopted < head || adopted > answer.total {
        return false;
    }
    if !listing_matches_slice(&st.listing, 0, &answer.rows, &answer.gio_rows) {
        return false;
    }
    if adopted == head {
        return adopted + session.pending_rest_count() == answer.total;
    }
    if adopted == answer.total {
        session.pending_rest = None;
        return true;
    }
    let need = adopted - head;
    if need > MAX_ALIGN_REST {
        return false;
    }
    let Some((rows, gio_rows)) = session.take_exact_rest(need) else {
        return false;
    };
    if rows.len() == need
        && adopted + session.pending_rest_count() == answer.total
        && listing_matches_slice(&st.listing, head, &rows, &gio_rows)
    {
        return true;
    }
    *extra_adopted = Some((rows, gio_rows));
    false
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
