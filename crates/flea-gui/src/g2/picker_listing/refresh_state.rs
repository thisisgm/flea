//! A watch refresh keeps the drawn window until its staged window can replace it.
use super::{Held, Listing, Rc, RowFacts};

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

    pub(crate) fn abort_refresh(&mut self, notice: String) {
        self.pending = false;
        self.said = notice;
    }

    pub(in super::super) fn restore_held(&mut self, held: Rc<Held>) {
        self.held = held;
    }

    pub(crate) fn hold_visible_rows(&mut self, rows: Vec<RowFacts>) {
        self.held = Rc::new(Held {
            listing: self.held.listing,
            total: self.held.total,
            start: rows.first().and_then(|row| row.listing_index).unwrap_or(0),
            rows,
        });
    }

    pub(crate) fn failed(&self) -> bool {
        self.cause.is_some()
    }
}
