// The unsent matches of a listing the index has moved past, ranked only when a request names one of them.
use super::{Rest, Session, FIRST_WINDOW_DEFAULT};
use crate::backend::searchreq::SearchRow;
use std::path::Path;

// A remainder under one index row in this many is cheaper to write out than the row table is to keep.
const SPARSE: usize = 64;

impl Session {
    // Hands over the standing answer's unsent matches and has the index keep their row ids; None when there is little or nothing to keep.
    pub(crate) fn freeze_rest(&mut self) -> Option<Rest> {
        let held = self.pending_rest.as_ref()?.len();
        let mut index = self.index.lock().ok()?;
        if held < index.len() / SPARSE {
            return None;
        }
        index.freeze_rows();
        drop(index);
        self.pending_rest.take()
    }

    pub(crate) fn release_frozen(&mut self) {
        if let Ok(mut index) = self.index.lock() {
            index.release_frozen();
        }
    }

    // take_rest_chunk over a frozen remainder: the same ranking over the rows as they stood, under one lock so no reader sees them.
    pub(crate) fn take_frozen_chunk(
        &mut self,
        rest: &mut Option<Rest>,
        end: usize,
        adopted: usize,
    ) -> Option<Vec<SearchRow>> {
        let held = rest.as_mut()?;
        let take = end
            .saturating_sub(adopted)
            .max(FIRST_WINDOW_DEFAULT)
            .max(adopted)
            .min(held.len());
        let scratch = &mut self.score_scratch;
        // A panic inside an earlier read poisons the lock, so its rows are never read again.
        let rows = self.index.lock().ok().and_then(|mut index| {
            index.with_frozen(|index| {
                held.promote(take, index, scratch);
                held.take_ranked(take, index).0
            })
        });
        if rows.is_none() || held.len() == 0 {
            *rest = None;
        }
        rows
    }

    // False only when the index holds no such path, so a deleted file ranks nothing.
    pub(crate) fn may_hold(&self, path: &str) -> bool {
        let Ok(index) = self.index.lock() else {
            return true;
        };
        flea::bytename::exact(path)
            .strip_prefix(&self.scope)
            .is_ok_and(|rel: &Path| index.has_path(rel))
    }
}
