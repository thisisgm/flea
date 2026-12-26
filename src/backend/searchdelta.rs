// Recursive events are reconciled into the index before the loop publishes a standing-query answer.
use super::searchsession::Session;
use super::searchwatch::Delta;
use super::state::Held;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

#[path = "searchnoop.rs"]
mod noop;
pub(crate) use noop::{publish_delta_answer, PatchImpact, StructuralDelta};

pub(crate) enum DeltaOutcome {
    None,
    Meta(Delta),
    Structural(StructuralDelta),
}

impl Session {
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
            let mut index = self.index.lock().unwrap();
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
        let before = self.index.lock().unwrap().partial;
        let delta = core.drain();
        let owed = std::mem::replace(
            &mut self.answer_debt,
            super::searchsession::AnswerDebt::Clean,
        ) == super::searchsession::AnswerDebt::Owed;
        let mut changed = delta.failed || delta.overflow || owed;
        if delta.failed {
            self.index.lock().unwrap().mark_partial("watch_failed");
        }
        if delta.overflow {
            self.index.lock().unwrap().mark_partial("watch_overflow");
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
                changed |= self.patch_watch(&rel);
            }
        }
        // A parent may have rediscovered a new tree; reset after it so replacement never duplicates descendants.
        for rel in reset {
            let mut index = self.index.lock().unwrap();
            let mut impact = PatchImpact::default();
            if index.reset_tree_impact(&self.scope, &rel, self.hidden, &self.body, Some(&core), Some(&mut impact)) {
                let added = self.tags.carry(&index);
                index.release_patch();
                drop(index);
                self.tags.read_added(added, &self.index);
                self.patch_impact.merge(impact);
                changed = true;
            }
        }
        let partial_changed = self.index.lock().unwrap().partial != before;
        changed |= partial_changed;
        if changed {
            self.answer_debt = super::searchsession::AnswerDebt::Clean;
            self.sizes.forget();
            self.clear_matches();
            self.pending_rest = None;
            return DeltaOutcome::Structural(StructuralDelta {
                touched: delta.touched,
                touched_all: delta.touched_all,
                impact: std::mem::take(&mut self.patch_impact),
                force_emit: delta.failed || delta.overflow || partial_changed,
            });
        }
        if delta.touched_all || !delta.touched.is_empty() {
            return DeltaOutcome::Meta(Delta {
                touched: delta.touched,
                touched_all: delta.touched_all,
                ..Delta::default()
            });
        }
        // A watch that failed while reconciling is reported by the next queued delta as well.
        DeltaOutcome::None
    }

    #[cfg(test)]
    pub(crate) fn watch_token(&self) -> usize {
        self.watch.as_ref().expect("local watch").core.token
    }
}

pub(super) fn displayed_row_touched(
    st: &super::state::State,
    count: usize,
    touched: &BTreeSet<PathBuf>,
    touched_all: bool,
) -> bool {
    if st.listing.len() == 0 {
        return false;
    }
    if touched_all {
        return true;
    }
    let head_end = count.min(st.listing.len());
    let hit = |row: usize| touched.contains(flea::bytename::text_path(st.listing.name(row)).as_ref());
    (0..head_end).any(hit)
        || st
            .window_meta
            .keys()
            .copied()
            .any(|row| row < st.listing.len() && hit(row))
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
    if session.answer_debt == super::searchsession::AnswerDebt::Owed {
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
    let Some((r#gen, ref query, count)) = session.standing else {
        return;
    };
    if query.is_empty() || st.held != Held::Walk || st.base != session.scope {
        return;
    }
    let row_hit = displayed_row_touched(st, count, &delta.touched, delta.touched_all);
    let size_hit = super::answersizes::affects_displayed(
        &st.listing,
        &st.dirsizes,
        &delta.touched,
        delta.touched_all,
    );
    if !row_hit && !size_hit {
        return;
    }
    super::searchremap::unfreeze_if_current(st);
    super::searchremap::freeze_refresh(st);
    let touched = (!delta.touched_all && !size_hit).then_some(&delta.touched);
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
    let mut structural = None;
    let answer = st.search_session.as_mut().and_then(|session| {
        match session.apply_watch_token_outcome(token) {
            DeltaOutcome::Structural(delta) => {
                structural = Some(delta);
                let answer = session.re_answer_now();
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
        if let Some(delta) = structural {
            publish_delta_answer(out, st, tb, pool, &answer, &delta);
        } else {
            super::searchreq::emit_session_answer(out, st, tb, pool, &answer);
        }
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
