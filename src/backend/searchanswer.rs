// Answer construction is unchanged; test clocks expose the cost of each phase.
use super::*;
use crate::backend::searchmatch::WORD;
use searchindex::Rows;

#[path = "searchhistory.rs"]
mod history;
pub(super) use history::History;
use history::Narrowing;

impl Session {
    // Scores the index and ranks only the first window; the callers own the generations.
    pub(crate) fn answer(&mut self, query: &str, count: usize) -> Answer {
        self.answer_query(query, count, false)
    }

    pub(in crate::backend) fn answer_walked(&mut self, query: &str, count: usize) -> Answer {
        self.answer_query(query, count, true)
    }

    fn answer_query(&mut self, query: &str, count: usize, walked: bool) -> Answer {
        let started = Instant::now();
        let terms = crate::backend::searchtags::Tags::terms(query);
        let reuse_walk = walked && self.last_query == query;
        let walking = self.walking();
        let streaming = walking || (reuse_walk && self.walk_scores.is_some());
        let narrow = (!walked && !streaming)
            .then(|| self.narrowing(query, &terms))
            .flatten();
        self.sync_refreshed_body();
        let unread = self
            .tags
            .prepare(&terms, &self.index, &self.scope, &self.body, walking);
        // For a tagless query, defer exact scoring until the window reaches a match class.
        let fuzzy = if terms.tags.is_empty() {
            Matcher::deferred(&terms.text)
        } else {
            Matcher::new(&terms.text)
        };
        let priors = self.priors;
        #[cfg(test)]
        let phase_started = Instant::now();
        let (walk_hits, walk_len) = if streaming {
            let hits = self.score_walk(&fuzzy, reuse_walk);
            (Some(hits), self.scored_len)
        } else {
            self.walk_scores = None;
            self.scored_len = 0;
            (None, 0)
        };
        let index = self.index.lock().unwrap();
        let indexed = if streaming { walk_len } else { index.len() };
        let settled = !streaming && !unread && !query.is_empty() && index.partial.is_none();
        let unchanged = self.history.sync(&index, settled);
        let previous = std::mem::take(&mut self.last_matches);
        let exact = if unchanged && terms.tags.is_empty() {
            self.history.backspace(&self.last_query, query)
        } else {
            None
        };
        let selective = history::worth_narrowing(&index, previous.len());
        let subset = narrow.filter(|kind| unchanged && (selective || *kind == Narrowing::Strict));
        let candidates = if let Some(prefix) = &exact {
            Rows::Subset(&prefix.rows)
        } else if subset.is_some() {
            Rows::Subset(&previous)
        } else {
            Rows::All(index.len())
        };
        let filtered_candidates = walk_hits
            .is_none()
            .then(|| self.filter_candidates(candidates, &index))
            .flatten();
        let candidates = filtered_candidates
            .as_deref()
            .map_or(candidates, Rows::Subset);
        let mut filtered_all: Option<Vec<u32>> = None;
        #[cfg(test)]
        let mut scored = if streaming {
            self.counters.rows_scored
        } else {
            candidates.len()
        };
        let (mut hits, typos) = if let Some(walk_hits) = walk_hits {
            walk_hits
        } else if exact.as_ref().is_some_and(|prefix| !prefix.typos) {
            (
                searchindex::score_cached(
                    &fuzzy.strict(),
                    candidates,
                    &index,
                    &mut self.score_scratch,
                ),
                false,
            )
        } else if subset == Some(Narrowing::Strict) && !selective {
            // Broad prefixes can keep the parallel name scan and narrow just the strict row pass.
            let every = match self.filter_candidates(Rows::All(index.len()), &index) {
                Some(rows) => Rows::Subset(filtered_all.insert(rows)),
                None => Rows::All(index.len()),
            };
            let shown = self
                .score_scratch
                .score_shown_using(&fuzzy, every, candidates, &index);
            #[cfg(test)]
            if shown.1 {
                scored += every.len();
            }
            shown
        } else if fuzzy.defer
            && fuzzy.budget > 0
            && subset.is_some_and(|kind| kind == Narrowing::Strict || !self.last_typos)
        {
            // A prefix, word or exact basename makes the strict subset sufficient for the whole answer.
            let strict = searchindex::score_cached(
                &fuzzy.strict(),
                candidates,
                &index,
                &mut self.score_scratch,
            );
            if strict
                .iter()
                .any(|hit| searchindex::class(hit.0) <= searchindex::class(WORD))
            {
                (strict, false)
            } else {
                let every = match self.filter_candidates(Rows::All(index.len()), &index) {
                    Some(rows) => Rows::Subset(filtered_all.insert(rows)),
                    None => Rows::All(index.len()),
                };
                #[cfg(test)]
                {
                    scored += every.len();
                }
                searchindex::score_shown(&fuzzy, every, &index, &mut self.score_scratch)
            }
        } else if fuzzy.defer {
            searchindex::score_shown(&fuzzy, candidates, &index, &mut self.score_scratch)
        } else {
            (
                searchindex::score_cached(&fuzzy, candidates, &index, &mut self.score_scratch),
                true,
            )
        };
        if unchanged && terms.tags.is_empty() {
            self.history
                .remember(&self.last_query, query, previous, self.last_typos);
        } else {
            self.history.clear_prefixes();
        }
        #[cfg(test)]
        {
            self.counters.phases.score = phase_started.elapsed();
        }
        #[cfg(test)]
        {
            self.counters.rows_scored = scored;
        }
        // Every match stays addressable for narrowing, whatever the window holds; a strict answer leaves out the typo rows it skipped.
        let (all, mut hits, below, hidden) = if fuzzy.defer {
            #[cfg(test)]
            let phase_started = Instant::now();
            let all: Vec<u32> = hits.iter().map(|(_, row)| *row).collect();
            let mut counts = searchindex::class_counts(&hits);
            let hidden = searchindex::hide_typos(&mut hits, &mut counts, fuzzy.budget);
            #[cfg(test)]
            {
                self.counters.phases.all = phase_started.elapsed();
            }
            #[cfg(test)]
            let phase_started = Instant::now();
            let last = searchindex::last_class(&counts, count);
            let (mut head, mut below): (Vec<_>, Vec<_>) = hits
                .into_iter()
                .partition(|hit| last.is_some_and(|last| searchindex::class(hit.0) <= last));
            below.append(&mut searchindex::resolve_head(
                &fuzzy,
                &index,
                &mut self.score_scratch,
                &mut head,
                count,
            ));
            #[cfg(test)]
            {
                self.counters.phases.resolve = phase_started.elapsed();
            }
            #[cfg(test)]
            let phase_started = Instant::now();
            crate::backend::searchprior::scale(
                priors,
                &self.scope,
                &self.folder,
                &index,
                &mut head,
                all.len(),
            );
            #[cfg(test)]
            {
                self.counters.phases.prior = phase_started.elapsed();
            }
            (all, head, below, hidden)
        } else {
            // Tags filter rows before the typo rule reads them; priors still count every match, as when they ranked first.
            let matched = hits.len();
            self.tags.keep(&mut hits, &terms);
            #[cfg(test)]
            let phase_started = Instant::now();
            let all: Vec<u32> = hits.iter().map(|(_, row)| *row).collect();
            #[cfg(test)]
            {
                self.counters.phases.all = phase_started.elapsed();
            }
            let mut counts = searchindex::class_counts(&hits);
            let hidden = searchindex::hide_typos(&mut hits, &mut counts, fuzzy.budget);
            #[cfg(test)]
            let phase_started = Instant::now();
            crate::backend::searchprior::scale(
                priors,
                &self.scope,
                &self.folder,
                &index,
                &mut hits,
                matched,
            );
            #[cfg(test)]
            {
                self.counters.phases.prior = phase_started.elapsed();
            }
            (all, hits, Vec::new(), hidden)
        };
        let shown = all.len() - hidden;
        // Top-K first: the window is selected and ordered, and the rest waits in the session.
        let window = count.min(shown);
        #[cfg(test)]
        let compares = std::cell::Cell::new(0usize);
        #[cfg(test)]
        let raw_before = index.reconstructed.load(Ordering::Relaxed);
        #[cfg(test)]
        let phase_started = Instant::now();
        let order = searchindex::RankOrder::new(&index, &hits, terms.text.contains('/'));
        let cmp = |a: &(i32, u32), b: &(i32, u32)| {
            #[cfg(test)]
            compares.set(compares.get() + 1);
            order.cmp(&index, a, b)
        };
        // The score and anchor length lead the shared head/rest order.
        let rest = select_head(&mut hits, window, |hit| order.key(&index, hit).1, cmp);
        #[cfg(test)]
        {
            self.counters.phases.select = phase_started.elapsed();
            self.counters.phases.cut = searchindex::cut_elapsed();
            self.counters.phases.select_raw =
                index.reconstructed.load(Ordering::Relaxed) - raw_before;
        }
        self.pending_rest = Rest::held(
            rest,
            below,
            &terms.text,
            priors,
            &self.scope,
            &self.folder,
            all.len(),
        );
        #[cfg(test)]
        {
            self.counters.rank_compares = compares.get();
        }
        #[cfg(test)]
        let phase_started = Instant::now();
        let rows = hits[..window]
            .iter()
            .map(|&(_, row)| index.result(row as usize))
            .collect();
        #[cfg(test)]
        {
            self.counters.phases.rows = phase_started.elapsed();
        }
        let total = shown;
        self.matched_index_len = indexed;
        let partial = index.partial;
        let walking = self.walking() || indexed < index.len() || unread;
        drop(index);
        if !walking {
            self.walk_scores = None;
            self.scored_len = 0;
        }
        Answer {
            r#gen: 0,
            all,
            typos,
            rows,
            total,
            indexed,
            walking,
            partial,
            ms: started.elapsed().as_secs_f64() * 1000.0,
            count,
            scope: self.scope.clone(),
            dev: self.dev,
            writable: self.writable,
        }
    }

    fn filter_candidates(&self, candidates: Rows<'_>, index: &Index) -> Option<Vec<u32>> {
        let filter = self.picker_filter.as_ref()?;
        let keep = |row: u32| {
            let r = row as usize;
            filter.keeps(
                index.is_dir(r),
                index.is_symlink(r),
                &String::from_utf8_lossy(index.name_bytes(r)),
            )
        };
        Some(match candidates {
            Rows::All(len) => (0..len as u32).filter(|&row| keep(row)).collect(),
            Rows::Subset(rows) => rows.iter().copied().filter(|&row| keep(row)).collect(),
        })
    }

    fn score_walk(&mut self, fuzzy: &Matcher, reuse: bool) -> (Vec<(i32, u32)>, bool) {
        // Keep each lock hold bounded so directory workers can publish between chunks.
        const CHUNK_ROWS: usize = 8192;
        let (epoch, end) = {
            let index = self.index.lock().unwrap();
            (index.epoch, index.len())
        };
        let mut cache = self
            .walk_scores
            .take()
            .filter(|cache| reuse && cache.epoch == epoch && self.scored_len <= end)
            .unwrap_or_else(|| {
                self.scored_len = 0;
                WalkScores {
                    epoch,
                    typos: true,
                    hits: Vec::new(),
                }
            });
        #[cfg(test)]
        {
            self.counters.rows_scored = end - self.scored_len;
        }
        for start in (self.scored_len..end).step_by(CHUNK_ROWS) {
            let mut rows: Vec<_> = (start as u32..end.min(start + CHUNK_ROWS) as u32).collect();
            let index = self.index.lock().unwrap();
            if let Some(filter) = &self.picker_filter {
                rows.retain(|&row| {
                    let r = row as usize;
                    filter.keeps(
                        index.is_dir(r),
                        index.is_symlink(r),
                        &String::from_utf8_lossy(index.name_bytes(r)),
                    )
                });
            }
            let (mut hits, typos) = if fuzzy.defer && cache.typos {
                searchindex::score_shown(
                    fuzzy,
                    Rows::Subset(&rows),
                    &index,
                    &mut self.score_scratch,
                )
            } else {
                let matcher = if cache.typos {
                    fuzzy.clone()
                } else {
                    fuzzy.strict()
                };
                (
                    searchindex::score_cached(
                        &matcher,
                        Rows::Subset(&rows),
                        &index,
                        &mut self.score_scratch,
                    ),
                    cache.typos,
                )
            };
            drop(index);
            if cache.typos && !typos {
                // A new exact, prefix or word match hides earlier typos and keeps loose path matches.
                searchindex::drop_typos(&mut cache.hits);
            }
            cache.typos = typos;
            cache.hits.append(&mut hits);
        }
        self.scored_len = end;
        let hits = (cache.hits.clone(), cache.typos);
        self.walk_scores = Some(cache);
        hits
    }
}

#[cfg(test)]
#[path = "searchrank_tests.rs"]
mod rank_tests;
