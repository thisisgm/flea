//! Live search answers land atomically on the picker listing without replacing the folder path.
use super::listing::Listing;
use crate::list::pane::Held;
use flea::protocol::RowFacts;
use std::rc::Rc;

impl Listing {
    /// The search scope base when ranked search rows are held, None for ordinary folder listings.
    pub fn search_base(&self) -> Option<&str> {
        self.search_base.as_deref()
    }

    /// The base path that held row names join against: the search scope while search rows stand, else the folder.
    pub fn row_base(&self) -> &str {
        self.search_base.as_deref().unwrap_or(&self.location)
    }

    /// Replace the held rows with one ranked search answer, keeping the cursor file on same-query refreshes.
    pub fn apply_search(
        &mut self,
        base: Option<String>,
        total: usize,
        start: usize,
        rows: Vec<RowFacts>,
        keep_cursor: bool,
    ) {
        let kept = keep_cursor
            .then(|| {
                self.cursor
                    .checked_sub(self.held.start)
                    .and_then(|at| self.held.rows.get(at))
                    .map(|row| row.name.clone())
            })
            .flatten();
        self.generation += 1;
        self.pending = false;
        self.cause = None;
        self.pending_filter = None;
        self.filtered = None;
        self.search_base = base;
        self.cursor = if total == 0 {
            0
        } else if keep_cursor {
            flea::ui_logic_file_search::Session::kept_index(
                kept.as_deref(),
                rows.iter().map(|row| row.name.as_str()),
                start,
            )
            .min(total - 1)
        } else {
            0
        };
        self.held = Rc::new(Held {
            listing: self.generation as usize,
            total,
            start,
            rows,
        });
    }
}
