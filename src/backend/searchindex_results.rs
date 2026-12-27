use super::Index;
use crate::backend::searchreq::SearchRow;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

#[derive(Default)]
pub(crate) struct Scratch {
    pub(super) ancestors: Vec<u32>,
    pub(super) raw: Vec<u8>,
}

impl Index {
    // Each row owns its display text, and the path reconstruction buffers are shared by the batch.
    pub(crate) fn results(&self, hits: &[(i32, u32)]) -> Vec<SearchRow> {
        let mut scratch = Scratch::default();
        hits.iter()
            .map(|&(_, row)| self.result_with_scratch(row as usize, &mut scratch))
            .collect()
    }

    #[cfg(test)]
    pub(crate) fn result(&self, row: usize) -> SearchRow {
        self.result_with_scratch(row, &mut Scratch::default())
    }

    fn result_with_scratch(&self, row: usize, scratch: &mut Scratch) -> SearchRow {
        let path = Path::new(OsStr::from_bytes(self.raw_into(row, scratch)));
        let flags = self.row_flags(row);
        (
            flea::bytename::path_text(path).into_owned(),
            flags.is_dir(),
            flags.rule_hidden(),
        )
    }
}
