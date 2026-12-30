// The session snapshot stores basename ids and parents; paths exist only in caller scratch.
use super::searchblocks::{display_len, Blocks};
use super::searchnames::{Names, Refusal, EMPTY};
pub(crate) use super::searchread::is_hidden;
use super::searchread::RowFlags;
use std::cmp::Ordering as CmpOrdering;
use std::collections::HashMap;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

pub(crate) const WALK_THREADS: usize = 4;
pub(crate) const PARALLEL_SCORE_AT: usize = 2048;

#[path = "searchrow.rs"]
mod row;
use row::Row;

pub(crate) struct Index {
    pub(super) picker_filter: Option<(super::picker::FileFilter, std::sync::Arc<super::mime::Db>)>,
    names: Names,
    blocks: Blocks,
    rows: Vec<Row>,
    postings: Option<postings::Postings>,
    pub(crate) partial: Option<Refusal>,
    pub(crate) partial_epoch: u64,
    pub(crate) visible: patch::rows::VisibleMatches,
    moves: Vec<(usize, usize)>,
    survivors: usize,
    pub(crate) epoch: u64,
    retired_bytes: usize,
    frozen: frozen::Frozen,
    pub(crate) gio: gio::GioTable,
    #[cfg(test)]
    pub(crate) compactions: usize,
    #[cfg(test)]
    pub(crate) scanned: std::sync::atomic::AtomicUsize,
    #[cfg(test)]
    pub(crate) row_limit: usize,
    #[cfg(test)]
    pub(crate) prepared_fast_dirs: usize,
    #[cfg(test)]
    pub(crate) reconstructed: std::sync::atomic::AtomicUsize,
    #[cfg(test)]
    pub(crate) names_scored: std::sync::atomic::AtomicUsize,
    #[cfg(test)]
    pub(crate) dirs_scored: std::sync::atomic::AtomicUsize,
    #[cfg(test)]
    pub(crate) paths_scored: std::sync::atomic::AtomicUsize,
    // Name and path DP evaluations, the work the head-bounded ranking defers.
    #[cfg(test)]
    pub(crate) name_dp: std::sync::atomic::AtomicUsize,
    #[cfg(test)]
    pub(crate) path_dp: std::sync::atomic::AtomicUsize,
    #[cfg(test)]
    pub(super) drop_probe: Option<std::sync::Arc<()>>,
    pub(super) close_trim: super::searchsession::CloseTrim, // Drop after index storage.
}

#[cfg(test)]
pub(crate) fn index_bytes(index: &Index) -> usize {
    index.bytes(false)
}

impl Index {
    pub(crate) fn new() -> Self {
        Self {
            picker_filter: None,
            names: Names::new(),
            blocks: Blocks::new(),
            rows: Vec::new(),
            postings: None,
            partial: None,
            partial_epoch: 0,
            visible: Default::default(),
            moves: Vec::new(),
            survivors: 0,
            epoch: 0,
            retired_bytes: 0,
            frozen: Default::default(),
            gio: Default::default(),
            #[cfg(test)]
            compactions: 0,
            #[cfg(test)]
            scanned: std::sync::atomic::AtomicUsize::new(0),
            #[cfg(test)]
            row_limit: u32::MAX as usize,
            #[cfg(test)]
            prepared_fast_dirs: 0,
            #[cfg(test)]
            reconstructed: std::sync::atomic::AtomicUsize::new(0),
            #[cfg(test)]
            names_scored: std::sync::atomic::AtomicUsize::new(0),
            #[cfg(test)]
            dirs_scored: std::sync::atomic::AtomicUsize::new(0),
            #[cfg(test)]
            paths_scored: std::sync::atomic::AtomicUsize::new(0),
            #[cfg(test)]
            name_dp: std::sync::atomic::AtomicUsize::new(0),
            #[cfg(test)]
            path_dp: std::sync::atomic::AtomicUsize::new(0),
            #[cfg(test)]
            drop_probe: None,
            close_trim: Default::default(),
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.rows.len()
    }

    pub(crate) fn mark_partial(&mut self, reason: Refusal) {
        self.partial_epoch = self.partial_epoch.wrapping_add(1);
        if matches!(reason, "capacity" | "allocation") {
            self.partial = Some(reason);
        } else {
            self.partial.get_or_insert(reason);
        }
    }

    fn storage_refused(&self) -> bool {
        matches!(self.partial, Some("allocation" | "capacity"))
    }

    // Owned bridges make reconstruction visible to callers; no hidden full-path cache exists.
    #[cfg(test)]
    pub(crate) fn path(&self, row: usize) -> String {
        flea::bytename::path_text(Path::new(OsStr::from_bytes(&self.raw(row)))).into_owned()
    }

    pub(crate) fn raw(&self, row: usize) -> Vec<u8> {
        let mut scratch = Scratch::default();
        self.reconstruct(row, &mut scratch);
        scratch.raw
    }

    pub(crate) fn raw_into<'a>(&self, row: usize, scratch: &'a mut Scratch) -> &'a [u8] {
        self.reconstruct(row, scratch);
        &scratch.raw
    }

    fn reconstruct(&self, row: usize, scratch: &mut Scratch) {
        #[cfg(test)]
        self.reconstructed
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let entry = self.rows[row];
        self.blocks
            .ancestors(entry.parent(), &mut scratch.ancestors);
        scratch.raw.clear();
        for &name in scratch.ancestors.iter().rev() {
            scratch.raw.extend_from_slice(self.names.get(name));
            scratch.raw.push(b'/');
        }
        scratch.raw.extend_from_slice(self.names.get(entry.name));
    }

    pub(crate) fn path_len(&self, row: usize) -> usize {
        let row = self.rows[row];
        let parent = row.parent();
        // A name of known bytes only is ASCII, so its display length is its byte length and its bytes stay unread.
        let name = self.names.get(row.name);
        let name = if self.names.bits(row.name as usize) & super::searchbits::UNKNOWN == 0 {
            name.len()
        } else {
            display_len(name)
        };
        self.blocks.text_len(parent) as usize + usize::from(parent != EMPTY) + name
    }

    pub(crate) fn is_dir(&self, row: usize) -> bool {
        self.rows[row].flags().is_dir()
    }

    fn row_flags(&self, row: usize) -> RowFlags {
        self.rows[row].flags()
    }

    fn set_flags(&mut self, row: usize, flags: RowFlags) {
        self.rows[row].set_flags(flags);
    }

    // The row's folder as a slot of a per-folder table: its directory block, or the last slot for the scope's top.
    pub(crate) fn folder_slot(&self, row: usize) -> usize {
        let parent = self.rows[row].parent();
        if parent == EMPTY {
            self.blocks.len()
        } else {
            parent as usize
        }
    }

    pub(crate) fn folder_slots(&self) -> usize {
        self.blocks.len() + 1
    }

    #[cfg(test)]
    pub(crate) fn push(&mut self, path: impl AsRef<OsStr>, is_dir: bool) -> bool {
        self.push_path(path.as_ref().as_bytes(), RowFlags::new(is_dir, false))
    }

    fn push_path(&mut self, path: &[u8], flags: RowFlags) -> bool {
        if self.storage_refused() {
            return false;
        }
        if let Err(reason) = self.try_push(path, flags) {
            self.mark_partial(reason);
            return false;
        }
        true
    }

    pub(crate) fn parent(&mut self, path: &[u8]) -> Result<u32, Refusal> {
        let mut parent = EMPTY;
        if !path.is_empty() {
            for part in path.split(|&byte| byte == b'/') {
                let name = self.names.intern(part)?;
                parent = self.blocks.directory(&self.names, parent, name)?;
            }
        }
        Ok(parent)
    }

    #[cfg(test)]
    pub(crate) fn push_directory(
        &mut self,
        path: &OsStr,
        entries: &[(std::ffi::OsString, RowFlags)],
    ) -> bool {
        self.push_entries(
            path,
            entries.iter().map(|(name, kind)| (name.as_os_str(), *kind)),
        )
    }

    pub(super) fn push_entries<'a>(
        &mut self,
        path: &OsStr,
        entries: impl Iterator<Item = (&'a OsStr, RowFlags)>,
    ) -> bool {
        let result = (|| {
            let parent = self.parent(path.as_bytes())?;
            for (name, flags) in entries {
                if self.includes(name.as_bytes(), flags) {
                    self.push_name(parent, name.as_bytes(), flags)?;
                }
            }
            Ok::<(), Refusal>(())
        })();
        if let Err(reason) = result {
            self.mark_partial(reason);
            return false;
        }
        true
    }

    fn try_push(&mut self, path: &[u8], flags: RowFlags) -> Result<(), Refusal> {
        let (directory, name) = match path.iter().rposition(|&byte| byte == b'/') {
            Some(at) => (&path[..at], &path[at + 1..]),
            None => (&b""[..], path),
        };
        let parent = self.parent(directory)?;
        self.push_name(parent, name, flags)
    }

    fn listing_bound_fits(&self, parent: u32, leaf_len: usize) -> bool {
        // Lossy text is 1 to 3 bytes per raw byte, plus at most 3 per raw byte for the NUL and hex tail.
        const LOSSY_DIR_EXPANSION: usize = 4;
        const RAW_LEAF_EXPANSION: usize = 6;
        let dir_bound = (self.blocks.text_len(parent) as usize).saturating_mul(LOSSY_DIR_EXPANSION);
        let leaf_bound = leaf_len.saturating_mul(RAW_LEAF_EXPANSION);
        dir_bound.saturating_add(leaf_bound) < usize::from(u16::MAX)
    }

    fn listing_name_fits(&self, mut parent: u32, name: &[u8]) -> bool {
        if self.listing_bound_fits(parent, name.len()) {
            return true;
        }
        let mut bytes = flea::bytename::name_text(name).len();
        let max = usize::from(u16::MAX);
        while parent != EMPTY && bytes <= max {
            let (name, next) = self.blocks.record(parent);
            bytes += 1 + flea::bytename::name_text(self.names.get(name)).len();
            parent = next;
        }
        bytes <= max
    }

    fn push_name(&mut self, parent: u32, name: &[u8], flags: RowFlags) -> Result<(), Refusal> {
        #[cfg(test)]
        if self.rows.len() >= self.row_limit {
            return Err("capacity");
        }
        let row = u32::try_from(self.rows.len())
            .ok()
            .filter(|&row| row != EMPTY)
            .ok_or("capacity")?;
        // Skip before ranking so session totals and lazy windows describe the same rows.
        if !self.listing_name_fits(parent, name) {
            if name.len() > super::searchnames::SLAB {
                return Err("capacity");
            }
            self.mark_partial("path-length");
            return Ok(());
        }
        let name = self.names.intern(name)?;
        let entry = Row::new(name, parent, flags)?;
        self.rows.try_reserve(1).map_err(|_| "allocation")?;
        self.blocks.add_row(parent, row)?;
        self.postings = None;
        self.rows.push(entry);
        Ok(())
    }
}

#[path = "searchindex_batch.rs"]
mod batch;
#[path = "searchindexfrozen.rs"]
mod frozen;
#[path = "searchindex_gio.rs"]
mod gio;
pub(crate) use gio::GioRow;
#[path = "searchindexpatch.rs"]
mod patch;
pub(crate) use patch::Patch;
#[path = "searchpostings.rs"]
mod postings;
#[path = "searchpool.rs"]
mod searchpool;

#[path = "searchindex_results.rs"]
mod results;
pub(crate) use results::Scratch;

#[path = "searchtokens.rs"]
pub(crate) mod tokens;

#[path = "searchscore.rs"]
mod scoring;
pub(crate) use scoring::{
    boundary, class, class_counts, drop_typos, hide_typos, last_class, resolve, resolve_head,
    score_cached, score_shown, QueryScratch, Rows, PARALLEL_ROWS_AT,
};
#[cfg(test)]
pub(crate) use scoring::{score_all, TYPO_CLASS};

// A patch distinguishes a vanished directory from a refused or incomplete read.
pub(super) fn read_bounded(
    dir: &Path,
    body: &str,
    follow: bool,
) -> Result<Option<super::searchread::Directory>, crate::error::FleaError> {
    let options = super::searchread::ReadOptions { follow };
    match super::searchread::bounded(dir, body, options)? {
        Ok(read) => Ok(Some(read)),
        Err(error) if matches!(error.raw_os_error(), Some(2 | 20 | 40)) => Ok(None),
        Err(error) => Err(crate::error::from_io(
            "search",
            &dir.to_string_lossy(),
            &error,
        )),
    }
}

#[path = "searchorder.rs"]
mod order;
#[cfg(test)]
pub(crate) use order::{cut_elapsed, path_compares, rank_cmp, reset_path_compares};
pub(crate) use order::{select_head, RankOrder};

#[cfg(test)]
#[path = "searchcompact_tests.rs"]
mod compact_tests;
#[cfg(test)]
#[path = "searchcoverage_tests.rs"]
mod coverage_tests;
#[cfg(test)]
#[path = "searchfamily_oracle_tests.rs"]
pub(crate) mod family_oracle;
#[cfg(test)]
#[path = "searchfixture_tests.rs"]
pub(crate) mod fixture_tests;
#[cfg(test)]
#[path = "searchlatency_tests.rs"]
mod latency_tests;
#[cfg(test)]
#[path = "searchprune_tests.rs"]
mod prune_tests;
#[cfg(test)]
#[path = "searchraw_tests.rs"]
mod raw_tests;
#[cfg(test)]
#[path = "searchreview_tests.rs"]
mod review_tests;
#[cfg(test)]
#[path = "searchindex_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "searchindex_picker_tests.rs"]
mod picker_tests;
