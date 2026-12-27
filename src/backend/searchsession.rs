// One live search session: the scope's snapshot index plus the standing query and its generation.
use crate::backend::searchindex::{self, select_head, Index};
use crate::backend::searchmatch::Matcher;
use crate::backend::searchreq::Answer;
use crate::backend::searchwalk::WalkProbes;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

// The first window when a query names none, the list's own first-window default.
pub(crate) const FIRST_WINDOW_DEFAULT: usize = 350;
// Update batches while the walk grows go out at most this often, so a fast walk cannot flood the client.
pub(crate) const BATCH_MS: u64 = 100;

// Test-only counters, so release pays nothing for the gate.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct Counters {
    pub walks_started: usize,
    pub rankings: usize,
    pub rows_scored: usize,
    pub rank_compares: usize,
    pub phases: timing::Phases,
}

// Keep scores before tags, priors, and window selection, all of which depend on the combined hit set.
#[cfg_attr(test, derive(Clone, Debug, PartialEq, Eq))]
pub(super) struct WalkScores {
    epoch: u64,
    typos: bool,
    hits: Vec<(i32, u32)>,
}

#[path = "searchclose_trim.rs"]
mod close_trim;
pub(super) use close_trim::CloseTrim;

// Tracks an index mutation taken without publishing a search answer yet (e.g. open-folder watch).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum AnswerDebt {
    #[default]
    Clean,
    Owed(bool),
}

pub(crate) struct Session {
    pub scope: PathBuf,
    pub folder: PathBuf,
    pub hidden: bool,
    pub dev: u64,
    pub writable: bool,
    // The mount table at open, updated once if opening an automount changes it.
    pub(crate) body: String,
    pub(crate) walk_done: Arc<AtomicBool>,
    pub(crate) opened_at: Instant,
    pub(crate) walk_dirs: usize,
    pub(crate) walk_ms: f64,
    pub(crate) probes: Arc<WalkProbes>,
    pub(crate) handle: Option<std::thread::JoinHandle<usize>>,
    pub(crate) watch: Option<crate::backend::searchwatch::Watch>,
    // Unmount freezes this scope until reopen; explicit user cancellation still permits patches.
    pub(crate) unmounted: bool,
    pub(crate) last_query: String,
    pub(crate) matched_index_len: usize,
    pub(crate) scored_len: usize,
    pub(super) walk_scores: Option<WalkScores>,
    pub(crate) cancel_pending: bool,
    pub(crate) last_matches: Vec<u32>,
    // False when last_matches left out typo rows no answer could show, so a narrowed answer that needs typos rescores the index.
    pub(crate) last_typos: bool,
    pub(super) history: answer::History,
    pub(crate) score_scratch: searchindex::QueryScratch,
    // Matches past the head, ranked on scroll; a patch drops them because it moves row ids.
    pub(crate) pending_rest: Option<Rest>,
    // Directories patched while the walk ran, applied at its landing; see src/backend/searchpatch.rs.
    pub(crate) pending_patches: std::collections::BTreeSet<PathBuf>,
    // Set when a patch mutates the index before a standing query answer reflects it.
    pub(crate) answer_debt: AnswerDebt,
    pub(crate) pending_delta: Option<super::searchdelta::StructuralDelta>,
    pub(crate) folder_n: usize,
    pub(super) folder_listing: Option<super::listwork::folder::Folder>,
    pub last_answered_gen: usize,
    pub(crate) standing: Option<(usize, String, usize)>,
    pub(crate) standing_while_walking: bool,
    // A query asked while the walk runs, waiting for it to land; see src/backend/searchhold.rs.
    pub(crate) held: Option<crate::backend::searchhold::Held>,
    // The cap of the walk's one hold window, stamped by the first query held; see src/backend/searchhold.rs.
    pub(crate) hold_until: Option<Instant>,
    pub(crate) announced: bool,
    pub(crate) last_batch: Instant,
    // Folder sizes this session's answers carry inline; see src/backend/answersizes.rs.
    pub(crate) sizes: crate::backend::answersizes::AnswerSizes,
    pub(crate) row_cache: crate::backend::searchrowcache::Cache,
    // The tag terms' names, read once per row off the loop thread; see src/backend/searchtags.rs.
    pub(crate) tags: crate::backend::searchtags::Tags,
    // The desktop priors loaded when the session opened, fixed so every answer of the open ranks alike.
    pub(crate) priors: Option<&'static crate::backend::searchprior::Priors>,
    #[cfg(test)]
    pub counters: Counters,
    pub(super) close_trim_requested: Arc<AtomicBool>,
    // Release the index after the session's own buffers and tag state.
    pub(crate) index: Arc<Mutex<Index>>,
}

impl Session {
    // The one constructor: reads one mountinfo body, then walks on a background thread.
    pub(crate) fn open_async(
        scope: &str,
        folder: &str,
        hidden: bool,
        walked: crate::backend::events::Sender<crate::backend::events::Event>,
    ) -> Session {
        Self::open_async_inner(
            scope,
            folder,
            hidden,
            walked,
            Arc::new(WalkProbes::new()),
            None,
        )
    }

    // Tests arm the walk hold on these probes before opening, so the park never races the walk.
    #[cfg(test)]
    pub(crate) fn open_async_with_probes(
        scope: &str,
        folder: &str,
        hidden: bool,
        walked: crate::backend::events::Sender<crate::backend::events::Event>,
        probes: Arc<WalkProbes>,
    ) -> Session {
        Self::open_async_inner(scope, folder, hidden, walked, probes, None)
    }

    // Tests open the one constructor and join its walk, so no second setup drifts.
    #[cfg(test)]
    pub(crate) fn open_sync(scope: &str, folder: &str, hidden: bool) -> Session {
        let (walked_tx, _walked_rx) = crate::backend::events::channel();
        let mut session = Session::open_async(scope, folder, hidden, walked_tx);
        session.join_walk();
        session
    }

    // True while the walk is still running; a cancelled walk is over even before its thread has stopped.
    pub(crate) fn walking(&self) -> bool {
        !self.walk_done.load(Ordering::Relaxed) && !self.probes.cancel.load(Ordering::Relaxed)
    }

    pub(crate) fn sync_root_info(&mut self) {
        if let Some(&(dev, writable)) = self.probes.root_info.get() {
            self.dev = dev;
            self.writable = writable;
        }
    }

    pub(crate) fn sync_refreshed_body(&mut self) {
        self.sync_root_info();
        if let Some(body) = self.probes.refreshed_body.lock().unwrap().take() {
            if crate::backend::iomount::is_remote(&self.scope, &body) {
                self.sizes.disable_walks();
            }
            self.body = body;
        }
    }

    // The standing query for the landing re-run; None unless it was answered while walking.
    #[cfg(test)]
    pub(crate) fn landing(&self) -> Option<(usize, String, usize)> {
        if self.standing_while_walking {
            self.standing.clone()
        } else {
            None
        }
    }

    #[cfg(test)]
    pub(crate) fn walk_dirs(&self) -> usize {
        self.walk_dirs
    }

    #[cfg(test)]
    pub(crate) fn indexed(&self) -> usize {
        self.index.lock().unwrap().len()
    }

    pub(crate) fn partial_reason(&self) -> Option<&'static str> {
        self.index.lock().unwrap().partial
    }

    pub(crate) fn pending_rest_count(&self) -> usize {
        self.pending_rest.as_ref().map_or(0, Rest::len)
    }

    // Bytes the arena holds now; zero once close frees it, counted not sampled.
    #[cfg(test)]
    pub(crate) fn index_bytes(&self) -> usize {
        searchindex::index_bytes(&self.index.lock().unwrap())
    }

    // How many directories the walk has opened; the cancel and close tests read it frozen.
    #[cfg(test)]
    pub(crate) fn probes_opened(&self) -> usize {
        self.probes.opened.load(Ordering::Relaxed)
    }

    // Answers one query from the index with no walk; None means the generation is stale.
    pub(crate) fn query(&mut self, r#gen: usize, query: &str, count: usize) -> Option<Answer> {
        if r#gen <= self.last_answered_gen {
            return None;
        }
        self.tags.arm();
        let answer = self.answer(query, count);
        Some(self.record_answer(r#gen, query, count, answer))
    }

    pub(super) fn record_answer(
        &mut self,
        r#gen: usize,
        query: &str,
        count: usize,
        mut answer: Answer,
    ) -> Answer {
        answer.r#gen = r#gen;
        self.last_query = query.to_string();
        #[cfg(test)]
        let store_started = Instant::now();
        self.last_matches = std::mem::take(&mut answer.all);
        self.last_typos = answer.typos;
        #[cfg(test)]
        {
            self.counters.phases.last_matches = store_started.elapsed();
        }
        self.last_answered_gen = r#gen;
        self.standing = Some((r#gen, query.to_string(), count));
        self.standing_while_walking = answer.walking;
        self.last_batch = Instant::now();
        answer
    }

    // Remembers the folder count an empty query answered, so the landing line repeats it.
    pub(crate) fn note_folder_count(&mut self, n: usize) {
        self.folder_n = n;
    }

    // The landing line for an empty standing query: the standing gen, walking false, and no rows to re-run.
    pub(crate) fn landing_empty(&mut self) -> Option<(usize, usize, usize, f64)> {
        let (r#gen, query, _) = self.standing.clone()?;
        if !query.is_empty() || !self.standing_while_walking || self.walking() {
            return None;
        }
        self.standing_while_walking = false;
        Some((r#gen, self.folder_n, self.folder_n, self.walk_ms))
    }

    // Re-runs the standing query once when the walk lands, with its own gen and the walk's ms.
    pub(crate) fn re_answer_standing(&mut self) -> Option<Answer> {
        let (r#gen, query, count) = self.standing.clone()?;
        use super::searchtags::Rewrite;
        let rewrite = self.tags.take_rewrite(&query);
        let was_walking = self.standing_while_walking;
        if self.held.is_some() || query.is_empty() || !(was_walking || rewrite != Rewrite::None) {
            return None;
        }
        self.standing_while_walking = false;
        let previous = (!was_walking && rewrite == Rewrite::Added && self.last_query == query)
            .then(|| std::mem::take(&mut self.last_matches));
        let mut answer = self.answer_walked(&query, count);
        // No patch renumbered the previous matches, and only new entries had their tags read.
        if previous.is_some_and(|matches| matches == answer.all) {
            self.pending_delta = Some(Default::default());
        }
        answer.r#gen = r#gen;
        if !answer.walking {
            answer.ms = self.walk_ms;
        }
        // A tagged query whose names are still being read stands for one more re-run.
        self.standing_while_walking = answer.walking;
        self.last_query = query;
        self.last_matches = std::mem::take(&mut answer.all);
        self.last_typos = answer.typos;
        self.last_batch = Instant::now();
        Some(answer)
    }

    // Re-runs the standing query for an own-write push; None when no query stands.
    pub(crate) fn re_answer_now(&mut self) -> Option<Answer> {
        let (r#gen, query, count) = self.standing.clone()?;
        if query.is_empty() {
            return None;
        }
        let mut answer = self.answer(&query, count);
        answer.r#gen = r#gen;
        self.last_query = query;
        self.last_matches = std::mem::take(&mut answer.all);
        self.last_typos = answer.typos;
        self.last_batch = Instant::now();
        Some(answer)
    }

    // Claims a generation for the folder answer; false means the generation is stale.
    pub(crate) fn claim_gen(&mut self, r#gen: usize, query: &str, count: usize) -> bool {
        if r#gen <= self.last_answered_gen {
            return false;
        }
        self.row_cache.clear();
        self.last_answered_gen = r#gen;
        self.standing = Some((r#gen, query.to_string(), count));
        self.standing_while_walking = self.walking();
        self.last_batch = Instant::now();
        self.clear_matches();
        self.held = None;
        // A folder listing replaces the result rows, so no held rest survives it.
        self.pending_rest = None;
        self.answer_debt = AnswerDebt::Clean;
        true
    }

    pub(crate) fn clear_matches(&mut self) {
        self.last_query.clear();
        self.last_matches = Vec::new();
        self.history = Default::default();
        self.scored_len = 0;
        self.walk_scores = None;
    }

    // Patches one directory's entries when the open folder's watch reports it; false when its mount does not answer.
    pub(crate) fn patch_open_dir(&mut self, path: &Path) -> bool {
        if path == self.folder {
            self.folder_listing = None;
        }
        if self.unmounted {
            return false;
        }
        self.sync_refreshed_body();
        let Ok(rel) = path.strip_prefix(&self.scope) else {
            return false;
        };
        let probe = path.to_path_buf();
        let Ok(is_dir) = crate::backend::iomount::call(path, &self.body, "search", move || {
            probe.symlink_metadata().is_ok_and(|meta| meta.is_dir())
        }) else {
            return false;
        };
        // A reported file patches its own directory; a reported directory patches itself.
        self.patch(if is_dir {
            rel
        } else {
            rel.parent().unwrap_or(Path::new(""))
        })
    }

    // True when the last batch is old enough for an update push while the walk grows.
    pub(crate) fn batch_due(&self) -> bool {
        self.last_batch.elapsed().as_millis() >= u128::from(BATCH_MS)
    }

    #[cfg(test)]
    pub(crate) fn test_set_last_batch(&mut self, at: Instant) {
        self.last_batch = at;
    }
}

#[cfg(test)]
#[path = "searchsession_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "searchclose_tests.rs"]
mod close_tests;

#[cfg(test)]
#[path = "searchconservative_tests.rs"]
mod conservative_tests;

#[cfg(test)]
#[path = "searchcache_tests.rs"]
mod cache_tests;

#[path = "searchanswer.rs"]
mod answer;

#[path = "searchfrozen.rs"]
mod frozen;

#[path = "searchrest.rs"]
mod rest;
pub(crate) use rest::Rest;

#[cfg(test)]
#[path = "searchtiming.rs"]
pub(crate) mod timing;

#[cfg(test)]
#[path = "search510_answer_tests.rs"]
mod walk_answer_tests;
