//! The open folder's re-list after another program changed it: at once after quiet, rested while changes keep coming.
use super::{model::Model, wire::Wire};
use flea::relistpace::Pace;
use std::{
    io,
    time::{Duration, Instant},
};

pub struct Relist {
    pub clock: fn() -> Instant,
    origin: Instant,
    pace: Pace,
    owed: bool,
    // The user's own operation asked while a list was out, so its re-list rests for nothing.
    own: bool,
}

impl Default for Relist {
    fn default() -> Self {
        Self {
            clock: Instant::now,
            origin: Instant::now(),
            pace: Pace::default(),
            owed: false,
            own: false,
        }
    }
}

impl Relist {
    fn now(&self) -> u64 {
        (self.clock)()
            .saturating_duration_since(self.origin)
            .as_millis() as u64
    }

    fn due(&self) -> u64 {
        if self.own {
            0
        } else {
            self.pace.after(0)
        }
    }

    /// The list that goes out covers every change told so far.
    pub fn sent(&mut self) {
        self.owed = false;
        self.own = false;
    }

    /// The user's own operation wants the list again, and one is out already.
    pub fn again(&mut self) {
        self.owed = true;
        self.own = true;
    }

    /// The list out answered; `same` is false when it opened another folder.
    pub fn landed(&mut self, same: bool) {
        self.pace.landed(self.now());
        if !same {
            self.pace = Pace::default();
            self.sent();
        }
    }
}

impl Model {
    pub fn folder_changed(&mut self, wire: &mut Wire) -> io::Result<()> {
        self.relist.owed = true;
        self.relist_due(wire)
    }

    fn relist_waits(&self) -> bool {
        self.relist.owed
            && self.pending.is_none()
            && !self.choose_pending
            && self.search.is_empty()
            && self.prompts.trash.is_none()
    }

    /// Pays the re-list owed once its rest is over.
    pub fn relist_due(&mut self, wire: &mut Wire) -> io::Result<()> {
        let now = self.relist.now();
        if !self.relist_waits() || now < self.relist.due() {
            return Ok(());
        }
        self.restore_cursor = Some(self.cursor);
        if self.menu_action != "deleteRestore" {
            self.restore_path = self.current_path();
        }
        let own = self.relist.own;
        self.open(self.path.clone(), wire)?;
        if !own {
            self.relist.pace.asked(now);
        }
        Ok(())
    }

    pub fn relist_deadline(&self) -> Option<Instant> {
        self.relist_waits()
            .then(|| self.relist.origin + Duration::from_millis(self.relist.due()))
    }
}

#[cfg(test)]
#[path = "relist_tests.rs"]
mod tests;
