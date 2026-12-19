// Batch ingestion for pre-hashed, pre-masked worker directories under Mutex<Index>.
use super::super::searchwalk::prep::{PreparedBatchView, PreparedDir, WalkSeeds};
use super::{Index, Refusal, Row, RowFlags, EMPTY};
use std::os::unix::ffi::OsStrExt;

impl Index {
    pub(super) fn includes(&self, name: &[u8], flags: RowFlags) -> bool {
        self.picker_filter.as_ref().is_none_or(|(filter, mime)| {
            filter.keeps(&String::from_utf8_lossy(name), flags.folder(), mime)
        })
    }

    pub(crate) fn folder_links(&self) -> bool {
        self.picker_filter
            .as_ref()
            .is_some_and(|(filter, _)| filter.directories_only())
    }

    pub(crate) fn walk_seeds(&self) -> WalkSeeds {
        WalkSeeds {
            epoch: self.epoch,
            name_hash: self.names.hasher(),
            block_hash: self.blocks.hasher(),
        }
    }

    pub(crate) fn push_prepared_dir(
        &mut self,
        batch: &PreparedBatchView<'_>,
        dir: &PreparedDir,
        resolved: &mut [u32],
        force_slow: &mut bool,
    ) -> (bool, u32) {
        if let Some(reason) = dir.partial {
            self.mark_partial(reason);
        }
        if dir.watch_failed {
            self.mark_partial("watch_failed");
        }
        let same_hasher = batch.epoch == self.epoch;
        let parent = match dir.hint {
            Some((hint, block_hash)) if same_hasher && hint.epoch == self.epoch => self
                .blocks
                .directory_hashed(&self.names, hint.parent_block, hint.name_id, block_hash),
            _ => self.parent(dir.rel.as_os_str().as_bytes()),
        };
        let parent = match parent {
            Ok(parent) => parent,
            Err(reason) => {
                self.mark_partial(reason);
                return (false, EMPTY);
            }
        };
        let row_count = dir.row_range.len();
        if row_count == 0 {
            return (true, parent);
        }
        #[cfg(test)]
        let max_rows = self.row_limit.min(EMPTY as usize);
        #[cfg(not(test))]
        let max_rows = EMPTY as usize;
        let rows_fit = self
            .rows
            .len()
            .checked_add(row_count)
            .is_some_and(|end| end <= max_rows);
        let names_fit = self.listing_bound_fits(parent, dir.max_name_len);

        let use_fast =
            self.picker_filter.is_none() && !*force_slow && same_hasher && rows_fit && names_fit;
        let result = if use_fast {
            #[cfg(test)]
            {
                self.prepared_fast_dirs += 1;
            }
            self.push_prepared_fast(batch, dir, parent, resolved)
        } else {
            self.push_prepared_slow(batch, dir, parent, resolved, same_hasher, force_slow)
        };
        if let Err(reason) = result {
            self.mark_partial(reason);
            return (false, parent);
        }
        (true, parent)
    }

    fn push_prepared_fast(
        &mut self,
        batch: &PreparedBatchView<'_>,
        dir: &PreparedDir,
        parent: u32,
        resolved: &mut [u32],
    ) -> Result<(), Refusal> {
        let encoded_parent = Row::encode_parent(parent)?;
        self.names.intern_prepared_batch(
            batch.bytes,
            &batch.names[dir.name_range.clone()],
            &mut resolved[dir.name_range.clone()],
        )?;
        let rows = &batch.rows[dir.row_range.clone()];
        self.rows
            .try_reserve(rows.len())
            .map_err(|_| "allocation")?;
        let start_row = self.rows.len() as u32;
        let end_row = start_row + rows.len() as u32;
        self.blocks.add_row_range(parent, start_row, end_row)?;
        self.postings = None;
        for &row in rows {
            let global_name = resolved[row.local_name as usize];
            self.rows.push(Row::new_with_encoded_parent(
                global_name,
                encoded_parent,
                row.flags,
            ));
        }
        Ok(())
    }

    fn push_prepared_slow(
        &mut self,
        batch: &PreparedBatchView<'_>,
        dir: &PreparedDir,
        parent: u32,
        resolved: &mut [u32],
        same_hasher: bool,
        force_slow: &mut bool,
    ) -> Result<(), Refusal> {
        for &row in &batch.rows[dir.row_range.clone()] {
            let local_idx = row.local_name as usize;
            let name = &batch.names[local_idx];
            let bytes = batch.name_bytes(name);
            if !self.includes(bytes, row.flags) {
                continue;
            }
            let id =
                self.push_name_slow(parent, bytes, name.hash, name.bits, row.flags, same_hasher)?;
            if let Some(id) = id {
                resolved[local_idx] = id;
            } else {
                // Later directories can share this unresolved local name.
                *force_slow = true;
            }
        }
        Ok(())
    }

    fn push_name_slow(
        &mut self,
        parent: u32,
        name: &[u8],
        hash: u64,
        bits: u64,
        flags: RowFlags,
        same_hasher: bool,
    ) -> Result<Option<u32>, Refusal> {
        #[cfg(test)]
        if self.rows.len() >= self.row_limit {
            return Err("capacity");
        }
        let row = u32::try_from(self.rows.len())
            .ok()
            .filter(|&row| row != EMPTY)
            .ok_or("capacity")?;
        if !self.listing_name_fits(parent, name) {
            if name.len() > super::super::searchnames::SLAB {
                return Err("capacity");
            }
            self.mark_partial("path-length");
            return Ok(None);
        }
        let id = if same_hasher {
            self.names.intern_prepared(name, hash, bits)?
        } else {
            self.names.intern(name)?
        };
        let entry = Row::new(id, parent, flags)?;
        self.rows.try_reserve(1).map_err(|_| "allocation")?;
        self.blocks.add_row(parent, row)?;
        self.postings = None;
        self.rows.push(entry);
        Ok(Some(id))
    }
}
