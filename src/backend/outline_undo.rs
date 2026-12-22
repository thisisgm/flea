//! An open settles when the client adopts a listing that drew it; an undo takes back every open still unsettled.
use super::{Listing, Session};
use flea::bytename::path_text;
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

/// Answers an undo; every listing line before it was read before the undo.
pub const UNDONE: &str = r#"{"t":"outlineundone"}"#;

pub(super) struct Asked {
    // Names this one open, so a late settle never reaches a newer open of the same folder.
    id: u64,
    // The numbering it was asked from, by which the client knows its own request.
    from: u64,
}

impl Session {
    // A folder already open keeps what it had: settled stays settled.
    pub(super) fn ask(&mut self, path: PathBuf, from: u64) {
        if self.open.insert(path.clone()) {
            self.asks += 1;
            let id = self.asks;
            self.asked.insert(path, Asked { id, from });
        }
    }

    // Sample output: {"t":"outlinedrew","listing":7,"drawn":[1],"left":[3]}
    // The unsettled opens this listing drew by id, and in ascending order the numberings the others were asked from; None before the first open.
    pub fn drew(&self, base: &Path, listing: &Listing, generation: u64) -> Option<String> {
        if self.asks == 0 {
            return None;
        }
        let (mut drawn, mut left) = (Vec::new(), BTreeSet::new());
        for (path, asked) in &self.asked {
            // A folder that could not be read is absent from outline_open, so its open stays unsettled.
            let open = path
                .strip_prefix(base)
                .is_ok_and(|name| listing.outline_open.contains_key(&*path_text(name)));
            if open {
                drawn.push(asked.id.to_string());
            } else {
                left.insert(asked.from);
            }
        }
        let left: Vec<String> = left.iter().map(u64::to_string).collect();
        Some(format!(
            r#"{{"t":"outlinedrew","listing":{generation},"drawn":[{}],"left":[{}]}}"#,
            drawn.join(","),
            left.join(",")
        ))
    }

    // Sample input: {"c":"outline","settle":[1]}, sent once the client shows a listing that drew open 1.
    pub fn settle(&mut self, ids: &[usize]) {
        let ids: BTreeSet<u64> = ids.iter().map(|&id| id as u64).collect();
        self.asked.retain(|_, asked| !ids.contains(&asked.id));
    }

    // Sample input: {"c":"outline","undo":true}
    pub fn undo(&mut self) {
        for path in std::mem::take(&mut self.asked).into_keys() {
            self.open.remove(&path);
        }
    }
}
