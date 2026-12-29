// The lists of a history kept in this process alone, because no shared one could be opened.
use super::{guard, nonces, Parked, MAX_BYTES, PARKED};
use crate::backend::undo::{ClaimedUndo, Journal, UndoFailure};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

// No other window can name these lists, so each file and its lock go with the last entry here that does.
#[derive(Default)]
pub(in crate::backend::undo) struct Local(Vec<u64>);

impl Local {
    // Oldest first, as they were filed. Past the cap the oldest go, as they do from a shared history. A file filed more
    // than once counts once, at its newest place.
    fn keep(&mut self, live: &HashSet<u64>) {
        let parked: HashMap<u64, PathBuf> = guard(&PARKED)
            .iter()
            .map(|one| (one.nonce, one.path.clone()))
            .collect();
        let mut room = MAX_BYTES;
        let mut kept = Vec::new();
        let mut met = HashSet::new();
        for nonce in std::mem::take(&mut self.0).into_iter().rev() {
            if !met.insert(nonce) {
                continue;
            }
            let len = parked
                .get(&nonce)
                .filter(|_| live.contains(&nonce))
                .and_then(|path| path.symlink_metadata().ok())
                .map(|meta| meta.len());
            match len.and_then(|len| room.checked_sub(len)) {
                Some(left) => {
                    room = left;
                    kept.push(nonce);
                }
                None => discard(nonce),
            }
        }
        kept.reverse();
        self.0 = kept;
    }
}

impl Drop for Local {
    fn drop(&mut self) {
        self.0.drain(..).for_each(discard);
    }
}

// The file goes before its lock does, so no sweep meets it in between.
fn discard(nonce: u64) {
    let gone: Vec<Parked> = guard(&PARKED)
        .extract_if(.., |one| one.nonce == nonce)
        .collect();
    for one in &gone {
        let _ = std::fs::remove_file(&one.path);
    }
}

impl Journal {
    pub(in crate::backend::undo) fn release_lists(&mut self, filed: &[u64]) {
        self.local.0.extend(filed);
        let live = self.entries.iter().flat_map(|entry| nonces(&entry.steps));
        let live = live
            .chain(self.redo.iter().flatten().flat_map(|replay| replay.lists()))
            .collect();
        self.local.keep(&live);
    }

    pub(crate) fn reverse_claimed(&mut self, claimed: ClaimedUndo) -> Result<String, UndoFailure> {
        let result = self.reverse(claimed);
        if self.shared.is_none() {
            self.release_lists(&[]);
        }
        result
    }
}
