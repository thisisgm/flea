use super::{page_items, Move, Pane};

impl Pane {
    pub fn row_height(&self) -> f32 {
        self.row_height
    }

    pub fn viewport_height(&self) -> f32 {
        self.height
    }

    pub fn set_row_height(&mut self, row: f32) {
        if !row.is_finite() || row <= 0. || row == self.row_height {
            return;
        }
        // List/Dual publish rows plus header; Grid owns its separate scroll geometry.
        if let Some(extent) = &mut self.scroll_extent {
            *extent += self.held.total as f32 * (row - self.row_height);
        }
        self.scroll_y = self.scroll_y / self.row_height * row;
        self.row_height = row;
        self.scroll_by(0.);
    }

    pub fn wanted_window(&mut self) -> Option<(usize, usize)> {
        if self.swap.pending.is_some() {
            return None;
        }
        let first = (self.scroll_y / self.row_height).floor() as usize;
        self.requests
            .wanted(&self.held, first, self.visible_rows())
            .map(|request| (request.start, request.count))
    }
    fn max_scroll(&self) -> f32 {
        (self
            .scroll_extent
            .unwrap_or(self.held.total as f32 * self.row_height)
            - self.height)
            .max(0.)
    }
    pub fn scroll_by(&mut self, delta: f32) {
        self.scroll_y = (self.scroll_y + delta).clamp(0., self.max_scroll());
    }
    pub fn scroll_to(&mut self, y: f32) {
        self.scroll_y = y.clamp(0., self.max_scroll());
    }
    pub fn move_cursor(&mut self, step: Move) -> bool {
        let total = self.held.total;
        if self.busy() || total == 0 {
            return false;
        }
        let page = page_items(self.visible_rows());
        let last = total - 1;
        self.cursor = match step {
            Move::Up => self.cursor.saturating_sub(1),
            Move::Down => (self.cursor + 1).min(last),
            Move::PageUp => self.cursor.saturating_sub(page),
            Move::PageDown => (self.cursor + page).min(last),
            Move::Home => 0,
            Move::End => last,
        };
        self.reveal_cursor();
        true
    }
    /// Fetch at most one dense window's reach from the first missing match, retaining only drawn matches.
    pub fn wanted_filtered_window(&mut self, shown: &[usize]) -> Option<(usize, usize)> {
        if self.swap.pending.is_some() {
            return None;
        }
        if shown.is_empty() {
            self.requests.wanted_sparse(&self.held, shown);
            return None;
        }
        let first = ((self.scroll_y / self.row_height).floor() as usize).min(shown.len() - 1);
        let end =
            (((self.scroll_y + self.height) / self.row_height).ceil() as usize).min(shown.len());
        self.requests
            .wanted_sparse(&self.held, &shown[first..end])
            .map(|request| (request.start, request.count))
    }
    /// Scroll so a view position is on screen, the filter's showRow.
    pub fn reveal_view(&mut self, view: usize) {
        let top = view as f32 * self.row_height;
        if top < self.scroll_y {
            self.scroll_to(top);
        } else if top + self.row_height > self.scroll_y + self.height {
            self.scroll_to(top + self.row_height - self.height);
        }
    }
    /// The window the drawn rows need, by match position when a filter shows only some rows.
    pub fn wanted_window_in(&mut self, shown: Option<&[usize]>) -> Option<(usize, usize)> {
        match shown {
            Some(shown) => self.wanted_filtered_window(shown),
            None => self.wanted_window(),
        }
    }
    /// Reveal the cursor; a filtered list scrolls by the cursor's match position, not its listing index.
    pub fn reveal_cursor_in(&mut self, shown: Option<&[usize]>) {
        match shown.and_then(|shown| shown.iter().position(|&row| row == self.cursor)) {
            Some(view) => self.reveal_view(view),
            None => self.reveal_cursor(),
        }
    }
    pub fn reveal_cursor(&mut self) {
        let top = self.cursor as f32 * self.row_height;
        if top < self.scroll_y {
            self.scroll_to(top);
        } else if top + self.row_height > self.scroll_y + self.height {
            self.scroll_to(top + self.row_height - self.height);
        }
    }
    /// ScrollOff.cursorY at a context above 0: a landing keeps that many rows around the cursor, as v0.3.12's setCursor does.
    pub fn reveal_cursor_keeping(&mut self, context: usize) {
        let frame = crate::input::Frame {
            bounds: gpui::Bounds::new(
                gpui::point(gpui::px(0.), gpui::px(0.)),
                gpui::size(gpui::px(1.), gpui::px(self.height)),
            ),
            row: self.row_height,
            lane: 0.,
            content: self.max_scroll() + self.height,
            scroll: self.scroll_y,
            listing: self.held.listing,
            total: self.held.total,
            columns: 1,
            cell_width: 1.,
            grow: super::Grow::default(),
            cell_origin: (0., 0.),
        };
        self.scroll_to(crate::input::scroll::reveal(frame, self.cursor, context));
    }
}

#[cfg(test)]
#[path = "pane_geometry_tests.rs"]
mod tests;
