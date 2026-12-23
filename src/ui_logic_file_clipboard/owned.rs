//! This window's newest answered publishes, so a slower watcher's report of an older one is known for what it is.
use std::collections::VecDeque;

// An older publish is forgotten: its late report then counts as another owner's, and a paste reads the clipboard before it trusts that.
const KEPT: usize = 16;

/// Each answered token with the generation its publish took, so a newer publish ranks higher.
#[derive(Default)]
pub(super) struct Owned(VecDeque<(String, u64)>);

impl Owned {
    pub(super) fn answered(&mut self, token: &str, order: u64) {
        if token.is_empty() {
            return;
        }
        if self.0.len() == KEPT {
            self.0.pop_front();
        }
        self.0.push_back((token.to_owned(), order));
    }

    pub(super) fn order(&self, token: &str) -> Option<u64> {
        let (_, order) = self.0.iter().find(|(own, _)| own == token)?;
        Some(*order)
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.0.len()
    }
}
