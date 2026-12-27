use super::*;
use crate::backend::searchdelta::PatchImpact;

// The last answer's visible membership follows dense row swaps. Flags and GIO facts
// invalidate visible rows even when the membership itself stays the same.
#[derive(Default)]
pub(crate) struct VisibleMatches {
    bits: Vec<u64>,
    count: usize,
    priors: bool,
    dirty: bool,
    pub(crate) unchanged: bool,
}

impl VisibleMatches {
    fn contains(&self, row: usize) -> bool {
        self.bits.get(row / 64).is_some_and(|word| word & (1 << (row % 64)) != 0)
    }

    pub(super) fn invalidate(&mut self, row: usize) {
        self.dirty |= self.contains(row);
    }

    pub(crate) fn forget(&mut self) {
        self.dirty = true;
    }

    fn set(&mut self, row: usize, member: bool) {
        if let Some(word) = self.bits.get_mut(row / 64) {
            let bit = 1 << (row % 64);
            *word = (*word & !bit) | if member { bit } else { 0 };
        }
    }

    fn swap_remove(&mut self, at: usize, last: usize) {
        self.invalidate(at);
        let member = self.contains(last);
        self.set(at, member);
        self.set(last, false);
    }

    pub(crate) fn record(&mut self, indexed: usize, hits: &[(i32, u32)], below: &[(i32, u32)], priors: bool) {
        let rows = || hits.iter().chain(below).map(|&(_, row)| row as usize);
        let count = hits.len() + below.len();
        let priors = priors && count > 1;
        // Equal cardinality and containment prove equality without ranking the tail.
        self.unchanged = !self.dirty && self.count == count && self.priors == priors
            && rows().all(|row| self.contains(row));
        if !self.unchanged {
            self.bits.clear();
            self.bits.resize(indexed.div_ceil(64), 0);
            for row in rows() {
                self.set(row, true);
            }
        }
        self.count = count;
        self.priors = priors;
        self.dirty = false;
    }
}

impl Index {
    // Sparse swap-removals let tag state follow row ids without walking unrelated entries.
    pub(crate) fn last_patch(&self) -> (&[(usize, usize)], usize) {
        (&self.moves, self.survivors)
    }

    // The tag pass has consumed the remap; a large deletion must not retain its temporary move log.
    pub(crate) fn release_patch(&mut self) {
        self.moves.clear();
        if self.moves.capacity() > 4096 {
            self.moves.shrink_to(32);
        }
    }

    pub(super) fn begin_patch(&mut self) {
        self.keep_frozen();
        self.moves.clear();
        self.survivors = self.rows.len();
        self.epoch = self.epoch.wrapping_add(1);
    }

    pub(in super::super) fn remove_row(&mut self, at: usize) -> Result<(), Refusal> {
        let last = self.rows.len() - 1;
        let row = self.rows[at];
        let parent = row.parent();
        let last_parent = self.rows[last].parent();
        self.moves.try_reserve(1).map_err(|_| "allocation")?;
        if at == last {
            self.blocks.remove_row(parent, at as u32)?;
        } else if parent == last_parent {
            self.blocks.remove_row(parent, last as u32)?;
        } else {
            self.blocks
                .swap_remove_row(parent, at as u32, last_parent, last as u32)?;
        }
        self.postings = None;
        self.retired_bytes = self
            .retired_bytes
            .saturating_add(self.names.get(row.name).len() + std::mem::size_of::<Row>());
        self.gio.remove(parent, row.name);
        self.visible.swap_remove(at, last);
        self.rows.swap_remove(at);
        self.moves.push((at, last));
        Ok(())
    }

    #[cfg(test)]
    pub(in super::super) fn drop_block(&mut self, parent: u32) -> Result<(), Refusal> {
        self.drop_block_watched(parent, None)
    }

    pub(super) fn drop_block_watched(
        &mut self,
        parent: u32,
        mut impact: Option<&mut PatchImpact>,
    ) -> Result<(), Refusal> {
        // Gather the full descendant set fallibly before mutating any rows or spans.
        let mut dirs = Vec::new();
        dirs.try_reserve(1).map_err(|_| "allocation")?;
        dirs.push(parent);
        let mut i = 0;
        while i < dirs.len() {
            let dir = dirs[i];
            i += 1;
            self.blocks.try_extend_children(dir, &mut dirs)?;
        }
        let mut scratch = Scratch::default();
        for dir in dirs {
            while let Some(row) = self.blocks.first_row(dir) {
                #[cfg(test)]
                self.scanned
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if let Some(impact) = impact.as_deref_mut().filter(|impact| !impact.matched) {
                    impact.push_bytes(self.raw_into(row as usize, &mut scratch));
                }
                self.remove_row(row as usize)?;
            }
        }
        Ok(())
    }

    pub(super) fn needs_reclaim(&self) -> bool {
        self.retired_bytes >= (1024 * 1024).max(self.bytes(false) / 100)
    }

    // Dense rows leave no tombstones; reclaim retained names only beyond both residency thresholds.
    pub(super) fn reclaim(&mut self) {
        if !self.needs_reclaim() {
            return;
        }
        let mut next = Index::new();
        for row in 0..self.rows.len() {
            let before = next.rows.len();
            if !next.push_path(&self.raw(row), self.row_flags(row)) {
                self.mark_partial(next.partial.unwrap_or("allocation"));
                return;
            }
            if next.rows.len() > before {
                self.carry_gio_row(row, &mut next);
            }
        }
        if let Err(reason) = self.carry_frozen(&mut next) {
            self.mark_partial(reason);
            return;
        }
        next.picker_filter = self.picker_filter.take();
        next.finish();
        next.partial = self.partial;
        next.partial_epoch = self.partial_epoch;
        next.visible = std::mem::take(&mut self.visible);
        next.epoch = self.epoch.wrapping_add(1);
        next.survivors = self.survivors;
        next.moves = std::mem::take(&mut self.moves);
        next.close_trim = std::mem::take(&mut self.close_trim);
        #[cfg(test)]
        {
            next.drop_probe = self.drop_probe.take();
            next.compactions = self.compactions + 1;
            next.scanned.store(
                self.scanned.load(std::sync::atomic::Ordering::Relaxed) + self.len(),
                std::sync::atomic::Ordering::Relaxed,
            );
        }
        *self = next;
    }

    pub(super) fn has_directory(&self, dir: u32) -> bool {
        let Some((parent, name)) = self.blocks.identity(dir) else {
            return true;
        };
        self.blocks.dir_rows(parent).any(|row| {
            let entry = self.rows[row as usize];
            entry.name == name && entry.flags().is_dir()
        })
    }

    pub(super) fn record_added_impact(
        &self,
        before: usize,
        impact: &mut PatchImpact,
    ) {
        let mut scratch = Scratch::default();
        for row in before..self.rows.len() {
            if impact.matched {
                break;
            }
            impact.push_bytes(self.raw_into(row, &mut scratch));
        }
    }
}
