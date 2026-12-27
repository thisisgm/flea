//! A watch refresh keeps the drawn window until its staged window can replace it.
use super::Listing;

impl Listing {
    pub fn refresh(&mut self) {
        self.generation += 1;
        self.pending = true;
        self.cause = None;
        self.said.clear();
        self.pending_filter = None;
        self.filtered = None;
    }

    pub(crate) fn stage_refresh(&mut self) -> Self {
        self.refresh();
        Self {
            generation: self.generation,
            pending: true,
            held: self.held.clone(),
            cursor: self.cursor,
            ..Self::default()
        }
    }

    pub(crate) fn commit_refresh(&mut self, staged: Self) {
        self.pending = false;
        self.cause = staged.cause;
        self.said = staged.said;
        if self.cause.is_none() {
            self.held = staged.held;
            self.cursor = staged.cursor;
        }
    }

    pub(crate) fn failed(&self) -> bool {
        self.cause.is_some()
    }
}
