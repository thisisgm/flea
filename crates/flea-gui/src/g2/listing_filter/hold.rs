//! Who holds the keyboard over one filter: the query line, the list under a standing filter, or the list under a pinned one.
use super::{Filter, PaneSeam};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Hold {
    /// The list has the keyboard, and its Escape clears a filter that stands.
    #[default]
    List,
    /// The query line has the caret.
    Line,
    /// The list has the keyboard and its Escape leaves the filter alone (issue 452).
    Pinned,
}

impl Filter {
    pub fn typing(&self) -> bool {
        self.hold == Hold::Line
    }

    pub fn pinned(&self) -> bool {
        self.hold == Hold::Pinned
    }

    /// "/" gives the query line the keyboard and unpins; nothing narrows until something is typed.
    pub fn start(&mut self) {
        self.hold = Hold::Line;
        self.sync_entry();
    }

    // The line gives the caret up; a pin the list already holds stays.
    pub(super) fn leave_line(&mut self) {
        if self.typing() {
            self.hold = Hold::List;
        }
        self.entry.borrow_mut().close();
    }

    /// Enter hands the keyboard to the list with the filter standing; an empty query has nothing to stand, so it closes.
    pub fn commit(&mut self, pane: &mut dyn PaneSeam) {
        if self.query.is_empty() {
            self.close(pane);
            return;
        }
        self.leave_line();
        pane.focus_list();
    }

    /// Shift+Enter commits as Enter does and pins what stands, so only the strip's buttons, "/" or a new folder ends it.
    pub fn pin(&mut self, pane: &mut dyn PaneSeam) {
        self.commit(pane);
        if !self.query.is_empty() {
            self.hold = Hold::Pinned;
        }
    }

    /// The strip's pin: pins the filter, or leaves a pinned one standing as Enter would.
    pub fn toggle_pin(&mut self, pane: &mut dyn PaneSeam) {
        if self.pinned() {
            self.hold = Hold::List;
            pane.focus_list();
        } else {
            self.pin(pane);
        }
    }

    /// Escape, the strip's clear button and every fresh folder: the query, the line, the pin and the request in flight all go.
    pub fn close(&mut self, pane: &mut dyn PaneSeam) {
        let was = self.up();
        self.query.clear();
        self.hold = Hold::List;
        self.entry.borrow_mut().close();
        self.clear(pane);
        if was {
            pane.focus_list();
        }
    }

    /// The listing's Escape: true when the filter took it, ahead of search and marks; a pinned filter never does.
    pub fn escape(&mut self, pane: &mut dyn PaneSeam) -> bool {
        if !self.up() || self.pinned() {
            return false;
        }
        self.close(pane);
        true
    }
}
