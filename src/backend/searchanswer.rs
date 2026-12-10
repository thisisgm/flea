// Answer construction is unchanged; test clocks expose the cost of each phase.
use super::*;
use searchindex::Rows;

// Keep at most half the index as candidates when a full row scan can run in parallel.
const NARROW_DIVISOR: usize = 2;

impl Session {
    // An extension of the last query scores only its matches, unless a walk, a tag rewrite or a typo budget step forbids it.
    fn narrows(&self, query: &str, terms: &crate::backend::searchtags::Terms) -> bool {
        self.tags.narrows(&self.last_query, query)
            && !self.walking()
            && !self.standing_while_walking
            && Matcher::can_narrow(
                &crate::backend::searchtags::Tags::terms(&self.last_query).text,
                &terms.text,
            )
    }

    // The last matches stand for the whole index only while it is complete and has not grown since they were scored.
    fn index_unchanged(&self, index: &Index) -> bool {
        index.partial.is_none() && index.len() == self.matched_index_len
    }

    // A tagless narrowing of fewer matches than one parallel pass, whose last matches hold every typo row, costs less than the worker hop.
    pub(crate) fn answers_small(&self, query: &str) -> bool {
        let terms = crate::backend::searchtags::Tags::terms(query);
        terms.tags.is_empty()
            && self.last_typos
            && self.last_matches.len() < searchindex::PARALLEL_SCORE_AT
            && self.narrows(query, &terms)
            && self.index_unchanged(&self.index.lock().unwrap())
    }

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
        let narrow = !walked && !streaming && self.narrows(query, &terms);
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
        // Only complete, unchanged extensions with stable matching rules can reuse their previous candidates.
        let previous = std::mem::take(&mut self.last_matches);
        let subset = (narrow && self.index_unchanged(&index))
            .then_some(previous)
            .filter(|rows| {
                index.len() < searchindex::PARALLEL_ROWS_AT
                    || rows.len() <= index.len() / NARROW_DIVISOR
            });
        let candidates = subset
            .as_deref()
            .map_or(Rows::All(index.len()), Rows::Subset);
        #[cfg(test)]
        let mut scored = if streaming {
            self.counters.rows_scored
        } else {
            candidates.len()
        };
        let (mut hits, typos) = if let Some(walk_hits) = walk_hits {
            walk_hits
        } else if fuzzy.defer {
            match searchindex::score_shown(&fuzzy, candidates, &index, &mut self.score_scratch) {
                // Matches that left out their typo rows hold none to narrow to, so an answer that shows typos scores the index.
                (_, true) if subset.is_some() && !self.last_typos => {
                    let every = Rows::All(index.len());
                    #[cfg(test)]
                    {
                        scored += every.len();
                    }
                    searchindex::score_shown(&fuzzy, every, &index, &mut self.score_scratch)
                }
                shown => shown,
            }
        } else {
            (
                searchindex::score_cached(&fuzzy, candidates, &index, &mut self.score_scratch),
                true,
            )
        };
        drop(subset);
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
            gen: 0,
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
            let rows: Vec<_> = (start as u32..end.min(start + CHUNK_ROWS) as u32).collect();
            let index = self.index.lock().unwrap();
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
