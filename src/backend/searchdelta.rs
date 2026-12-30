// Recursive events are reconciled into the index before the loop publishes a standing-query answer.
use super::searchsession::{AnswerDebt, Session};
use super::searchwatch::{Delta, RowTouch};
use super::state::Held;
use std::collections::{BTreeMap, BTreeSet};
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;
use std::sync::Arc;

#[path = "searchnoop.rs"]
mod noop;
#[path = "searchwatchmeta.rs"]
mod watch_meta;
pub(super) use watch_meta::ShownWindow;
pub(crate) use noop::{publish_answer, PatchImpact, Shown, StructuralDelta};
#[cfg(test)]
use noop::publish_delta_answer;

pub(crate) enum DeltaOutcome {
    None,
    Meta(Delta),
    Structural(StructuralDelta),
}

impl Session {
    // Own tag writes: an open tag pass re-reads exactly these files' names, then the standing tagged query is re-run once; no pass reads nothing.
    pub(crate) fn note_tags_written(&mut self, written: &[PathBuf]) {
        let rels: Vec<Vec<u8>> =
            written.iter().filter_map(|path| path.strip_prefix(&self.scope).ok()).map(|rel| rel.as_os_str().as_bytes().to_vec()).collect();
        if !rels.is_empty() {
            self.tags.refresh(rels, &self.index);
        }
    }

    #[cfg(test)]
    pub(crate) fn apply_watch_token(&mut self, token: usize) -> bool {
        matches!(self.apply_watch_token_outcome(token), DeltaOutcome::Structural(_))
    }

    pub(crate) fn apply_watch_token_outcome(&mut self, token: usize) -> DeltaOutcome {
        if !self.watch.as_ref().is_some_and(|watch| watch.core.token == token) {
            return DeltaOutcome::None;
        }
        self.apply_watch_delta_outcome()
    }

    pub(crate) fn apply_watch_deltas(&mut self) -> bool {
        match self.apply_watch_delta_outcome() {
            DeltaOutcome::Structural(_) => true,
            DeltaOutcome::Meta(delta) => {
                if delta.touched_all {
                    self.sizes.forget();
                } else {
                    self.sizes.forget_ancestors(&self.scope, &delta.touched);
                }
                false
            }
            DeltaOutcome::None => false,
        }
    }

    pub(crate) fn apply_watch_delta_outcome(&mut self) -> DeltaOutcome {
        let Some(core) = self.watch.as_ref().map(|watch| Arc::clone(&watch.core)) else {
            return DeltaOutcome::None;
        };
        let _ = core.read_burst();
        if core.unmounted() {
            self.unmounted = true;
            self.pending_patches.clear();
            let mut index = self.index.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            index.mark_partial("watch_failed");
            self.probes.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            drop(index);
            self.tags.stop();
            self.watch.take();
            drop(self.handle.take());
            self.announced = true;
            if self.standing.as_ref().is_some_and(|(_, query, _)| query.is_empty()) {
                self.standing_while_walking = true;
            }
            self.sizes.forget();
            self.clear_matches();
            self.pending_rest = None;
            return DeltaOutcome::Structural(StructuralDelta::forced());
        }
        if self.walking() {
            return DeltaOutcome::None;
        }
        self.sync_refreshed_body();
        let before = self.index.lock().unwrap_or_else(std::sync::PoisonError::into_inner).partial_epoch;
        let delta = core.drain();
        let owed = std::mem::take(&mut self.answer_debt);
        let mut changed = delta.failed || delta.overflow || owed != AnswerDebt::Clean;
        if delta.failed {
            self.index.lock().unwrap_or_else(std::sync::PoisonError::into_inner).mark_partial("watch_failed");
        }
        if delta.overflow {
            self.index.lock().unwrap_or_else(std::sync::PoisonError::into_inner).mark_partial("watch_overflow");
        }
        let mut impact = PatchImpact::new(self.standing.as_ref().map(|(_, query, _)| query.as_str()));
        if self.tags.has_pass() && (delta.touched_all || !delta.touched.is_empty()) {
            impact.track_tags(&delta.touched, delta.touched_all);
        }
        let mut reset = Vec::new();
        for rel in delta.resets {
            if reset.iter().any(|parent: &PathBuf| rel.starts_with(parent)) {
                continue;
            }
            core.forget(&rel);
            reset.push(rel);
        }
        for rel in delta.dirs {
            if !reset.iter().any(|parent| rel.starts_with(parent)) {
                changed |= self.patch_watch(&rel, &mut impact);
            }
        }
        // A parent may have rediscovered a new tree; reset after it so replacement never duplicates descendants.
        for rel in reset {
            let mut index = self.index.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if index.reset_tree_impact(&self.scope, &rel, self.hidden, &self.body, Some(&core), Some(&mut impact)) {
                let added = self.tags.carry(&index);
                index.release_patch();
                drop(index);
                self.tags.read_added(added, &self.index, self.standing.as_ref().map(|(_, query, _)| query.as_str()));
                changed = true;
            }
        }
        let relevant_recheck = self.tags.read_added(
            std::mem::take(&mut impact.recheck), &self.index,
            self.standing.as_ref().map(|(_, query, _)| query.as_str()),
        );
        let partial_changed = self.index.lock().unwrap_or_else(std::sync::PoisonError::into_inner).partial_epoch != before;
        changed |= partial_changed || relevant_recheck;
        let hits_query = matches!(owed, AnswerDebt::Owed(true)) || impact.matched || relevant_recheck;
        drop(impact);
        if changed {
            self.answer_debt = AnswerDebt::Clean;
            self.sizes.forget();
            self.clear_matches();
            self.pending_rest = None;
            return DeltaOutcome::Structural(StructuralDelta {
                touched: delta.touched,
                row_touches: delta.row_touches,
                touched_all: delta.touched_all,
                hits_query,
                force_emit: partial_changed && (!delta.overflow || delta.failed),
            });
        }
        if delta.touched_all || !delta.touched.is_empty() {
            return DeltaOutcome::Meta(Delta {
                touched: delta.touched,
                row_touches: delta.row_touches,
                touched_all: delta.touched_all,
                ..Delta::default()
            });
        }
        // A watch that failed while reconciling is reported by the next queued delta as well.
        DeltaOutcome::None
    }

    pub(crate) fn answer_watch_delta(&mut self, mut delta: StructuralDelta) -> Option<super::searchreq::Answer> {
        let (_, query, _) = self.standing.as_ref()?;
        if let Some(previous) = self.pending_delta.take() {
            delta.force_emit |= previous.force_emit;
            delta.merge_touches(previous.touched, previous.row_touches, previous.touched_all);
        }
        if query.is_empty() { return None; }
        if self.tags.added_pending(query) {
            self.pending_delta = Some(delta);
            return None;
        }
        use super::searchtags::Rewrite;
        let rewrite = self.tags.take_rewrite(query);
        delta.force_emit |= rewrite == Rewrite::Refreshed;
        let mut answer = self.re_answer_now()?;
        // Tag names can change before the worker finishes its queue and reports a rewrite.
        delta.hits_query = !self.index.lock().unwrap_or_else(std::sync::PoisonError::into_inner).visible.unchanged;
        self.standing_while_walking = answer.walking;
        answer.watch_delta = Some(delta);
        Some(answer)
    }

    #[cfg(test)]
    pub(crate) fn watch_token(&self) -> usize {
        self.watch.as_ref().expect("local watch").core.token
    }
}

impl StructuralDelta {
    fn merge_touches(&mut self, paths: BTreeSet<PathBuf>, mut row_touches: BTreeMap<PathBuf, RowTouch>, all: bool) {
        let mut delta = Delta {
            touched: std::mem::take(&mut self.touched),
            row_touches: std::mem::take(&mut self.row_touches),
            touched_all: self.touched_all || all,
            ..Delta::default()
        };
        for path in paths {
            if let Some(kind) = row_touches.remove(&path) {
                delta.record_row_touch(path, kind);
            } else {
                delta.record_touched(path);
            }
        }
        self.touched_all = delta.touched_all;
        if !delta.touched_all {
            self.touched = delta.touched;
            self.row_touches = delta.row_touches;
        }
    }
}

pub(super) fn displayed_touch_changed(
    st: &super::state::State,
    count: usize,
    touched: &BTreeSet<PathBuf>,
    row_touches: &BTreeMap<PathBuf, RowTouch>,
) -> bool {
    let head_end = count.min(st.listing.len());
    if touched.is_empty() {
        return false;
    }
    let mut mounts = None;
    // A trailing CLOSE_WRITE or MOVED_TO can describe a row the preceding answer already read.
    let mut hit = |row: usize| {
        let rel = flea::bytename::text_path(st.listing.name(row));
        touched.contains(rel.as_ref())
            && st.search_remap.window.touched_row_changed(
                st, row, &rel, row_touches.get(rel.as_ref()).copied(), &mut mounts,
            )
    };
    (0..head_end).any(&mut hit)
        || st
            .window_meta
            .keys()
            .copied()
            .any(|row| row >= head_end && row < st.listing.len() && hit(row))
}

// Handles metadata-only or empty deltas inline so off-screen writes never freeze, hop threads, or re-rank.
pub(crate) fn try_meta_delta(
    out: &mut impl std::io::Write,
    st: &mut super::state::State,
    tb: &super::state::Tables,
    pool: &super::thumbs::Pool,
    token: usize,
) -> bool {
    let Some(session) = st.search_session.as_ref() else {
        return true;
    };
    let Some(core) = session
        .watch
        .as_ref()
        .filter(|watch| watch.core.token == token)
        .map(|watch| Arc::clone(&watch.core))
    else {
        return true;
    };
    if session.walking() {
        let _ = core.read_burst();
        return !core.unmounted();
    }
    if session.answer_debt != AnswerDebt::Clean {
        return false;
    }
    let Some(delta) = core.drain_if_meta_only() else {
        return false;
    };
    apply_meta_delta(out, st, tb, pool, delta);
    true
}

pub(crate) fn apply_meta_delta(
    out: &mut impl std::io::Write,
    st: &mut super::state::State,
    tb: &super::state::Tables,
    pool: &super::thumbs::Pool,
    delta: Delta,
) {
    if delta.touched.is_empty() && !delta.touched_all {
        return;
    }
    let Some(session) = st.search_session.as_mut() else {
        return;
    };
    if delta.touched_all {
        session.sizes.forget();
    } else {
        session.sizes.forget_ancestors(&session.scope, &delta.touched);
    }
    if let Some(pending) = &mut session.pending_delta {
        pending.merge_touches(delta.touched, delta.row_touches, delta.touched_all);
        return;
    }
    let Some((r#gen, ref query, count)) = session.standing else {
        return;
    };
    if query.is_empty() || st.held != Held::Walk || st.base != session.scope {
        return;
    }
    let row_hit = displayed_touch_changed(st, count, &delta.touched, &delta.row_touches);
    let size_hit = super::answersizes::affects_displayed(
        &st.listing,
        &st.dirsizes,
        &delta.touched,
        delta.touched_all,
    );
    let indirect = !row_hit && !size_hit
        && st.search_remap.window.changed(st, delta.touched_all);
    if !row_hit && !size_hit && !indirect {
        return;
    }
    super::searchremap::unfreeze_if_current(st);
    super::searchremap::freeze_refresh(st);
    let touched = (!delta.touched_all && !size_hit && !indirect).then_some(&delta.touched);
    super::searchreq::emit_session_refresh(out, st, tb, pool, r#gen, count, touched);
}

pub(crate) fn on_delta(
    out: &mut impl std::io::Write,
    st: &mut super::state::State,
    tb: &super::state::Tables,
    pool: &super::thumbs::Pool,
    token: usize,
) {
    if try_meta_delta(out, st, tb, pool, token) {
        return;
    }
    let before_epoch = super::searchremap::session_epoch(st);
    super::searchremap::freeze(st);
    let mut empty = None;
    let mut meta = None;
    let answer = st.search_session.as_mut().and_then(|session| {
        match session.apply_watch_token_outcome(token) {
            DeltaOutcome::Structural(delta) => {
                let answer = session.answer_watch_delta(delta);
                if answer.is_none() {
                    empty = session.landing_empty().map(|(r#gen, n, scanned, ms)| {
                        (r#gen, n, scanned, ms, session.partial_reason())
                    });
                }
                answer
            }
            DeltaOutcome::Meta(delta) => {
                meta = Some(delta);
                None
            }
            DeltaOutcome::None => None,
        }
    });
    if let Some(answer) = answer {
        publish_answer(out, st, tb, pool, &answer);
    } else {
        if before_epoch.is_some() && super::searchremap::session_epoch(st) == before_epoch {
            super::searchremap::unfreeze_if_current(st);
        }
        if let Some(delta) = meta {
            apply_meta_delta(out, st, tb, pool, delta);
        }
    }
    if let Some((r#gen, n, scanned, ms, reason)) = empty {
        writeln!(
            out,
            "{}",
            super::searchreq::searched_status_line(n, scanned, ms, r#gen, false, reason)
        )
        .ok();
        out.flush().ok();
    }
}

#[cfg(test)]
#[path = "searchdelta_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "searchopendir_tests.rs"]
mod opendir_tests;

#[cfg(test)]
#[path = "searchdelta_r2_tests.rs"]
mod r2_tests;

#[cfg(test)]
#[path = "searchdelta_r3_tests.rs"]
mod r3_tests;

#[cfg(test)]
#[path = "searchdelta_noop_tests.rs"]
mod noop_tests;

#[cfg(test)]
#[path = "searchdelta_noop_r2_tests.rs"]
mod noop_r2_tests;
