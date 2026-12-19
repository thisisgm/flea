//! Result windows replace their row identity without moving the chooser's folder.
use super::{core, Held, Listing, Rc, RowFacts};

impl Listing {
    pub fn search_base(&self) -> Option<&str> {
        self.search_base.as_deref()
    }

    pub fn row_base(&self) -> &str {
        self.search_base().unwrap_or(&self.location)
    }

    pub fn row_path(&self, name: &str) -> String {
        core::row_path(self.row_base(), name)
    }

    pub fn search_rows(
        &mut self,
        base: String,
        listing: usize,
        total: usize,
        start: usize,
        rows: Vec<RowFacts>,
    ) {
        let keep = self.search_base.as_deref() == Some(&base);
        let name = if keep {
            self.held.row(self.cursor).map(|row| row.name.as_str())
        } else {
            None
        };
        self.cursor = flea::ui_logic_file_search::Session::kept_index(
            name,
            rows.iter().map(|row| row.name.as_str()),
            start,
        );
        self.search_base = Some(base);
        self.held = Rc::new(Held {
            listing,
            total,
            start,
            rows,
        });
    }

    pub fn search_window(&mut self, listing: usize, start: usize, rows: Vec<RowFacts>) {
        if listing == self.held.listing && start.saturating_add(rows.len()) <= self.total() {
            self.held = Rc::new(Held {
                listing,
                total: self.total(),
                start,
                rows,
            });
        }
    }
}
