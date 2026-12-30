use super::{fill, progress, WalkProbes};
use crate::backend::searchindex::Index;
use crate::backend::searchreq::Cancelled;
#[cfg(test)]
use crate::backend::searchsession::Counters;
use crate::backend::searchsession::{CloseTrim, Session};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

impl Session {
    pub(crate) fn open_async_inner(
        scope: &str,
        folder: &str,
        hidden: bool,
        walked: crate::backend::events::Sender<crate::backend::events::Event>,
        probes: Arc<WalkProbes>,
        filter: Option<(
            crate::backend::picker::FileFilter,
            Arc<crate::backend::mime::Db>,
        )>,
    ) -> Session {
        #[cfg(test)]
        let body = probes
            .body
            .lock()
            .unwrap()
            .take()
            .unwrap_or_else(crate::backend::mountinfo::read_body);
        #[cfg(not(test))]
        let body = crate::backend::mountinfo::read_body();
        let scope_buf = flea::bytename::exact(scope);
        let remote = crate::backend::iomount::is_remote(&scope_buf, &body);
        // Root device and writability load on the walker thread before indexing, so a silent mount never stalls the loop.
        let (dev, writable) = (0, false);
        let close_trim_requested = Arc::new(AtomicBool::new(false));
        let mut index = Index::new();
        index.picker_filter = filter;
        index.close_trim = CloseTrim {
            requested: Some(Arc::clone(&close_trim_requested)),
            #[cfg(test)]
            probes: Some(Arc::clone(&probes)),
        };
        let index = Arc::new(Mutex::new(index));
        let walk_done = Arc::new(AtomicBool::new(false));
        let thread_index = Arc::clone(&index);
        let thread_probes = Arc::clone(&probes);
        let thread_done = Arc::clone(&walk_done);
        let thread_scope = scope_buf.clone();
        let thread_body = body.clone();
        let opened_at = Instant::now();
        let watch = (!remote)
            .then(|| super::super::searchwatch::Watch::new(&scope_buf, hidden, walked.clone()));
        *probes.watch.lock().unwrap() = watch.as_ref().map(|watch| Arc::clone(&watch.core));
        let folder_patch = crate::backend::searchpatch::FolderPatch::new(walked.clone());
        let tags = crate::backend::searchtags::Tags::new(walked.clone());
        let progress = progress::Progress::start(Arc::clone(&probes), walked.clone());
        let handle = std::thread::spawn(move || {
            #[cfg(test)]
            let landing_probes = Arc::clone(&thread_probes);
            let dirs = {
                // Drop the walk's data before handing off the trim or publishing completion.
                let (index, scope, body, probes) =
                    (thread_index, thread_scope, thread_body, thread_probes);
                if !probes.cancel.load(Ordering::Relaxed) {
                    #[cfg(test)]
                    if let Some((parked, release)) = probes.root_hold.lock().unwrap().take() {
                        let _ = parked.send(());
                        let _ = release.recv();
                    }
                    let root = scope.clone();
                    let info = crate::backend::iomount::call(&scope, &body, "search", move || {
                        (
                            crate::backend::fsinfo::dev_of(&root),
                            crate::backend::ops::dir_writable(&root),
                        )
                    })
                    .unwrap_or((0, false));
                    #[cfg(test)]
                    probes
                        .root_bound_calls
                        .store(crate::backend::iomount::test_calls(), Ordering::Relaxed);
                    let _ = probes.root_info.set(info);
                }
                let dirs = fill(&index, &scope, hidden, remote, &body, &probes);
                progress.stop();
                dirs
            };
            thread_done.store(true, Ordering::Release);
            let _ = walked.send(crate::backend::events::Event::SearchWalked);
            #[cfg(test)]
            landing_probes.landing_sent.store(true, Ordering::Release);
            dirs
        });
        #[cfg(test)]
        let counters = Counters {
            walks_started: 1,
            ..Counters::default()
        };
        // A search before any listing starts the priors load; this open ranks without them.
        crate::backend::searchprior::start();
        #[cfg(test)]
        let priors = probes
            .prior_load
            .lock()
            .unwrap()
            .map_or_else(crate::backend::searchprior::loaded, |load| load.loaded());
        #[cfg(not(test))]
        let priors = crate::backend::searchprior::loaded();
        Session {
            scope: scope_buf,
            folder: flea::bytename::exact(folder),
            hidden,
            dev,
            writable,
            body,
            walk_done,
            opened_at,
            walk_dirs: 0,
            walk_ms: 0.0,
            probes,
            handle: Some(handle),
            watch,
            unmounted: false,
            last_query: String::new(),
            matched_index_len: 0,
            scored_len: 0,
            walk_scores: None,
            cancel_pending: false,
            last_matches: Vec::new(),
            last_typos: true,
            history: Default::default(),
            score_scratch: crate::backend::searchindex::QueryScratch::default(),
            pending_rest: None,
            folder_patch,
            pending_patches: Default::default(),
            answer_debt: crate::backend::searchsession::AnswerDebt::Clean,
            pending_delta: None,
            folder_n: 0,
            folder_listing: None,
            last_answered_gen: 0,
            standing: None,
            standing_while_walking: false,
            held: None,
            hold_until: None,
            announced: false,
            last_batch: Instant::now(),
            sizes: crate::backend::answersizes::AnswerSizes::new(remote),
            tags,
            row_cache: Default::default(),
            priors,
            #[cfg(test)]
            counters,
            close_trim_requested,
            index,
        }
    }

    // Joins a finished walk and stamps it landed; tests use this, the loop polls.
    #[cfg(test)]
    pub(crate) fn join_walk(&mut self) {
        if let Some(handle) = self.handle.take() {
            self.walk_dirs = handle.join().unwrap_or(0);
        }
        self.walk_done.store(true, Ordering::Relaxed);
        self.sync_refreshed_body();
        self.land_changes();
        self.announced = true;
        self.walk_ms = self.opened_at.elapsed().as_secs_f64() * 1000.0;
    }

    // One wake can carry both a tag scan and a walk landing, as well as in-progress updates.
    pub(crate) fn poll_walked(&mut self) -> bool {
        self.probes.progress_pending.swap(false, Ordering::AcqRel);
        let done = self.walk_done.load(Ordering::Acquire);
        self.sync_refreshed_body();
        let tags_landed = self.tags.poll_read();
        if !done {
            return tags_landed
                || self.early_hold_due()
                || (self.standing_while_walking
                    && self.held.is_none()
                    && self.batch_due()
                    && self.index.lock().unwrap().len() != self.matched_index_len);
        }
        if self.announced {
            return tags_landed;
        }
        self.announced = true;
        if let Some(handle) = self.handle.take() {
            // The walker stopped progress before publishing completion and has only its final send left.
            self.walk_dirs = handle.join().unwrap_or(0);
        }
        self.walk_ms = self.opened_at.elapsed().as_secs_f64() * 1000.0;
        self.land_changes();
        true
    }

    // A standing answer given once the walk finished predates what the landing applies, so a change re-runs it like one given while walking.
    fn land_changes(&mut self) {
        let changed = self.apply_watch_deltas() | self.flush_patches();
        if changed
            && self
                .standing
                .as_ref()
                .is_some_and(|(_, query, _)| !query.is_empty())
        {
            self.standing_while_walking = true;
        }
    }

    // Keeps the session with its partial index; None unless a walk was running when cancellation was requested.
    pub(crate) fn cancel_walk(&mut self) -> Option<Cancelled> {
        // The gate may have signalled the walker before this queued request could run.
        if !std::mem::take(&mut self.cancel_pending) && !self.walking() {
            return None;
        }
        self.probes.cancel.store(true, Ordering::Relaxed);
        self.watch.take();
        self.index.lock().unwrap().mark_partial("cancelled");
        self.flush_patches();
        self.stand_held();
        // The landing event still arrives; swallowing it here stops the re-run it would fire.
        self.announced = true;
        self.standing_while_walking = false;
        // A landed join is quick, a running walk detaches like close: the loop never waits on it.
        drop(self.handle.take());
        let r#gen = self
            .standing
            .as_ref()
            .map(|standing| standing.0)
            .unwrap_or(self.last_answered_gen);
        let indexed = self.index.lock().unwrap().len();
        let answer = match self.standing.clone() {
            Some((_, query, count)) if !query.is_empty() => {
                let mut answer = self.answer(&query, count);
                answer.r#gen = r#gen;
                answer.walking = false;
                self.last_query = query;
                self.last_matches = std::mem::take(&mut answer.all);
                self.last_typos = answer.typos;
                self.last_batch = Instant::now();
                Some(answer)
            }
            _ => None,
        };
        Some(Cancelled {
            answer,
            r#gen,
            indexed,
        })
    }

    // Close cancels and detaches. The last index owner returns the heap.
    pub(crate) fn close(self) {
        self.close_trim_requested.store(true, Ordering::Release);
        self.probes.cancel.store(true, Ordering::Relaxed);
    }
}
