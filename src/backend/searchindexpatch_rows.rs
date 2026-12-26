use super::*;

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
        self.rows.swap_remove(at);
        self.moves.push((at, last));
        Ok(())
    }

    pub(in super::super) fn drop_block(&mut self, parent: u32) -> Result<(), Refusal> {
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
        for dir in dirs {
            while let Some(row) = self.blocks.first_row(dir) {
                #[cfg(test)]
                self.scanned
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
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

    // Fallibly records every row under `parent` into `impact`, degrading to `broad` past the cap or on OOM.
    pub(super) fn record_block_impact(
        &self,
        parent: u32,
        impact: &mut crate::backend::searchdelta::PatchImpact,
    ) {
        if impact.broad {
            return;
        }
        let mut dirs = Vec::new();
        if dirs.try_reserve(1).is_err() {
            impact.mark_broad();
            return;
        }
        dirs.push(parent);
        let mut i = 0;
        while i < dirs.len() {
            let dir = dirs[i];
            i += 1;
            if self.blocks.try_extend_children(dir, &mut dirs).is_err() {
                impact.mark_broad();
                return;
            }
            for row in self.blocks.dir_rows(dir) {
                impact.push(self.raw(row as usize));
                if impact.broad {
                    return;
                }
            }
        }
    }

    pub(super) fn record_added_impact(
        &self,
        before: usize,
        partial_changed: bool,
        impact: &mut crate::backend::searchdelta::PatchImpact,
    ) {
        if partial_changed {
            impact.mark_broad();
            return;
        }
        for row in before..self.rows.len() {
            if impact.broad {
                break;
            }
            impact.push(self.raw(row));
        }
    }
}
