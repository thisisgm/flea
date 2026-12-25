// The matches past the head: the boundary classes' ranked remainder, then lower classes scored only when a scroll reaches them.
use crate::backend::searchindex::{boundary, class, resolve, Index, QueryScratch, RankOrder};
use crate::backend::searchmatch::Matcher;
use crate::backend::searchprior::{scale, Priors};
use crate::backend::searchreq::SearchRow;
use std::path::{Path, PathBuf};

// Shrink held tail buffers when capacity exceeds this multiple of the remaining hits.
const NARROW_RATIO: usize = 4;

pub(crate) struct Rest {
    pub(super) ranked: Vec<(i32, u32)>,
    // Pass-1 or exact scores; every row here ranks below every row in `ranked`.
    below: Vec<(i32, u32)>,
    query: String,
    priors: Option<&'static Priors>,
    scope: PathBuf,
    folder: PathBuf,
    matched: usize,
}

impl Rest {
    pub(super) fn held(
        mut ranked: Vec<(i32, u32)>,
        mut below: Vec<(i32, u32)>,
        query: &str,
        priors: Option<&'static Priors>,
        scope: &Path,
        folder: &Path,
        matched: usize,
    ) -> Option<Self> {
        if ranked.is_empty() && below.is_empty() {
            return None;
        }
        // Row scoring and selection can leave a narrow tail in an allocation sized for the candidates.
        for hits in [&mut ranked, &mut below] {
            if hits.capacity() > QueryScratch::RETAIN_CAPACITY
                && hits.capacity() / NARROW_RATIO > hits.len()
            {
                hits.shrink_to_fit();
            }
        }
        Some(Self {
            ranked,
            below,
            query: query.to_string(),
            priors,
            scope: scope.to_path_buf(),
            folder: folder.to_path_buf(),
            matched,
        })
    }

    pub(crate) fn len(&self) -> usize {
        self.ranked.len() + self.below.len()
    }

    // Re-ranking the remaining dependency graph preserves the suffix of its stable total order.
    pub(super) fn take_ranked(
        &mut self,
        take: usize,
        index: &Index,
    ) -> (Vec<SearchRow>, Vec<crate::backend::searchindex::GioRow>) {
        let order = RankOrder::new(index, &self.ranked, self.query.contains('/'));
        let ranked = &mut self.ranked;
        if take < ranked.len() {
            ranked.select_nth_unstable_by(take - 1, |a, b| order.cmp(index, a, b));
            ranked[..take].sort_by(|a, b| order.cmp(index, a, b));
        } else {
            ranked.sort_by(|a, b| order.cmp(index, a, b));
        }
        let taken: Vec<(i32, u32)> = ranked.drain(..take).collect();
        let rows = taken
            .iter()
            .map(|&(_, row)| index.result(row as usize))
            .collect();
        let gio = index.gio_rows(&taken);
        (rows, gio)
    }

    // Whole lower classes join the ranked part, best first, until it holds `need` rows, scored as the answer would have.
    pub(super) fn promote(&mut self, need: usize, index: &Index, scratch: &mut QueryScratch) {
        let Some(last) = boundary(&self.below, need.saturating_sub(self.ranked.len())) else {
            return;
        };
        let (mut joining, below): (Vec<_>, Vec<_>) = std::mem::take(&mut self.below)
            .into_iter()
            .partition(|hit| class(hit.0) <= last);
        self.below = below;
        scratch.begin(index);
        resolve(&Matcher::new(&self.query), index, scratch, &mut joining);
        scale(
            self.priors,
            &self.scope,
            &self.folder,
            index,
            &mut joining,
            self.matched,
        );
        self.ranked.append(&mut joining);
    }
}

#[test]
fn search_rest_releases_capacity_after_a_sharp_narrowing() {
    let mut narrowed = Vec::with_capacity(QueryScratch::RETAIN_CAPACITY * 2);
    narrowed.push((1, 0));
    let scope = Path::new("/");
    let rest = Rest::held(narrowed, Vec::new(), "az", None, scope, scope, 2).unwrap();
    assert_eq!(rest.len(), 1);
    assert!(rest.ranked.capacity() <= QueryScratch::RETAIN_CAPACITY);
}

impl super::Session {
    // How many unranked matches wait past the head; production spends them through take_rest_chunk.
    #[cfg(test)]
    pub(crate) fn pending_rest_len(&self) -> usize {
        self.pending_rest.as_ref().map_or(0, Rest::len)
    }

    // Ranks and materializes the next chunk past the adopted prefix; None when nothing is held.
    #[cfg(test)]
    pub(crate) fn take_rest_chunk(&mut self, end: usize, adopted: usize) -> Option<Vec<SearchRow>> {
        self.take_rest_chunk_with_gio(end, adopted)
            .map(|(rows, _)| rows)
    }

    pub(crate) fn take_rest_chunk_with_gio(
        &mut self,
        end: usize,
        adopted: usize,
    ) -> Option<(Vec<SearchRow>, Vec<crate::backend::searchindex::GioRow>)> {
        let held = self.pending_rest.as_ref()?.len();
        if held == 0 {
            self.pending_rest = None;
            return None;
        }
        // usize::MAX takes the whole rest in one go.
        let take = if end == usize::MAX {
            held
        } else {
            // The need or one window, and at least the adopted length, so a full scroll pays one sort over its chunks.
            let need = end.saturating_sub(adopted);
            need.max(super::FIRST_WINDOW_DEFAULT).max(adopted).min(held)
        };
        if take == 0 {
            return None;
        }
        let (rows, gio, spent) = {
            let rest = self.pending_rest.as_mut()?;
            let index = self.index.lock().unwrap();
            rest.promote(take, &index, &mut self.score_scratch);
            let (rows, gio) = rest.take_ranked(take, &index);
            (rows, gio, rest.len() == 0)
        };
        if spent {
            self.pending_rest = None;
        }
        Some((rows, gio))
    }
}
