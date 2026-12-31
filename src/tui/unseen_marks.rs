//! Interval-set storage for marked listing indices that have not yet painted on screen.
use std::collections::{BTreeMap, BTreeSet};

/// Disjoint non-adjacent inclusive intervals `[start, end]` of marked indices not yet painted.
#[derive(Default)]
pub(in crate::tui::relist) struct UnseenMarks {
    runs: BTreeMap<usize, usize>,
    count: usize,
}

impl UnseenMarks {
    pub(super) fn is_empty(&self) -> bool {
        self.count == 0
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.count
    }

    #[cfg(test)]
    pub(super) fn runs(&self) -> usize {
        self.runs.len()
    }

    pub(super) fn clear(&mut self) {
        self.runs.clear();
        self.count = 0;
    }

    pub(super) fn contains(&self, index: usize) -> bool {
        self.runs
            .range(..=index)
            .next_back()
            .is_some_and(|(_, &end)| index <= end)
    }

    pub(super) fn insert(&mut self, index: usize) -> bool {
        self.insert_range(index, index)
    }

    pub(super) fn insert_range(&mut self, lo: usize, hi: usize) -> bool {
        if lo > hi {
            return false;
        }
        let mut start = lo;
        let mut end = hi;
        let mut overlap = 0usize;
        let mut to_remove = Vec::new();
        if let Some((&prev_start, &prev_end)) = self.runs.range(..=lo).next_back()
            && prev_end.saturating_add(1) >= lo
        {
            if prev_end >= hi {
                return false;
            }
            start = prev_start;
            end = end.max(prev_end);
            overlap += prev_end - prev_start + 1;
            to_remove.push(prev_start);
        }
        let limit = hi.saturating_add(1);
        for (&run_start, &run_end) in self.runs.range(lo.saturating_add(1)..=limit) {
            end = end.max(run_end);
            overlap += run_end - run_start + 1;
            to_remove.push(run_start);
        }
        for key in to_remove {
            self.runs.remove(&key);
        }
        let new_len = end - start + 1;
        let added = new_len - overlap;
        self.runs.insert(start, end);
        self.count += added;
        added > 0
    }

    pub(super) fn remove(&mut self, index: usize) -> bool {
        let Some((&start, &end)) = self.runs.range(..=index).next_back() else {
            return false;
        };
        if index > end {
            return false;
        }
        self.runs.remove(&start);
        if start < index {
            self.runs.insert(start, index - 1);
        }
        if index < end {
            self.runs.insert(index + 1, end);
        }
        self.count -= 1;
        true
    }

    pub(super) fn from_sorted(iter: impl IntoIterator<Item = usize>) -> Self {
        let mut out = Self::default();
        let mut current: Option<(usize, usize)> = None;
        for idx in iter {
            match current {
                Some((s, e)) if idx <= e.saturating_add(1) => current = Some((s, e.max(idx))),
                Some((s, e)) => {
                    out.runs.insert(s, e);
                    out.count += e - s + 1;
                    current = Some((idx, idx));
                }
                None => current = Some((idx, idx)),
            }
        }
        if let Some((s, e)) = current {
            out.runs.insert(s, e);
            out.count += e - s + 1;
        }
        out
    }

    pub(super) fn retain_selected(
        &mut self,
        selected: &BTreeSet<usize>,
        #[cfg(test)] probes: &mut usize,
    ) -> bool {
        if self.is_empty() {
            return false;
        }
        let before = self.count;
        if selected.len() <= self.count {
            let kept: Vec<usize> = selected
                .iter()
                .copied()
                .filter(|&index| {
                    #[cfg(test)]
                    {
                        *probes += 1;
                    }
                    self.contains(index)
                })
                .collect();
            *self = Self::from_sorted(kept);
        } else {
            let mut kept = Vec::new();
            for (&start, &end) in &self.runs {
                for index in start..=end {
                    #[cfg(test)]
                    {
                        *probes += 1;
                    }
                    if selected.contains(&index) {
                        kept.push(index);
                    }
                }
            }
            *self = Self::from_sorted(kept);
        }
        self.count != before
    }
}
